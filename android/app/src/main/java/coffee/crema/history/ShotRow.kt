package coffee.crema.history

import coffee.crema.core.BrewSeries
import coffee.crema.core.ShotBean
import coffee.crema.core.ShotSummary
import coffee.crema.ui.TelemetrySample
import kotlinx.serialization.json.JsonObject

/*
 * A History row without its telemetry (#310 P4a, SPEC §4). The history store's
 * memory holds these (#310 A3b; the UI state holds none): every field of a [StoredShot] except `samples`, `profile` and
 * `brewSeries`, plus the row's [ShotSummary] (peaks, sample counts and the row
 * chart's spark). The heavy parts load per shot through
 * `HistoryStore.loadShot`, so no list holds a curve, and the compiler finds
 * every reader of one: a [ShotRow] has no `samples` to read as empty.
 *
 * The light fields are [ShotMeta], shared with [StoredShot], so the filters,
 * labels and stats read either. `ShotRowFieldsTest` checks the two types keep
 * the same light fields.
 */

/** The flow-estimated cup weight, grams, of a shot no scale weighed; null when
 *  it has a yield. Shown marked as an estimate, never as the yield. */
val ShotMeta.shownEstimateG: Float? get() = estimatedYieldG?.takeIf { yieldG == null && it > 0f }

/** "36.0g est." for [ShotMeta.shownEstimateG], or null. */
fun ShotMeta.estimateLabel(weightUnit: String): String? = shownEstimateG?.let {
    val m = coffee.crema.ui.convertWeight(it, weightUnit)
    "${m.value}${m.unit} est."
}

/** "35.2 g est. · learned from 12 weighed shots" (#675, §9.6.8) for a
 *  shot whose estimate a learned retention made; [suffix] is the core's
 *  (empty with the standard values, and then no line). */
fun ShotMeta.estimateModelLine(weightUnit: String, suffix: String): String? =
    shownEstimateG?.takeIf { suffix.isNotEmpty() }?.let {
        val m = coffee.crema.ui.convertWeight(it, weightUnit)
        "${m.value} ${m.unit} est.$suffix"
    }

/** "Stopped with the scale button", as the live Last shot card says it (#700); null for any other stop. */
fun ShotMeta.scaleStopLine(): String? = "Stopped with the scale button".takeIf { stopByScaleButton }

/** What a [StoredShot] and a [ShotRow] share: everything but the heavy parts. */
interface ShotMeta {
    val id: String
    val completedAtMs: Long
    val durationMs: Long
    val yieldG: Float?
    val doseG: Float?
    val bagDebitG: Float?
    val debitNow: DebitNow?
    val grindSetting: String?
    val yieldTargetG: Float?
    val peakPressure: Float?
    val peakTemp: Float?
    val peakWeightG: Float?
    val profileName: String?
    val profileId: String?
    val bean: ShotBean?
    val rating: Int?
    val notes: String?
    val nextPlan: String?
    val barista: String?
    val drinker: String?
    val grinderModel: String?
    val grinderId: String?
    val tags: List<String>
    val preinfuseTargetS: Float?
    val stopOnWeight: Boolean?
    val autoTare: Boolean?
    val stopReason: String?
    val stopEstimated: Boolean
    val stopByScaleButton: Boolean
    /** What Crema did to the shot's steps ([StepFacts]). */
    val stepFacts: StepFacts
    val estimatedYieldG: Float?
    /** The DE1's flow-calibration multiplier the shot ran with (core
     *  `StoredShot::flow_multiplier`, #673); null when unknown or older. */
    val flowMultiplier: Float?
    /** The weighed shots behind the estimate's learned retention (core
     *  `StoredShot::estimate_model_shots`, #675); null with the standard values. */
    val estimateModelShots: Int?
    val privacy: String?
    val visualizerId: String?
    val decentId: String?
    val visualizerUpdatedAt: Long?
    val pinned: Boolean
    val matchMark: Boolean
    val replay: Boolean
    val mirrorCopy: Boolean
    /** What a connected grinder reported for the shot (core
     *  `StoredShot::grinder_observed`, a `ShotGrinderObservation`), kept as
     *  JSON so a newer build's fields survive a re-save here; null = none. */
    val grinderObserved: kotlinx.serialization.json.JsonObject?
    /** Grinding speed, rpm (core `StoredShot::grind_rpm`). */
    val grindRpm: Int?
    val machineSerial: String?
    val machineFirmware: String?
    val machineModel: String?
    val brewMethod: String?
    val brewMethodLabel: String?
    val recipeName: String?
    val waterG: Float?
    /** Measured strength, % (core `ShotMetadata::tds`). */
    val tds: Float?
    /** Extraction yield, % (core `ShotMetadata::extraction_yield`). */
    val extractionYield: Float?
    val brewTempC: Float?
    /** The recipe run this row was part of (core `StoredShot.run`, a
     *  `RunRef`): stamped by the core and never rewritten here. Kept as the
     *  JSON it came in, so a newer build's fields survive a re-save and a
     *  damaged ref never makes the row unreadable; null = not in a run. */
    val run: kotlinx.serialization.json.JsonElement?
    /** The one light row of a run with neither a shot nor a brew (core
     *  `StoredShot.run_only`). */
    val runOnly: Boolean
    /** Where [doseG] came from (core `ShotMetadata.dose_source`, #664):
     *  `"scale"`, `"typed"` or `"profile"`. Kept as the core's string, so a
     *  newer build's value survives a re-save; null on older rows. */
    val doseSource: String?
    /** The dose-scale capture the shot locked (core
     *  `ShotMetadata.dose_weighed`), kept through a dose edit ("18.4 g ·
     *  typed (weighed 18.1 g)"). Kept as JSON, as [grinderObserved] is. */
    val doseWeighed: JsonObject?
}

