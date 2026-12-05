package coffee.crema.ui.screens

import coffee.crema.profiles.SegmentEdit
import coffee.crema.ui.MainViewModel
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * The profile editor's form as one value (tablet [ProfileEditScreen] and
 * phone `PhoneProfileEditScreen`): what Save writes, and what the
 * unsaved-changes guard compares with the form as opened (#609).
 */
data class ProfileEditDraft(
    val name: String,
    val roast: String?,
    val tags: List<String>,
    /** Text typed in the tag field but not yet committed: Save keeps it. */
    val pendingTag: String,
    val pinned: Boolean,
    val notes: String,
    val author: String,
    val beverageType: String?,
    val dose: Double,
    val yieldG: Double,
    /** The profile's ratio (the x of 1:x) in ratio mode; `null` = grams (#662). */
    val targetRatio: Double? = null,
    val maxTotalVolumeMl: Double,
    val preinfuseStepCount: Double,
    val tankTemperatureC: Double,
    /** The profile's brew temperature (its first step's, or the profile's own). */
    val brewTemp: Double,
    val segments: List<SegmentEdit>,
) {
    /** Patch these fields into profile [id] (the caller commits [pendingTag] first). */
    fun save(vm: MainViewModel, id: String) = vm.saveProfile(
        id = id,
        name = name,
        roast = roast,
        tags = tags,
        pinned = pinned,
        notes = notes,
        author = author,
        beverageType = beverageType,
        dose = dose.toFloat(),
        yieldOut = yieldG.toFloat(),
        brewTemp = brewTemp.toFloat(),
        maxTotalVolumeMl = maxTotalVolumeMl.toInt(),
        preinfuseStepCount = preinfuseStepCount.toInt(),
        tankTemperatureC = tankTemperatureC.toFloat(),
        segments = segments,
        targetRatio = targetRatio?.toFloat(),
        yieldModeEdited = true,
    )
}

/** A profile's ratio in ratio mode, `null` in grams (the editors' seed). */
val coffee.crema.profiles.CremaProfile.ratioOrNull: Double?
    get() = targetRatio.toDouble().takeIf { yieldMode == "ratio" }

private fun yieldTargetJson(ratio: Double?, yieldG: Double): String =
    if (ratio != null) """{"mode":"ratio","value":$ratio}""" else """{"mode":"grams","value":$yieldG}"""

/**
 * The editors' `g | 1:x` toggle (#662): the same yield in the other mode, by
 * the core's rule (`switch_yield_mode`): grams → ratio is yield ÷ dose,
 * ratio → grams the resolved grams. Returns the new ratio (`null` = grams)
 * and the grams.
 */
fun switchEditorYield(ratio: Double?, dose: Double, yieldG: Double): Pair<Double?, Double> {
    val out = coffee.crema.core.switchYieldModeJson(
        """{"target":${yieldTargetJson(ratio, yieldG)},"doseG":$dose,"fallbackG":$yieldG}""",
    )
    val target = kotlinx.serialization.json.Json.parseToJsonElement(out).jsonObject["target"]!!.jsonObject
    val value = target["value"]!!.jsonPrimitive.double
    return if (target["mode"]!!.jsonPrimitive.content == "ratio") value to yieldG else null to value
}

/** The grams the core resolves for the editor's yield ("= 37.2 g" in ratio mode). */
fun editorYieldG(ratio: Double?, dose: Double, yieldG: Double): Double = runCatching {
    val out = coffee.crema.core.resolveYieldGJson(
        """{"target":${yieldTargetJson(ratio, yieldG)},"doseG":$dose,"fallbackG":$yieldG}""",
    )
    kotlinx.serialization.json.Json.parseToJsonElement(out).jsonObject["yieldG"]!!.jsonPrimitive.double
}.getOrDefault(yieldG)
