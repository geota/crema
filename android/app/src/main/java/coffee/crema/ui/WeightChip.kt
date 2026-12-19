package coffee.crema.ui

import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.core.WeightChipShows

/**
 * Brew's one weight chip with two scales (#665, the owner's Option A in
 * `planning/designs/dual/brew-chip-options.html`): the readout row's single
 * weight tile follows what matters now.
 *
 * - The dose scale (weighing, then the weighed dose) until a shot starts.
 * - The cup scale (the live yield) during the shot: "↻ now the cup".
 * - The cup's result after it, until the cup comes off (or 30 s): "shot ·
 *   then the dose".
 * - Then the dose again.
 *
 * With no dose scale it is today's Weight tile. During a recipe run it stays
 * on the cup scale (the runner shows the weighed coffee as its own tile). A
 * tap tares whichever scale the chip is showing. The core decides which
 * scale (`weight_chip`, [LiveTelemetry.weightChip]); the words are here.
 */
enum class ChipScale { CUP, DOSE }

/** What the chip shows. [valueG] null = no reading ("—"). */
data class WeightChip(
    val scale: ChipScale,
    /** The eyebrow: "Weight" (one scale, as today), "Dose" or "Cup". */
    val label: String,
    val valueG: Float?,
    /** The line under the value (tablet), or null for today's target line. */
    val sub: String?,
    /** The phone's shorter line under the value, or null. */
    val phoneSub: String?,
    /** The dose held steady: the value is Brew's dose ("weighed" tag). */
    val weighed: Boolean = false,
)

/** Everything the chip reads: the core's choice and the dose follow. */
data class WeightChipInput(
    /** Which scale the core says the chip follows (`weight_chip`); null
     *  before the first answer: today's tile. */
    val shows: WeightChipShows?,
    val doseFollow: DoseFollowView?,
    /** The dose scale's live weight, grams: net of a container on it (#670). */
    val doseLiveG: Float?,
    /** The dose scale's name ("Skale II"). */
    val doseName: String,
    /** The cup scale's live weight, grams. */
    val cupLiveG: Float?,
    /** The yield target, grams, for the weighed dose's ratio. */
    val yieldG: Float?,
    /** The weighed dose's time ("7:38"), from its capture's wall clock. */
    val clock: (Long) -> String,
    /** A container is on the dose scale untared (#670): nothing to tare. */
    val noTare: Boolean = false,
)

/** The chip for [i]: the core picks the scale; the words are the shell's. */
fun weightChip(i: WeightChipInput): WeightChip {
    val cup = { label: String, sub: String?, phoneSub: String? -> WeightChip(ChipScale.CUP, label, i.cupLiveG, sub, phoneSub) }
    when (i.shows) {
        null, WeightChipShows.Scale -> return cup("Weight", null, null)
        WeightChipShows.Cup -> return cup("Cup", "↻ now the cup", "↻ now the cup")
        WeightChipShows.CupAfterShot -> return cup("Cup", "shot · then the dose", "shot done")
        WeightChipShows.DoseGone -> return cup("Cup", "dose scale gone", "dose scale gone")
        WeightChipShows.Dose -> Unit
    }
    val f = i.doseFollow
    val dose = { sub: String, phoneSub: String -> WeightChip(ChipScale.DOSE, "Dose", i.doseLiveG ?: f?.liveG, sub, phoneSub) }
    return when (f?.status) {
        DoseFollowStatus.Captured -> {
            val at = f.capturedAtMs?.let(i.clock)
            val ratio = f.doseG?.let { d -> i.yieldG?.let { y -> formatRatio(d, y) } }
            WeightChip(
                ChipScale.DOSE, "Dose", f.doseG ?: i.doseLiveG,
                sub = listOfNotNull(i.doseName, at, ratio).joinToString(" · "),
                phoneSub = at?.let { "weighed $it" } ?: "weighed",
                weighed = true,
            )
        }
        DoseFollowStatus.Weighing -> dose("${i.doseName} · weighing…${if (i.noTare) " · no tare needed" else ""}", "weighing…")
        DoseFollowStatus.Paused -> dose("${i.doseName} · following paused", "paused")
        DoseFollowStatus.Used -> dose("${i.doseName} · used · weigh again", "weigh again")
        else -> dose("${i.doseName} · ${if (i.noTare) "no tare needed" else "tare, then weigh"}", i.doseName)
    }
}

/** The chip's input from this state and the live readouts. */
fun MainUiState.weightChipInput(live: LiveTelemetry, yieldG: Float?, noTare: Boolean = false): WeightChipInput = WeightChipInput(
    shows = live.weightChip,
    doseFollow = doseFollow,
    doseLiveG = live.doseScaleWeightG?.let { live.doseScaleNetG ?: it },
    doseName = doseFollow?.scaleName ?: doseScale.rememberedName ?: "Dose scale",
    cupLiveG = live.scaleWeightG,
    yieldG = yieldG,
    clock = ::shortClock,
    noTare = noTare,
)
