package coffee.crema.mqtt

import coffee.crema.core.Publication
import io.netty.bootstrap.ServerBootstrap
import io.netty.buffer.Unpooled
import io.netty.channel.Channel
import io.netty.channel.ChannelHandlerContext
import io.netty.channel.ChannelInitializer
import io.netty.channel.SimpleChannelInboundHandler
import io.netty.channel.nio.NioEventLoopGroup
import io.netty.channel.socket.SocketChannel
import io.netty.channel.socket.nio.NioServerSocketChannel
import io.netty.handler.codec.mqtt.MqttConnectMessage
import io.netty.handler.codec.mqtt.MqttConnectReturnCode
import io.netty.handler.codec.mqtt.MqttDecoder
import io.netty.handler.codec.mqtt.MqttEncoder
import io.netty.handler.codec.mqtt.MqttMessage
import io.netty.handler.codec.mqtt.MqttMessageBuilders
import io.netty.handler.codec.mqtt.MqttMessageType
import io.netty.handler.codec.mqtt.MqttProperties
import io.netty.handler.codec.mqtt.MqttQoS
import io.netty.handler.codec.mqtt.MqttReasonCodeAndPropertiesVariableHeader
import io.netty.handler.codec.mqtt.MqttSubscribeMessage
import io.netty.handler.codec.mqtt.MqttSubscriptionOption
import io.netty.handler.ssl.SslContext
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking

/**
 * The HiveMQ adapter on the wire (#827): a small MQTT 5 broker in the test JVM
 * (Netty's codec) records each packet the client sends, so these check what
 * goes to a real broker: the will, the sign-in, the Maximum Packet Size,
 * Retain Handling 2, and which DISCONNECT ends the session.
 */
class HiveMqttClientTest {
    /** Records what the client sends; answers CONNECT with [connAck], or holds it while [holdConnAck]. */
    internal class Broker(tls: SslContext? = null) {
        val received = LinkedBlockingQueue<MqttMessage>()
        val channels = CopyOnWriteArrayList<Channel>()
        @Volatile var connAck: MqttConnectReturnCode = MqttConnectReturnCode.CONNECTION_ACCEPTED
        @Volatile var holdConnAck: CountDownLatch? = null
        private val group = NioEventLoopGroup(1)
        private val server: Channel = ServerBootstrap()
            .group(group)
            .channel(NioServerSocketChannel::class.java)
            .childHandler(object : ChannelInitializer<SocketChannel>() {
                override fun initChannel(ch: SocketChannel) {
                    channels += ch
                    tls?.let { ch.pipeline().addLast(it.newHandler(ch.alloc())) }
                    ch.pipeline().addLast(MqttDecoder(), MqttEncoder.INSTANCE, object : SimpleChannelInboundHandler<MqttMessage>() {
                        override fun channelRead0(ctx: ChannelHandlerContext, msg: MqttMessage) {
                            received += io.netty.util.ReferenceCountUtil.retain(msg) // kept past this read: the handler releases it
                            when (msg.fixedHeader().messageType()) {
                                MqttMessageType.CONNECT -> {
                                    val answer = Runnable {
                                        ctx.writeAndFlush(MqttMessageBuilders.connAck().returnCode(connAck).sessionPresent(false).build())
                                    }
                                    val hold = holdConnAck
                                    if (hold == null) answer.run() else Thread { hold.await(5, TimeUnit.SECONDS); ctx.channel().eventLoop().execute(answer) }.start()
                                }
                                MqttMessageType.SUBSCRIBE -> {
                                    val sub = msg as MqttSubscribeMessage
                                    ctx.writeAndFlush(
                                        MqttMessageBuilders.subAck()
                                            .packetId(sub.variableHeader().messageId())
                                            .addGrantedQoses(*Array(sub.payload().topicSubscriptions().size) { MqttQoS.AT_MOST_ONCE })
                                            .build(),
                                    )
                                }
                                MqttMessageType.PINGREQ -> ctx.writeAndFlush(MqttMessage(io.netty.handler.codec.mqtt.MqttFixedHeader(MqttMessageType.PINGRESP, false, MqttQoS.AT_MOST_ONCE, false, 0)))
                                else -> Unit
                            }
                        }
                    })
                }
            })
            .bind("127.0.0.1", 0).sync().channel()

        val port: Int get() = (server.localAddress() as java.net.InetSocketAddress).port

        fun next(type: MqttMessageType, timeoutMs: Long = 5_000): MqttMessage? {
            val deadline = System.currentTimeMillis() + timeoutMs
            while (true) {
                val left = deadline - System.currentTimeMillis()
                if (left <= 0) return null
                val m = received.poll(left, TimeUnit.MILLISECONDS) ?: return null
                if (m.fixedHeader().messageType() == type) return m
            }
        }