/** One History row: a [StoredShot] without its series, profile and brew series, with its [summary]. */
data class ShotRow(
    override val id: String,
    override val completedAtMs: Long,
    override val durationMs: Long,
    override val yieldG: Float? = null,
    override val doseG: Float? = null,
    override val bagDebitG: Float? = null,
    /** [StoredShot.debitNow]. */
    override val debitNow: DebitNow? = null,
    override val grindSetting: String? = null,
    override val yieldTargetG: Float? = null,
    override val peakPressure: Float? = null,
    override val peakTemp: Float? = null,
    override val peakWeightG: Float? = null,
    override val profileName: String? = null,
    override val profileId: String? = null,
    override val bean: ShotBean? = null,
    override val rating: Int? = null,
    override val notes: String? = null,
    override val nextPlan: String? = null,
    override val barista: String? = null,
    override val drinker: String? = null,
    override val grinderModel: String? = null,
    override val grinderId: String? = null,
    override val tags: List<String> = emptyList(),
    override val preinfuseTargetS: Float? = null,
    override val stopOnWeight: Boolean? = null,
    override val autoTare: Boolean? = null,
    override val stopReason: String? = null,
    override val stopEstimated: Boolean = false,
    override val stopByScaleButton: Boolean = false,
    override val stepFacts: StepFacts = StepFacts(),
    override val estimatedYieldG: Float? = null,
    override val flowMultiplier: Float? = null,
    override val estimateModelShots: Int? = null,
    override val privacy: String? = null,
    override val visualizerId: String? = null,
    override val decentId: String? = null,
    override val visualizerUpdatedAt: Long? = null,
    override val pinned: Boolean = false,
    override val matchMark: Boolean = false,
    override val replay: Boolean = false,
    override val mirrorCopy: Boolean = false,
    override val grinderObserved: kotlinx.serialization.json.JsonObject? = null,
    override val grindRpm: Int? = null,
    override val machineSerial: String? = null,
    override val machineFirmware: String? = null,
    override val machineModel: String? = null,
    override val brewMethod: String? = null,
    override val brewMethodLabel: String? = null,
    override val recipeName: String? = null,
    override val waterG: Float? = null,
    override val tds: Float? = null,
    override val extractionYield: Float? = null,
    override val brewTempC: Float? = null,
    override val run: kotlinx.serialization.json.JsonElement? = null,
    override val runOnly: Boolean = false,
    override val doseSource: String? = null,
    override val doseWeighed: JsonObject? = null,
    /** Peaks, sample counts and the row chart, from the core when the series was last written. */
    val summary: ShotSummary,
) : ShotMeta

