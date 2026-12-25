package coffee.crema.mqtt

import coffee.crema.core.MqttBrokerAddress
import coffee.crema.core.MqttBrokerCarry
import coffee.crema.core.MqttBrokerChange
import coffee.crema.core.MqttCommandRequest
import coffee.crema.core.MqttDiscoveryRequest
import coffee.crema.core.MqttInbound
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMemory
import coffee.crema.core.MqttPinnedProfile
import coffee.crema.core.MqttPublicationsRequest
import coffee.crema.core.MqttPublished
import coffee.crema.core.MqttRefusalRequest
import coffee.crema.core.MqttSettings
import coffee.crema.core.MqttTarget
import coffee.crema.core.Publication
import coffee.crema.ui.coreJson
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer

/**
 * The core's `de1-mqtt` over the JSON bridges: every topic, payload and
 * command decision. Settings and the machine id only; never a credential.
 * Open so a test can stand in for a bridge.
 */
open class MqttCoreBridges {
    open fun will(settings: MqttSettings, machineId: String): Publication =
        coreJson.decodeFromString(Publication.serializer(), coffee.crema.core.mqttWillJson(target(settings, machineId)))

    open fun online(settings: MqttSettings, machineId: String): Publication =
        coreJson.decodeFromString(Publication.serializer(), coffee.crema.core.mqttOnlineJson(target(settings, machineId)))

    open fun subscriptions(settings: MqttSettings, machineId: String): List<String> =
        coreJson.decodeFromString(ListSerializer(String.serializer()), coffee.crema.core.mqttSubscriptionsJson(target(settings, machineId)))

    open fun discovery(settings: MqttSettings, machineId: String, machine: MqttMachine, pinned: List<MqttPinnedProfile>): List<Publication> {
        val request = coreJson.encodeToString(MqttDiscoveryRequest.serializer(), MqttDiscoveryRequest(settings, machineId, machine, pinned))
        return coreJson.decodeFromString(PUBLICATIONS, coffee.crema.core.haDiscoveryJson(request))
    }

    open fun discoveryRemoval(settings: MqttSettings, machineId: String): List<Publication> =
        coreJson.decodeFromString(PUBLICATIONS, coffee.crema.core.haDiscoveryRemovalJson(target(settings, machineId)))

    open fun publications(settings: MqttSettings, machineId: String, memory: MqttMemory, inputs: MqttInputs): MqttPublished {
        val request = coreJson.encodeToString(MqttPublicationsRequest.serializer(), MqttPublicationsRequest(settings, machineId, memory, inputs))
        return coreJson.decodeFromString(MqttPublished.serializer(), coffee.crema.core.mqttPublicationsJson(request))
    }

    /**
     * Read one message. [payload] is at most `MAX_PAYLOAD + 1` bytes (the
     * link cuts it): the core decodes it, strictly, and refuses a longer one.
     */
    open fun parse(
        settings: MqttSettings,
        machineId: String,
        inputs: MqttInputs,
        pinned: List<MqttPinnedProfile>,
        topic: String,
        payload: ByteArray,
        retained: Boolean,
    ): MqttInbound {
        require(payload.size <= mqttLink.maxPayload.toInt() + 1) { "payload not capped" }
        val request = MqttCommandRequest(settings, machineId, inputs, pinned, topic, payload.map { it.toUByte() }, retained)
        val json = coreJson.encodeToString(MqttCommandRequest.serializer(), request)
        return coreJson.decodeFromString(MqttInbound.serializer(), coffee.crema.core.parseMqttCommandJson(json))
    }

    /** The refusal event for a command the shell refused after the core let it through; null when there is none to publish. */
    open fun refused(settings: MqttSettings, machineId: String, topic: String, reason: String): Publication? {
        val request = coreJson.encodeToString(MqttRefusalRequest.serializer(), MqttRefusalRequest(settings, machineId, topic, reason))
        return coreJson.decodeFromString(Publication.serializer().nullable, coffee.crema.core.mqttCommandRefusedJson(request))
    }

    /** The one client id every Crema uses for this DE1: the broker keeps one session for it (#1351). */
    fun clientId(machineId: String): String = coffee.crema.core.mqttClientId(machineId)

    /**
     * Seconds before the next connect once a session dropped, or null to stay
     * off the broker until this device has the DE1: another Crema publishes it.
     */
    fun afterDropS(reason: Int?, hasDe1: Boolean, attempt: Int): Int? =
        coffee.crema.core.mqttAfterDrop(reason?.toUByte(), hasDe1, attempt.coerceAtLeast(0).toUInt())?.toInt()

    /** The settings the core accepts, or why not. */
    open fun check(settings: MqttSettings): String? =
        runCatching { coffee.crema.core.mqttSettingsCheckJson(coreJson.encodeToString(MqttSettings.serializer(), settings)) }
            .exceptionOrNull()?.let { it.message ?: "Settings the core refuses" }

    /** What moving from the broker [from] (null: none yet) to [to] keeps of the password and the commands switch. */
    fun carry(from: MqttBroker?, to: MqttBroker, signedIn: Boolean = true, signsIn: Boolean = true): MqttBrokerCarry {
        fun address(b: MqttBroker) = MqttBrokerAddress(host = b.host, port = b.port.toUInt(), tls = b.tls)
        val change = MqttBrokerChange(from = from?.let(::address), to = address(to), signedIn = signedIn, signsIn = signsIn)
        val json = coffee.crema.core.mqttBrokerCarryJson(coreJson.encodeToString(MqttBrokerChange.serializer(), change))
        return coreJson.decodeFromString(MqttBrokerCarry.serializer(), json)
    }

    private fun target(settings: MqttSettings, machineId: String): String =
        coreJson.encodeToString(MqttTarget.serializer(), MqttTarget(settings, machineId))

    private companion object {
        val PUBLICATIONS = ListSerializer(Publication.serializer())
    }
}

/** The real bridges. */
object MqttCore : MqttCoreBridges()

/**
 * The limits, timings and refusals both shells' MQTT links keep to, from
 * the core (#652: one copy, in `de1_mqtt`), read once.
 */
val mqttLink: coffee.crema.core.MqttLinkConstants by lazy {
    coreJson.decodeFromString(coffee.crema.core.MqttLinkConstants.serializer(), coffee.crema.core.mqttLinkConstantsJson())
}
