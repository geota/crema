package coffee.crema.mqtt

import com.hivemq.client.mqtt.MqttClient
import com.hivemq.client.mqtt.datatypes.MqttQos
import com.hivemq.client.mqtt.lifecycle.MqttDisconnectSource
import com.hivemq.client.mqtt.mqtt5.Mqtt5AsyncClient
import com.hivemq.client.mqtt.mqtt5.exceptions.Mqtt5ConnAckException
import com.hivemq.client.mqtt.mqtt5.exceptions.Mqtt5DisconnectException
import com.hivemq.client.mqtt.mqtt5.message.connect.connack.Mqtt5ConnAckReasonCode
import com.hivemq.client.mqtt.mqtt5.message.disconnect.Mqtt5DisconnectReasonCode
import com.hivemq.client.mqtt.mqtt5.message.subscribe.Mqtt5RetainHandling
import com.hivemq.client.mqtt.mqtt5.message.subscribe.Mqtt5Subscription
import coffee.crema.core.Publication
import java.util.concurrent.CompletionException
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.future.await

/**
 * [MqttClientPort] on HiveMQ's MQTT 5 client (#827): one connection, clean
 * start, no automatic reconnect (the link retries itself), the will and the
 * Maximum Packet Size from [MqttClientOptions]. With TLS the CONNECT, and the
 * sign-in in it, goes out only once [BrokerTrustManager] accepted the
 * broker's certificate; there is no falling back to plain TCP.
 */
internal class HiveMqttClient(
    private val options: MqttClientOptions,
    private val events: MqttClientEvents,
    trustManager: (trusted: String?) -> BrokerTrustManager = ::BrokerTrustManager,
) : MqttClientPort {
    private val trust: BrokerTrustManager? = options.tls?.let { trustManager(it.trustedFingerprint) }

    /** Set once by [disconnect] or [close]: nothing is reported after it, and a late CONNACK is dropped. */
    private val ended = AtomicBoolean(false)

    /** The session was up: a drop after this is [MqttClientEvents.onLost]. */
    private val up = AtomicBoolean(false)

    private val client: Mqtt5AsyncClient = MqttClient.builder()
        .useMqttVersion5()
        .identifier(options.clientId)
        .serverHost(options.host)
        .serverPort(options.port)
        .transportConfig()
        .socketConnectTimeout(mqttLink.connectTimeoutS.toLong(), TimeUnit.SECONDS)
        .mqttConnectTimeout(mqttLink.connectTimeoutS.toLong(), TimeUnit.SECONDS)
        .let { b ->
            if (trust == null) {
                b
            } else {
                // Here, not on the client's own builder: after a transport config that one drops it, and connects in the clear.
                // No host name verifier of our own: the client then has the engine check the name ("HTTPS").
                b.sslConfig()
                    .trustManagerFactory(trust.factory())
                    .handshakeTimeout(mqttLink.connectTimeoutS.toLong(), TimeUnit.SECONDS)
                    .applySslConfig()
            }
        }
        .applyTransportConfig()
        .addDisconnectedListener { ctx ->
            // A drop of a session that was up, not one this side ended.
            if (ctx.source != MqttDisconnectSource.USER && !ended.get() && up.getAndSet(false)) events.onLost(reasonOf(ctx.source, ctx.cause))
        }
        .buildAsync()

    override suspend fun connect() {
        // Whatever the library made of the builder: a TLS broker never gets a sign-in in the clear.
        if ((options.tls != null) != client.config.sslConfig.isPresent) throw MqttConnectException(MqttFailure.Unreachable)
        val will = options.will
        val connect = client.connectWith()
            .cleanStart(true)
            .keepAlive(options.keepAliveS)
            .restrictions()
            .maximumPacketSize(options.maxPacket)
            .applyRestrictions()
            .willPublish()
            .topic(will.topic)
            .payload(will.payload.toByteArray(Charsets.UTF_8))
            .qos(qosOf(will))
            .retain(will.retain)
            .applyWillPublish()
            .let { b ->
                val user = options.username
                if (user == null) {
                    b
                } else {
                    b.simpleAuth()
                        .username(user)
                        .let { a -> options.password?.let { a.password(it.toByteArray(Charsets.UTF_8)) } ?: a }
                        .applySimpleAuth()
                }
            }
            .send()
        // Ended while connecting (the link moved on): a CONNACK that comes
        // later closes the session at once, the will with it.
        connect.whenComplete { _, error -> if (error == null && ended.get()) dropWithWill() }
        try {
            connect.await()
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            val refused = trust?.refused ?: throw failureOf(e)
            val failure = if (options.tls?.trustedFingerprint == null) MqttFailure.CertificateUntrusted else MqttFailure.CertificateChanged
            throw MqttConnectException(failure, refused, e)
        }
        up.set(true)
    }

    override fun publish(publication: Publication) {
        if (ended.get()) return
        client.publishWith()
            .topic(publication.topic)
            .payload(publication.payload.toByteArray(Charsets.UTF_8))
            .qos(qosOf(publication))
            .retain(publication.retain)
            .send()
    }

    override fun subscribe(topics: List<String>) {
        if (ended.get() || topics.isEmpty()) return
        val subscriptions = topics.map {
            Mqtt5Subscription.builder()
                .topicFilter(it)
                .qos(MqttQos.AT_MOST_ONCE)
                // Nothing stored is sent at subscribe: a retained command is never delivered as new.
                .retainHandling(Mqtt5RetainHandling.DO_NOT_SEND)
                .build()
        }
        client.subscribeWith()
            .addSubscriptions(subscriptions)
            .callback { p -> if (!ended.get()) events.onMessage(p.topic.toString(), p.payloadAsBytes, p.isRetain) }
            .send()
    }

    override suspend fun disconnect() {
        if (!ended.compareAndSet(false, true)) return
        up.set(false)
        // NORMAL_DISCONNECTION: the broker drops the will.
        runCatching { client.disconnect().await() }
    }

    override fun close() {
        if (!ended.compareAndSet(false, true)) return
        up.set(false)
        dropWithWill()
    }

    /** End the session as if it dropped: the broker publishes the will. */
    private fun dropWithWill() {
        client.disconnectWith()
            .reasonCode(Mqtt5DisconnectReasonCode.DISCONNECT_WITH_WILL_MESSAGE)
            .send()
            .exceptionally { null }
    }

    internal companion object {
        fun qosOf(p: Publication): MqttQos = if (p.qos.toInt() == 0) MqttQos.AT_MOST_ONCE else MqttQos.AT_LEAST_ONCE

        /** The code of the DISCONNECT the broker sent, if it sent one: the client's own are no word from the broker. */
        fun reasonOf(source: MqttDisconnectSource, cause: Throwable): Int? =
            (cause as? Mqtt5DisconnectException)?.takeIf { source == MqttDisconnectSource.SERVER }?.mqttMessage?.reasonCode?.code

        /** A refused sign-in is the password; anything else is the broker not reached. */
        fun failureOf(e: Throwable): MqttConnectException {
            var cause: Throwable = e
            while ((cause is CompletionException || cause is ExecutionException) && cause.cause != null) cause = cause.cause!!
            val wrongPassword = cause is Mqtt5ConnAckException &&
                cause.mqttMessage.reasonCode.let {
                    it == Mqtt5ConnAckReasonCode.BAD_USER_NAME_OR_PASSWORD || it == Mqtt5ConnAckReasonCode.NOT_AUTHORIZED
                }
            return MqttConnectException(if (wrongPassword) MqttFailure.WrongPassword else MqttFailure.Unreachable, cause = cause)
        }
    }
}