/** [this] as a row with [summary]: its series, profile and brew series left behind. */
fun StoredShot.toRow(summary: ShotSummary): ShotRow = ShotRow(
    id = id, completedAtMs = completedAtMs, durationMs = durationMs, yieldG = yieldG, doseG = doseG,
    bagDebitG = bagDebitG, debitNow = debitNow, grindSetting = grindSetting, yieldTargetG = yieldTargetG, peakPressure = peakPressure,
    peakTemp = peakTemp, peakWeightG = peakWeightG, profileName = profileName, profileId = profileId, bean = bean, rating = rating,
    notes = notes, nextPlan = nextPlan, barista = barista, drinker = drinker, grinderModel = grinderModel, grinderId = grinderId,
    tags = tags, preinfuseTargetS = preinfuseTargetS, stopOnWeight = stopOnWeight, autoTare = autoTare,
    stopReason = stopReason, stopEstimated = stopEstimated, stopByScaleButton = stopByScaleButton, stepFacts = stepFacts, estimatedYieldG = estimatedYieldG,
    flowMultiplier = flowMultiplier, estimateModelShots = estimateModelShots, privacy = privacy, visualizerId = visualizerId,
    decentId = decentId, visualizerUpdatedAt = visualizerUpdatedAt, pinned = pinned,
    // No mark without its pin: a build from before marks can unpin a shot and leave the flag.
    matchMark = matchMark && pinned, replay = replay, mirrorCopy = mirrorCopy,
    grinderObserved = grinderObserved, grindRpm = grindRpm, machineSerial = machineSerial,
    machineFirmware = machineFirmware, machineModel = machineModel, brewMethod = brewMethod,
    brewMethodLabel = brewMethodLabel, recipeName = recipeName, waterG = waterG, brewTempC = brewTempC,
    tds = tds, extractionYield = extractionYield, run = run, runOnly = runOnly, doseSource = doseSource, doseWeighed = doseWeighed, summary = summary,
)

/**
 * The full shot: this row's fields with the heavy parts given. Only a shot
 * loaded whole (`loadShot`) has them; a shot made here without them is light,
 * and nothing outside the store should read it as having no curve.
 */
fun ShotRow.withHeavy(
    samples: List<TelemetrySample>,
    profile: JsonObject?,
    brewSeries: BrewSeries?,
): StoredShot = StoredShot(
    id = id, completedAtMs = completedAtMs, durationMs = durationMs, yieldG = yieldG, doseG = doseG,
    bagDebitG = bagDebitG, debitNow = debitNow, grindSetting = grindSetting, yieldTargetG = yieldTargetG, peakPressure = peakPressure,
    peakTemp = peakTemp, peakWeightG = peakWeightG, profileName = profileName, profileId = profileId, profile = profile, bean = bean,
    rating = rating, notes = notes, nextPlan = nextPlan, barista = barista, drinker = drinker,
    grinderModel = grinderModel, grinderId = grinderId, samples = samples, tags = tags, preinfuseTargetS = preinfuseTargetS,
    stopOnWeight = stopOnWeight, autoTare = autoTare, stopReason = stopReason, stopEstimated = stopEstimated, stopByScaleButton = stopByScaleButton, stepFacts = stepFacts,
    estimatedYieldG = estimatedYieldG, flowMultiplier = flowMultiplier, estimateModelShots = estimateModelShots,
    privacy = privacy, visualizerId = visualizerId, decentId = decentId, visualizerUpdatedAt = visualizerUpdatedAt,
    pinned = pinned, matchMark = matchMark, replay = replay, mirrorCopy = mirrorCopy, grinderObserved = grinderObserved, grindRpm = grindRpm,
    machineSerial = machineSerial, machineFirmware = machineFirmware, machineModel = machineModel,
    brewMethod = brewMethod, brewMethodLabel = brewMethodLabel, recipeName = recipeName, waterG = waterG,
    brewTempC = brewTempC, tds = tds, extractionYield = extractionYield, run = run, runOnly = runOnly, doseSource = doseSource, doseWeighed = doseWeighed,
    brewSeries = brewSeries,
)

/** [full]'s heavy parts under this row's fields: a loaded shot as the row now stands (an edit since the load wins). */
fun ShotRow.joined(full: StoredShot): StoredShot = withHeavy(full.samples, full.profile, full.brewSeries)

/** The row as the store keeps it in memory and in `row_json`: no heavy parts. */
internal fun ShotRow.light(): StoredShot = withHeavy(emptyList(), null, null)

/**
 * Manually logged: a method, and no telemetry of any kind. An unknown count
 * (the series couldn't be read) is not manual (SPEC §4): a measured row must
 * never turn editable. Mirrors [StoredShot.isManualLog].
 */
val ShotRow.isManualLog: Boolean
    get() = brewMethod != null && summary.sampleCount == 0u && summary.brewSampleCount == 0u

/** The summary says the shot has machine samples. Unknown is not a curve here; the store's `hasCurve` checks the file too. */
val ShotRow.summarisedCurve: Boolean get() = (summary.sampleCount ?: 0u) > 0u

/** The summary says the shot has a guided brew's scale series. */
val ShotRow.hasBrewSeries: Boolean get() = summary.brewSampleCount > 0u

/** Machine samples per the summary, null when unknown. */
val ShotRow.sampleCount: Int? get() = summary.sampleCount?.toInt()
