package coffee.crema.ui.screens

import coffee.crema.profiles.SegmentEdit
import coffee.crema.ui.MainViewModel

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
    )
}
