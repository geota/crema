package coffee.crema.mqtt

import coffee.crema.core.Publication
import io.netty.handler.codec.mqtt.MqttConnectMessage
import io.netty.handler.codec.mqtt.MqttMessageType
import io.netty.handler.ssl.SslContextBuilder
import java.io.File
import java.net.Socket
import java.security.KeyStore
import java.security.PrivateKey
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import kotlinx.coroutines.runBlocking
import org.junit.AfterClass
import org.junit.BeforeClass
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Trusting a TLS broker, on the wire (#827): a broker in the test JVM shows
 * throwaway certificates made for this run. A refused one gets no CONNECT, so
 * no username or password.
 */
class MqttTlsTest {
    companion object {
        private const val STORE_PASSWORD = "throwaway"
        private lateinit var dir: File

        private fun keytool(vararg args: String) {
            val tool = File(System.getProperty("java.home"), "bin/keytool").path
            val p = ProcessBuilder(tool, *args, "-storetype", "PKCS12", "-storepass", STORE_PASSWORD)
                .redirectErrorStream(true).directory(dir).start()
            val out = p.inputStream.bufferedReader().readText()
            check(p.waitFor(30, TimeUnit.SECONDS) && p.exitValue() == 0) { out }
        }

        private fun pair(alias: String, vararg more: String) =
            keytool("-genkeypair", "-alias", alias, "-keystore", "$alias.p12", "-keyalg", "EC", "-groupname", "secp256r1", "-dname", "CN=$alias", *more)

        /** [alias] signed by the test CA. */
        private fun signed(alias: String, san: String, vararg dates: String) {
            pair(alias)
            keytool("-certreq", "-alias", alias, "-keystore", "$alias.p12", "-file", "$alias.csr")
            keytool("-gencert", "-alias", "ca", "-keystore", "ca.p12", "-infile", "$alias.csr", "-outfile", "$alias.crt", "-ext", "san=$san", *dates)
            keytool("-exportcert", "-alias", "ca", "-keystore", "ca.p12", "-file", "ca.crt")
            keytool("-importcert", "-noprompt", "-alias", "ca", "-keystore", "$alias.p12", "-file", "ca.crt")
            keytool("-importcert", "-noprompt", "-alias", alias, "-keystore", "$alias.p12", "-file", "$alias.crt")
        }

        @BeforeClass @JvmStatic fun certificates() {
            dir = kotlin.io.path.createTempDirectory("mqtt-tls").toFile()
            pair("ca", "-ext", "bc:c=ca:true")
            signed("good", "ip:127.0.0.1")
            signed("othername", "dns:elsewhere.example")
            signed("expired", "ip:127.0.0.1", "-startdate", "-10d", "-validity", "5")
            pair("self", "-ext", "san=ip:127.0.0.1")
            pair("self2", "-ext", "san=ip:127.0.0.1")
        }

        @AfterClass @JvmStatic fun remove() {
            dir.listFiles().orEmpty().forEach { it.delete() }
            dir.delete()
        }

        private fun store(alias: String) = KeyStore.getInstance("PKCS12").apply { File(dir, "$alias.p12").inputStream().use { load(it, STORE_PASSWORD.toCharArray()) } }

        private fun certificate(alias: String) = store(alias).getCertificate(alias) as X509Certificate
    }

    private val events = object : MqttClientEvents {
        override fun onMessage(topic: String, payload: ByteArray, retained: Boolean) = Unit
        override fun onLost(reason: Int?) = Unit
    }
    private var broker: HiveMqttClientTest.Broker? = null

    @AfterTest fun stop() {
        broker?.stop()
    }

    private fun serve(alias: String): HiveMqttClientTest.Broker {
        broker?.stop()
        val keys = store(alias)
        val chain = keys.getCertificateChain(alias).map { it as X509Certificate }.toTypedArray()
        val tls = SslContextBuilder.forServer(keys.getKey(alias, STORE_PASSWORD.toCharArray()) as PrivateKey, *chain).build()
        return HiveMqttClientTest.Broker(tls).also { broker = it }
    }

    /** A client whose system CAs are the test's one. */
    private fun client(port: Int, trusted: String?, tls: Boolean = true) = HiveMqttClient(
        MqttClientOptions(
            host = "127.0.0.1", port = port, tls = if (tls) MqttTls(trusted) else null, clientId = "crema-4242", username = "crema",
            password = "pw-placeholder", keepAliveS = 30, will = Publication("crema/4242/availability", "offline", retain = true, qos = 1u), maxPacket = 4096,
        ),
        events,
        trustManager = { pin ->
            val cas = KeyStore.getInstance("PKCS12").apply { load(null, null); setCertificateEntry("ca", certificate("ca")) }
            BrokerTrustManager(pin, trustManagerOf(cas))
        },
    )

    private fun assertConnects(alias: String, trusted: String?) = runBlocking {
        val b = serve(alias)
        val c = client(b.port, trusted)
        c.connect()
        val connect = assertNotNull(b.next(MqttMessageType.CONNECT)) as MqttConnectMessage
        assertEquals("pw-placeholder", String(connect.payload().passwordInBytes()))
        c.disconnect()
    }

    private fun assertRefused(alias: String, trusted: String?, failure: MqttFailure) = runBlocking {
        val b = serve(alias)
        val e = assertFailsWith<MqttConnectException> { client(b.port, trusted).connect() }
        assertEquals(failure, e.failure)
        assertEquals(fingerprintOf(certificate(alias)), e.fingerprint)
        // One connection was tried, and nothing in MQTT came over it.
        assertEquals(1, b.channels.size)
        assertNull(b.received.poll(400, TimeUnit.MILLISECONDS))
    }

    @Test fun `a certificate a CA signed for this host connects without asking`() = assertConnects("good", trusted = null)

    @Test fun `a CA's certificate for another host is refused, and no sign-in is sent`() =
        assertRefused("othername", trusted = null, MqttFailure.CertificateUntrusted)

    @Test fun `an expired one is refused`() = assertRefused("expired", trusted = null, MqttFailure.CertificateUntrusted)

    @Test fun `a self-signed one is refused until the user trusts it, then connects`() {
        assertRefused("self", trusted = null, MqttFailure.CertificateUntrusted)
        assertConnects("self", trusted = fingerprintOf(certificate("self")))
    }

    @Test fun `a trusted fingerprint stands in for the name and the dates`() {
        assertConnects("othername", trusted = fingerprintOf(certificate("othername")))
        assertConnects("expired", trusted = fingerprintOf(certificate("expired")))
    }

    @Test fun `another certificate than the trusted one is refused, a CA's too`() {
        val trusted = fingerprintOf(certificate("self"))
        assertRefused("self2", trusted, MqttFailure.CertificateChanged)
        assertRefused("good", trusted, MqttFailure.CertificateChanged)
    }

    @Test fun `without the host name check nothing passes`() {
        // Even where the system would accept it.
        val any = object : javax.net.ssl.X509ExtendedTrustManager() {
            override fun checkServerTrusted(c: Array<out X509Certificate>?, t: String?, e: javax.net.ssl.SSLEngine?) = Unit
            override fun checkServerTrusted(c: Array<out X509Certificate>?, t: String?, s: Socket?) = Unit
            override fun checkServerTrusted(c: Array<out X509Certificate>?, t: String?) = Unit
            override fun checkClientTrusted(c: Array<out X509Certificate>?, t: String?, e: javax.net.ssl.SSLEngine?) = Unit
            override fun checkClientTrusted(c: Array<out X509Certificate>?, t: String?, s: Socket?) = Unit
            override fun checkClientTrusted(c: Array<out X509Certificate>?, t: String?) = Unit
            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }
        val tm = BrokerTrustManager(null, any)
        val chain = arrayOf(certificate("good"), certificate("ca"))
        val engine = SSLContext.getDefault().createSSLEngine("127.0.0.1", 8883)
        assertFailsWith<CertificateException> { tm.checkServerTrusted(chain, "ECDHE_ECDSA", engine) }
        assertFailsWith<CertificateException> { tm.checkServerTrusted(chain, "ECDHE_ECDSA") }
        assertFailsWith<CertificateException> { tm.checkServerTrusted(chain, "ECDHE_ECDSA", null as Socket?) }
    }

    @Test fun `a TLS sign-in never falls back to a plain broker`() = runBlocking {
        val b = HiveMqttClientTest.Broker().also { broker = it }
        val e = assertFailsWith<MqttConnectException> { client(b.port, trusted = null).connect() }
        assertEquals(MqttFailure.Unreachable, e.failure)
        // Only the TLS hello came, which is no MQTT message.
        assertTrue(b.received.poll(400, TimeUnit.MILLISECONDS)?.decoderResult()?.isFailure ?: true)
    }

    @Test fun `the fingerprint reads as openssl prints it`() {
        assertTrue(Regex("([0-9A-F]{2}:){31}[0-9A-F]{2}").matches(fingerprintOf(certificate("self"))))
    }
}