        fun send(topic: String, payload: ByteArray, retain: Boolean) {
            val ch = channels.last()
            ch.writeAndFlush(
                MqttMessageBuilders.publish().topicName(topic).payload(Unpooled.wrappedBuffer(payload)).qos(MqttQoS.AT_MOST_ONCE).retained(retain).build(),
            )
        }

        /** The broker's MQTT 5 DISCONNECT, then the socket closed (3.1.1's encoder has no reason to write). */
        fun disconnectClient(reason: Int) {
            val ch = channels.last()
            ch.pipeline().context(MqttEncoder.INSTANCE.javaClass)
                .writeAndFlush(Unpooled.wrappedBuffer(byteArrayOf(0xE0.toByte(), 2, reason.toByte(), 0)))
                .sync()
            ch.close().sync()
        }

        fun dropClient() = channels.last().close().sync()

        fun stop() {
            server.close().sync()
            group.shutdownGracefully(0, 1, TimeUnit.SECONDS).sync()
        }
    }

    private class Events : MqttClientEvents {
        val messages = LinkedBlockingQueue<Triple<String, String, Boolean>>()
        /** Each loss's reason; -1: none given. */
        val lost = LinkedBlockingQueue<Int>()
        override fun onMessage(topic: String, payload: ByteArray, retained: Boolean) {
            messages += Triple(topic, String(payload, Charsets.UTF_8), retained)
        }
        override fun onLost(reason: Int?) {
            lost += reason ?: -1
        }
    }

    private lateinit var broker: Broker
    private val events = Events()
    private val will = Publication(topic = "crema/4242/availability", payload = "offline", retain = true, qos = 1u)

    private fun options(port: Int = broker.port, tls: MqttTls? = null, username: String? = "crema", password: String? = "tq7m-kd2x-9fhw-p4cz-r8ne") =
        MqttClientOptions(
            host = "127.0.0.1", port = port, tls = tls, clientId = "crema-4242", username = username, password = password,
            keepAliveS = 30, will = will, maxPacket = 4096,
        )

    @BeforeTest
    fun start() {
        broker = Broker()
    }

    @AfterTest
    fun stop() {
        broker.stop()
    }

    @Test
    fun `connects as MQTT 5 with a clean start, the will, the sign-in and the packet limit`() = runBlocking {
        val c = HiveMqttClient(options(), events)
        c.connect()
        val connect = assertNotNull(broker.next(MqttMessageType.CONNECT)) as MqttConnectMessage
        val head = connect.variableHeader()
        assertEquals(5, head.version())
        assertTrue(head.isCleanSession)
        assertEquals(30, head.keepAliveTimeSeconds())
        assertTrue(head.isWillFlag)
        assertTrue(head.isWillRetain)
        assertEquals(1, head.willQos())
        assertEquals("crema/4242/availability", connect.payload().willTopic())
        assertEquals("offline", String(connect.payload().willMessageInBytes(), Charsets.UTF_8))
        assertEquals("crema-4242", connect.payload().clientIdentifier())
        assertEquals("crema", connect.payload().userName())
        assertEquals("tq7m-kd2x-9fhw-p4cz-r8ne", String(connect.payload().passwordInBytes(), Charsets.UTF_8))
        val max = head.properties().getProperty(MqttProperties.MqttPropertyType.MAXIMUM_PACKET_SIZE.value())
        assertEquals(4096, (max as MqttProperties.IntegerProperty).value())
        c.disconnect()
    }

    @Test
    fun `no sign-in sends no username or password`() = runBlocking {
        val c = HiveMqttClient(options(username = null, password = null), events)
        c.connect()
        val connect = assertNotNull(broker.next(MqttMessageType.CONNECT)) as MqttConnectMessage
        assertTrue(!connect.variableHeader().hasUserName())
        assertTrue(!connect.variableHeader().hasPassword())
        c.disconnect()
    }

    @Test
    fun `subscribes at QoS 0 with Retain Handling 2, and passes messages on with their retained flag`() = runBlocking {
        val c = HiveMqttClient(options(), events)
        c.connect()
        c.subscribe(listOf("crema/4242/power/set", "crema/4242/profile/set"))
        val sub = assertNotNull(broker.next(MqttMessageType.SUBSCRIBE)) as MqttSubscribeMessage
        val topics = sub.payload().topicSubscriptions()
        assertEquals(listOf("crema/4242/power/set", "crema/4242/profile/set"), topics.map { it.topicName() })
        for (t in topics) {
            assertEquals(MqttQoS.AT_MOST_ONCE, t.qualityOfService())
            assertEquals(MqttSubscriptionOption.RetainedHandlingPolicy.DONT_SEND_AT_SUBSCRIBE, t.option().retainHandling())
        }
        broker.send("crema/4242/power/set", "ON".toByteArray(), retain = false)
        assertEquals(Triple("crema/4242/power/set", "ON", false), events.messages.poll(5, TimeUnit.SECONDS))
        // A broker that sends a retained one anyway: the flag reaches the core, which ignores it.
        broker.send("crema/4242/power/set", "OFF".toByteArray(), retain = true)
        assertEquals(Triple("crema/4242/power/set", "OFF", true), events.messages.poll(5, TimeUnit.SECONDS))
        c.disconnect()
    }

