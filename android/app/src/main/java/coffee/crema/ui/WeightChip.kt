package coffee.crema.ui

import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.core.MachineState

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
 * tap tares whichever scale the chip is showing.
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

/** Everything the chip reads, from the UI state and the live readouts. */
data class WeightChipInput(
    /** A dose scale is connected (its link READY). */
    val doseScaleReady: Boolean,
    /** A dose scale is remembered: gone, the chip says so. */
    val doseScaleRemembered: Boolean,
    val doseFollow: DoseFollowView?,
    /** The dose scale's live weight, grams. */
    val doseLiveG: Float?,
    /** The dose scale's name ("Skale II"). */
    val doseName: String,
    /** The cup scale's live weight, grams. */
    val cupLiveG: Float?,
    /** An espresso shot is running. */
    val shotRunning: Boolean,
    /** The chip still shows the shot's result ([WeightChipPhase]). */
    val afterShot: Boolean,
    /** A recipe (guided brew) is running. */
    val recipeRunning: Boolean,
    /** The yield target, grams, for the weighed dose's ratio. */
    val yieldG: Float?,
    /** The weighed dose's time ("7:38"), from its capture's wall clock. */
    val clock: (Long) -> String,
)

/** The chip for [i]. */
fun weightChip(i: WeightChipInput): WeightChip {
    val cup = { label: String, sub: String?, phoneSub: String? -> WeightChip(ChipScale.CUP, label, i.cupLiveG, sub, phoneSub) }
    // One scale (or none remembered), or a recipe run: today's Weight tile.
    if (!i.doseScaleRemembered || i.recipeRunning) return cup("Weight", null, null)
    if (i.shotRunning) return cup("Cup", "↻ now the cup", "↻ now the cup")
    if (i.afterShot) return cup("Cup", "shot · then the dose", "shot done")
    if (!i.doseScaleReady) {
        // Dropped or asleep after it was here: say so. Not connected yet this
        // launch: today's tile, no alarm.
        return if (i.doseFollow?.status == DoseFollowStatus.Stale) cup("Cup", "dose scale gone", "dose scale gone") else cup("Weight", null, null)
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
        DoseFollowStatus.Weighing -> dose("${i.doseName} · weighing…", "weighing…")
        DoseFollowStatus.Paused -> dose("${i.doseName} · following paused", "paused")
        DoseFollowStatus.Used -> dose("${i.doseName} · used · weigh again", "weigh again")
        else -> dose("${i.doseName} · tare, then weigh", i.doseName)
    }
}

/**
 * When the chip keeps the shot's result: from the shot's end until the cup
 * comes off the scale (it reads at most [CUP_OFF_G]: a tared cup lifted reads
 * below zero) or [AFTER_SHOT_MS] pass, whichever is first. Main thread, one
 * per screen ([androidx.compose.runtime.remember]).
 */
class WeightChipPhase {
    private var running = false
    private var endedAtMs: Long? = null

    /** Whether the chip shows the shot's result now. */
    fun afterShot(shotRunning: Boolean, cupG: Float?, nowMs: Long): Boolean {
        if (shotRunning) {
            running = true
            endedAtMs = null
            return false
        }
        if (running) {
            running = false
            endedAtMs = nowMs
        }
        val end = endedAtMs ?: return false
        if (nowMs - end >= AFTER_SHOT_MS || (cupG != null && cupG <= CUP_OFF_G)) {
            endedAtMs = null
            return false
        }
        return true
    }

    companion object {
        /** The longest the chip keeps the shot's result, ms. */
        const val AFTER_SHOT_MS = 30_000L

        /** The cup is off: the cup scale reads this or less, grams. */
        const val CUP_OFF_G = 1f
    }
}

/** The chip's input from this state and the live readouts. [phase] keeps
 *  the shot's result; it reads the clock ([android.os.SystemClock]). */
fun MainUiState.weightChipInput(live: LiveTelemetry, phase: WeightChipPhase, recipeRunning: Boolean, yieldG: Float?): WeightChipInput {
    val shotRunning = machineStateName == MachineState.Espresso
    return WeightChipInput(
        doseScaleReady = doseScale.link == coffee.crema.ble.ScaleBleManager.State.READY ||
            // A remote: the hub's dose scale, as its relayed follow says.
            (proxyRole == "secondary" && doseFollow?.status.let { it != null && it != DoseFollowStatus.Off && it != DoseFollowStatus.Stale }),
        doseScaleRemembered = doseScale.rememberedAddress != null ||
            (proxyRole == "secondary" && doseFollow?.status.let { it != null && it != DoseFollowStatus.Off }),
        doseFollow = doseFollow,
        doseLiveG = live.doseScaleWeightG,
        doseName = doseFollow?.scaleName ?: doseScale.rememberedName ?: "Dose scale",
        cupLiveG = live.scaleWeightG,
        shotRunning = shotRunning,
        afterShot = phase.afterShot(shotRunning, live.scaleWeightG, android.os.SystemClock.elapsedRealtime()),
        recipeRunning = recipeRunning,
        yieldG = yieldG,
        clock = ::shortClock,
    )
}
