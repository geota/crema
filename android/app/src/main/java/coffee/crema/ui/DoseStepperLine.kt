package coffee.crema.ui

import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView

/**
 * What a scale adds to Brew's Dose stepper (#665, the dual-scale design's
 * DoseStates): a badge, the line under the stepper and at most one action.
 * The stepper itself is today's; with no scale to say anything, nothing is
 * added.
 */
data class DoseStepperLine(
    /** "Weighed" or "Typed" beside the label, or null. */
    val badge: String?,
    /** The line under the stepper, or null. */
    val line: String?,
    val action: DoseStepperAction? = null,
)

/** The one action under the Dose stepper. */
sealed interface DoseStepperAction {
    val label: String

    /** "Pause following": the dose scale stops filling the dose for today. */
    data object Pause : DoseStepperAction { override val label = "Pause following" }

    /** "Resume following". */
    data object Resume : DoseStepperAction { override val label = "Resume following" }

    /** One scale: the cup scale's steady weight becomes the dose. */
    data class UseCupWeight(override val label: String) : DoseStepperAction

}

/**
 * The Dose stepper's line for [view] (the core's dose follow, the hub's on a
 * remote). [doseName] names the dose scale; [cupScaleHere] is the cup scale's
 * link; [remote] drops the actions, which are the hub's; [g] formats grams in
 * the user's unit; [clock] formats a wall-clock ms as "7:38".
 */
fun doseStepperLine(
    view: DoseFollowView?,
    doseName: String,
    yieldG: Float?,
    cupScaleHere: Boolean,
    remote: Boolean,
    g: (Float) -> String,
    clock: (Long) -> String,
    /** "in Dosing cup (42.6 g) · no tare needed" (#670), or null. */
    vesselLine: String? = null,
): DoseStepperLine {
    val v = view ?: return DoseStepperLine(null, null)
    val act = { a: DoseStepperAction -> a.takeUnless { remote } }
    val doseHere = v.status != DoseFollowStatus.Off && v.status != DoseFollowStatus.Stale
    // The cup scale gone, the dose scale here: the shot has no weight to stop on.
    if (doseHere && !cupScaleHere) {
        return DoseStepperLine(
            badge(v.status), "no brew scale: shot stops on time and volume",
        )
    }
    return when (v.status) {
        DoseFollowStatus.Off -> {
            // One scale: the cup scale's steady weight in the dose range.
            val offer = v.cupOfferG ?: return DoseStepperLine(null, null)
            DoseStepperLine(null, "cup scale reads a steady ${g(offer)}", act(DoseStepperAction.UseCupWeight("Use ${g(offer)} as dose")))
        }
        DoseFollowStatus.Waiting -> {
            val live = v.liveG
            if (v.aboveRange == true && live != null) {
                DoseStepperLine(null, "${g(live)} on the scale · tare with the cup on")
            } else {
                DoseStepperLine(null, "$doseName · ${vesselLine ?: "tare, then weigh"}")
            }
        }
        DoseFollowStatus.Weighing ->
            DoseStepperLine(null, listOfNotNull("weighing…", v.liveG?.let(g), "holds when steady").joinToString(" · "))
        DoseFollowStatus.Captured -> {
            val ratio = v.doseG?.let { d -> yieldG?.let { y -> "ratio ${formatRatio(d, y)}" } }
            val parts = if (vesselLine != null) listOf(doseName, vesselLine) else listOfNotNull(doseName, v.capturedAtMs?.let(clock), ratio)
            DoseStepperLine("Weighed", parts.joinToString(" · "), act(DoseStepperAction.Pause))
        }
        DoseFollowStatus.Typed -> DoseStepperLine("Typed", "the next steady weigh replaces it")
        DoseFollowStatus.Held -> DoseStepperLine("Weighed", v.doseG?.let { "next shot: ${g(it)} weighed" } ?: "held for the next shot")
        DoseFollowStatus.Used ->
            DoseStepperLine(null, v.usedAtMs?.let { "used by the ${clock(it)} shot · weigh again" } ?: "used · weigh again")
        DoseFollowStatus.Paused -> DoseStepperLine(null, "following paused for today", act(DoseStepperAction.Resume))
        DoseFollowStatus.Stale ->
            DoseStepperLine(null, v.capturedAtMs?.let { "$doseName disconnected · last weigh ${clock(it)}" } ?: "$doseName disconnected")
    }
}

private fun badge(status: DoseFollowStatus): String? = when (status) {
    DoseFollowStatus.Captured, DoseFollowStatus.Held -> "Weighed"
    DoseFollowStatus.Typed -> "Typed"
    else -> null
}

/** "7:38": a wall-clock ms in the device's time zone. */
fun shortClock(ms: Long): String =
    java.text.SimpleDateFormat("H:mm", java.util.Locale.getDefault()).format(java.util.Date(ms))

/** The Dose stepper's line for this state (both shells' Brew sheets). */
fun MainUiState.doseStepperLine(vesselLine: String? = null): DoseStepperLine {
    // The dose scale's name: the core's (the hub's on a remote), else the remembered one.
    val doseName = doseFollow?.scaleName ?: doseScale.rememberedName ?: "Dose scale"
    return doseStepperLine(
        view = doseFollow,
        doseName = doseName,
        yieldG = resolvedCup?.yieldG?.value,
        cupScaleHere = scaleState == coffee.crema.ble.ScaleBleManager.State.READY,
        remote = multiDevice.proxyRole == "secondary",
        g = { v -> convertWeight(v, weightUnit).let { "${it.value} ${it.unit}" } },
        clock = ::shortClock,
        vesselLine = vesselLine,
    )
}