    @Test
    fun `publishes as asked`() = runBlocking {
        val c = HiveMqttClient(options(), events)
        c.connect()
        c.publish(Publication(topic = "crema/4242/availability", payload = "online", retain = true, qos = 1u))
        val p = assertNotNull(broker.next(MqttMessageType.PUBLISH)) as io.netty.handler.codec.mqtt.MqttPublishMessage
        assertEquals("crema/4242/availability", p.variableHeader().topicName())
        assertTrue(p.fixedHeader().isRetain)
        assertEquals(MqttQoS.AT_LEAST_ONCE, p.fixedHeader().qosLevel())
        assertEquals("online", p.payload().toString(Charsets.UTF_8))
        c.disconnect()
    }

    @Test
    fun `a clean disconnect drops the will, close has the broker publish it, and neither is a loss`() = runBlocking {
        val a = HiveMqttClient(options(), events)
        a.connect()
        a.disconnect()
        val clean = assertNotNull(broker.next(MqttMessageType.DISCONNECT))
        assertEquals(0x00.toByte(), (clean.variableHeader() as MqttReasonCodeAndPropertiesVariableHeader).reasonCode())

        val b = HiveMqttClient(options(), events)
        b.connect()
        b.close()
        val drop = assertNotNull(broker.next(MqttMessageType.DISCONNECT))
        assertEquals(0x04.toByte(), (drop.variableHeader() as MqttReasonCodeAndPropertiesVariableHeader).reasonCode())
        assertNull(events.lost.poll(500, TimeUnit.MILLISECONDS))
    }

    @Test
    fun `a broker that drops the session is a loss, said once`() = runBlocking {
        val c = HiveMqttClient(options(), events)
        c.connect()
        broker.dropClient()
        assertEquals(-1, events.lost.poll(5, TimeUnit.SECONDS))
        assertNull(events.lost.poll(500, TimeUnit.MILLISECONDS))
        c.close()
    }

    @Test
    fun `a loss carries the reason the broker gave (#1351)`() = runBlocking {
        for (reason in listOf(0x8E, 0x8B)) {
            val c = HiveMqttClient(options(), events)
            c.connect()
            broker.disconnectClient(reason)
            assertEquals(reason, events.lost.poll(5, TimeUnit.SECONDS))
            assertNull(events.lost.poll(300, TimeUnit.MILLISECONDS))
            c.close()
        }
    }

    @Test
    fun `a refused sign-in is the password, anything else is unreachable`() = runBlocking {
        for (code in listOf(MqttConnectReturnCode.CONNECTION_REFUSED_BAD_USERNAME_OR_PASSWORD, MqttConnectReturnCode.CONNECTION_REFUSED_NOT_AUTHORIZED_5)) {
            broker.connAck = code
            val e = assertFailsWith<MqttConnectException> { HiveMqttClient(options(), events).connect() }
            assertEquals(MqttFailure.WrongPassword, e.failure)
        }
        broker.connAck = MqttConnectReturnCode.CONNECTION_REFUSED_SERVER_UNAVAILABLE_5
        assertEquals(MqttFailure.Unreachable, assertFailsWith<MqttConnectException> { HiveMqttClient(options(), events).connect() }.failure)
        val closed = ServerSocket(0).use { it.localPort }
        assertEquals(MqttFailure.Unreachable, assertFailsWith<MqttConnectException> { HiveMqttClient(options(port = closed), events).connect() }.failure)
        assertNull(events.lost.poll(200, TimeUnit.MILLISECONDS))
    }

    @Test
    fun `a session that comes up after close is ended at once, the will with it`() = runBlocking {
        val hold = CountDownLatch(1)
        broker.holdConnAck = hold
        val c = HiveMqttClient(options(), events)
        val connecting = Thread { runCatching { runBlocking { c.connect() } } }.apply { start() }
        assertNotNull(broker.next(MqttMessageType.CONNECT))
        c.close()
        hold.countDown()
        val drop = assertNotNull(broker.next(MqttMessageType.DISCONNECT))
        assertEquals(0x04.toByte(), (drop.variableHeader() as MqttReasonCodeAndPropertiesVariableHeader).reasonCode())
        connecting.join(5_000)
        assertNull(events.lost.poll(300, TimeUnit.MILLISECONDS))
    }
}
