package coffee.crema.mqtt

import android.annotation.SuppressLint
import kotlinx.serialization.Serializable
import java.net.Socket
import java.security.KeyStore
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.ManagerFactoryParameters
import javax.net.ssl.SSLEngine
import javax.net.ssl.TrustManager
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.TrustManagerFactorySpi
import javax.net.ssl.X509ExtendedTrustManager

/*
 * Which certificate a broker may show (#827, spec "TLS"): one Android's
 * system CAs accept for its host name, or exactly the one the user trusted by
 * its fingerprint. There is no way to accept any other, and the MQTT client
 * sends its sign-in only after the handshake this decides.
 */

/** A certificate the user trusted, for the broker at [host] and [port] only. */
@Serializable
data class MqttTrust(val host: String, val port: Int, /** SHA-256, `AA:BB:…`. */ val fingerprint: String)

/** The SHA-256 fingerprint of [certificate], as `openssl x509 -fingerprint -sha256` prints it. */
internal fun fingerprintOf(certificate: X509Certificate): String =
    MessageDigest.getInstance("SHA-256").digest(certificate.encoded).joinToString(":") { "%02X".format(it) }

/**
 * The trust decision for one connection. With a [trusted] fingerprint only
 * that certificate passes, whoever signed another: the user's check stands
 * in for the CA, the dates and the name. Without one [system] decides, host
 * name included.
 */
@SuppressLint("CustomX509TrustManager") // Stricter than the platform's or equal to it, never looser: see above.
internal class BrokerTrustManager(
    private val trusted: String?,
    private val system: X509ExtendedTrustManager = systemTrustManager(),
) : X509ExtendedTrustManager() {
    /** The fingerprint of the certificate this refused, for the user to compare. */
    @Volatile var refused: String? = null
        private set

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?) {
        val leaf = chain?.firstOrNull() ?: throw CertificateException("no certificate")
        val shown = fingerprintOf(leaf)
        if (trusted != null) {
            if (shown == trusted) return
            refused = shown
            throw CertificateException("not the certificate the user trusted")
        }
        try {
            // The system's manager checks the host name only when the engine asks for it.
            if (engine?.sslParameters?.endpointIdentificationAlgorithm != "HTTPS") throw CertificateException("the host name isn't checked")
            system.checkServerTrusted(chain, authType, engine)
        } catch (e: CertificateException) {
            refused = shown
            throw e
        }
    }

    // Without the engine there is no host name to check: refused. The MQTT client never asks this way.
    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?): Unit = noHost()
    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?): Unit = noHost()
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?): Unit = noHost()
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?): Unit = noHost()
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?): Unit = noHost()
    override fun getAcceptedIssuers(): Array<X509Certificate> = system.acceptedIssuers

    private fun noHost(): Nothing = throw CertificateException("only a broker's certificate, with its host name")

    /** This manager, as the MQTT client takes it. */
    fun factory(): TrustManagerFactory {
        val spi = object : TrustManagerFactorySpi() {
            override fun engineInit(ks: KeyStore?) = Unit
            override fun engineInit(spec: ManagerFactoryParameters?) = Unit
            override fun engineGetTrustManagers(): Array<TrustManager> = arrayOf(this@BrokerTrustManager)
        }
        return object : TrustManagerFactory(spi, null, "CremaBroker") {}
    }
}

/** The app's own default: the system CAs, no user-installed ones (`network_security_config.xml`). */
internal fun systemTrustManager(): X509ExtendedTrustManager = trustManagerOf(null)

/** The platform's manager over [cas]; null for its default. */
internal fun trustManagerOf(cas: KeyStore?): X509ExtendedTrustManager {
    val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
    factory.init(cas)
    return factory.trustManagers.filterIsInstance<X509ExtendedTrustManager>().first()
}
