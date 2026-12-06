package coffee.crema.net

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/*
 * The `payload` of each webhook event (#661): the same field names on both
 * shells, `null` for what isn't known yet (a firmware string or a scale name
 * can arrive a moment after the connect).
 */

/** `shotCompleted`: the recorded shot. [durationMs] is the shot's length; [brewRatio] the core's. */
internal fun shotCompletedPayload(
    profileName: String?,
    profileId: String?,
    durationMs: Long,
    finalWeight: Float?,
    peakPressure: Float?,
    peakTemp: Float?,
    brewRatio: Float?,
): JsonObject = buildJsonObject {
    put("profileName", profileName)
    put("profileId", profileId)
    put("duration", durationMs)
    put("finalWeight", finalWeight)
    put("peakPressure", peakPressure)
    put("peakTemp", peakTemp)
    put("brewRatio", brewRatio)
}

/** `machineError`: the fault's message and the machine state it arrived in. */
internal fun machineErrorPayload(errorText: String, machineState: String, subState: String): JsonObject = buildJsonObject {
    put("errorText", errorText)
    put("machineState", machineState)
    put("subState", subState)
}

/** `profileUploaded`: the title the DE1 took, and the library profile's id, dose and yield. */
internal fun profileUploadedPayload(profileName: String, profileId: String?, doseG: Float?, yieldG: Float?): JsonObject = buildJsonObject {
    put("profileName", profileName)
    put("profileId", profileId)
    put("doseG", doseG)
    put("yieldG", yieldG)
}

/** `scaleConnected`: the scale's advertised name. */
internal fun scaleConnectedPayload(deviceName: String?): JsonObject = buildJsonObject {
    put("deviceName", deviceName)
    put("deviceId", null as String?)
}

/** `de1Connected`: the firmware label and the model number; the device id and name are null on Android (its id would be the DE1's Bluetooth address, a hardware id). */
internal fun de1ConnectedPayload(firmwareVersion: String?, model: Long?, deviceId: String?, deviceName: String?): JsonObject = buildJsonObject {
    put("firmwareVersion", firmwareVersion)
    put("model", model)
    put("deviceId", deviceId)
    put("deviceName", deviceName)
}
