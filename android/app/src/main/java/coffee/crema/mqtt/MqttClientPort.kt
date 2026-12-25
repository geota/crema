package coffee.crema.mqtt

import coffee.crema.core.Publication

/*
 * The MQTT client as [MqttLink] uses it: one connection, MQTT 5, no automatic
 * reconnect (the link retries itself, so the will and the session counter
 * stay its own). The library adapter implements it; tests use a fake.
 */

/** TLS for the broker: trust by the certificate's SHA-256 fingerprint, as the user accepted it. */
class MqttTls(
    /** The fingerprint the user trusted (`AA:BB:…`), or null to ask first. */
    val trustedFingerprint: String?,
)

class MqttClientOptions(
    val host: String,
    val port: Int,
    val tls: MqttTls?,
    val clientId: String,
    val username: String?,
    val password: String?,
    val keepAliveS: Int,
    val will: Publication,
    /** MQTT 5 Maximum Packet Size: the broker drops anything bigger rather than send it. */
    val maxPacket: Int,
) {
    /** Never the password. */
    override fun toString(): String = "MqttClientOptions($host:$port, tls=${tls != null}, clientId=$clientId)"
}

/** Why a connect failed. */
enum class MqttFailure { Unreachable, WrongPassword, CertificateUntrusted, CertificateChanged }

class MqttConnectException(
    val failure: MqttFailure,
    /** The refused certificate's SHA-256 fingerprint, for the two certificate failures. */
    val fingerprint: String? = null,
    cause: Throwable? = null,
) : Exception("MQTT connect failed: $failure", cause)

/** What the client reports; called on any thread. */
interface MqttClientEvents {
    /** A message on a subscribed topic, its bytes as received. */
    fun onMessage(topic: String, payload: ByteArray, retained: Boolean)

    /**
     * The connection dropped (not after [MqttClientPort.disconnect] or [MqttClientPort.close]).
     * [reason]: the broker's MQTT 5 DISCONNECT code, or null when it sent none.
     */
    fun onLost(reason: Int?)
}

interface MqttClientPort {
    /** Connect, MQTT 5 clean start. Throws [MqttConnectException]. */
    suspend fun connect()

    /** Publish, fire and forget (QoS 0 or 1 as asked). */
    fun publish(publication: Publication)

    /**
     * Subscribe at QoS 0 with Retain Handling 2 (MQTT 5 §3.8.3.1): the broker
     * sends nothing stored at subscribe, so a retained command left on a
     * command topic is never delivered as if new.
     */
    fun subscribe(topics: List<String>)

    /** A clean disconnect: the broker drops the will. */
    suspend fun disconnect()

    /** Drop the connection without a word (the will fires if it was up). */
    fun close()
}

fun interface MqttConnector {
    fun create(options: MqttClientOptions, events: MqttClientEvents): MqttClientPort
}
