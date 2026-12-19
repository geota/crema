package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.core.ScaleRole
import coffee.crema.ui.components.shortScaleId

/*
 * Devices › Scale's instrument rows (#988, direction C of
 * scale-page-redesign.md; the web twin is `#lib/scale/scale-rows.ts`): which
 * roles get a row, in what order, and the one status line and link action
 * each row shows. Display copy only; the states are the core's and the BLE
 * layer's. Pure, so the wording is unit-testable.
 */

/** A role's link, as a row shows it. */
internal enum class ScaleLink { CONNECTED, CONNECTING, RECONNECTING, DISCONNECTED }

/** The two scale roles, in the table's order (Dose, then Brew). */
internal enum class ScaleRowRole(val core: ScaleRole, val label: String, val job: String) {
    DOSE(ScaleRole.Dose, "Dose scale", "Beside the grinder. A steady weight fills Brew's dose."),
    BREW(ScaleRole.Cup, "Brew scale", "Under the cup. Stops shots by weight."),
}

internal fun ScaleRole.row(): ScaleRowRole = if (this == ScaleRole.Cup) ScaleRowRole.BREW else ScaleRowRole.DOSE

/** The role's link: on a remote, the hub's report. */
internal fun MainUiState.scaleLink(role: ScaleRowRole): ScaleLink {
    if (multiDevice.proxyRole == "secondary") {
        return if (scaleRoleView(role.core).connected) ScaleLink.CONNECTED else ScaleLink.DISCONNECTED
    }
    val brew = role == ScaleRowRole.BREW
    return scaleLink(
        if (brew) scaleState else doseScale.link,
        if (brew) scaleReconnecting else doseScale.reconnecting,
    )
}

internal fun scaleLink(state: ScaleBleManager.State, reconnecting: Boolean): ScaleLink = when {
    state == ScaleBleManager.State.READY -> ScaleLink.CONNECTED
    reconnecting -> ScaleLink.RECONNECTING
    state.isConnectingScale() -> ScaleLink.CONNECTING
    else -> ScaleLink.DISCONNECTED
}

/** Whether the role has a scale: remembered, its link up or coming up, or
 *  (on a remote) the hub reports one. */
internal fun MainUiState.scaleAssigned(role: ScaleRowRole): Boolean {
    if (multiDevice.proxyRole == "secondary") {
        return if (role == ScaleRowRole.BREW) mirror?.snapshot?.brewScale != null else mirror?.doseScale != null
    }
    val remembered = if (role == ScaleRowRole.BREW) rememberedScaleAddress != null else doseScale.rememberedAddress != null
    return remembered || scaleLink(role) != ScaleLink.DISCONNECTED
}

/** The rows the table shows: one per assigned role, Dose first, as in Brew's
 *  "dose → yield" (owner decision 2026-12-11, answer 1). */
internal fun assignedRoles(brew: Boolean, dose: Boolean): List<ScaleRowRole> =
    listOfNotNull(ScaleRowRole.DOSE.takeIf { dose }, ScaleRowRole.BREW.takeIf { brew })

internal fun MainUiState.assignedScaleRoles(): List<ScaleRowRole> =
    assignedRoles(brew = scaleAssigned(ScaleRowRole.BREW), dose = scaleAssigned(ScaleRowRole.DOSE))

/** What the row's head offers for the link, beside the cog. */
internal enum class RowLinkAction { CONNECTING, RETRY, RECONNECT }

/** Connected rows show the battery instead; the rest offer the next step. */
internal fun rowLinkAction(link: ScaleLink): RowLinkAction? = when (link) {
    ScaleLink.CONNECTED -> null
    ScaleLink.CONNECTING -> RowLinkAction.CONNECTING
    ScaleLink.RECONNECTING -> RowLinkAction.RETRY
    ScaleLink.DISCONNECTED -> RowLinkAction.RECONNECT
}

/** A row's status line. [lead] (the start of [text]) takes [tone]'s colour:
 *  "Steady" in green, "Reconnecting…" in amber. */
internal data class RowStatus(val text: String, val tone: Tone? = null, val lead: String? = null) {
    enum class Tone { OK, WARN }
}

private val reconnecting = RowStatus("Reconnecting…", RowStatus.Tone.WARN, "Reconnecting…")

/** The brew row: live, with the scale's own timer and flow while it reports them. */
internal fun brewRowStatus(link: ScaleLink, timer: String?, flowGs: Float?): RowStatus = when (link) {
    ScaleLink.CONNECTING -> RowStatus("Connecting…")
    ScaleLink.RECONNECTING -> reconnecting
    ScaleLink.DISCONNECTED -> RowStatus("Disconnected for this session.")
    ScaleLink.CONNECTED -> RowStatus(
        listOfNotNull("Live", timer?.let { "timer $it" }, flowGs?.let { fmt("%.1f g/s", it.toDouble()) }).joinToString(" · "),
    )
}

/** The wall clock's "7:38" for a Unix ms time. */
private fun clockTime(ms: Long): String =
    java.text.SimpleDateFormat("H:mm", java.util.Locale.getDefault()).format(java.util.Date(ms))

/** The dose row: the dose follow's states in a row's few words (web's
 *  scale-rows.ts). A dropped scale keeps its last weigh. */
/** The dose row before a weigh. */
internal const val TARE_THEN_WEIGH = "Tare, then weigh"

internal fun doseRowStatus(view: DoseFollowView?, link: ScaleLink, fillBrew: Boolean, unit: String): RowStatus {
    val g = { v: Float -> convertWeight(v, unit).let { "${it.value} ${it.unit}" } }
    if (link == ScaleLink.CONNECTING) return RowStatus("Connecting…")
    if (link == ScaleLink.RECONNECTING) {
        return if (view?.doseG != null) reconnecting.copy(text = "Reconnecting… · last weigh holds") else reconnecting
    }
    if (link == ScaleLink.DISCONNECTED) {
        return RowStatus(view?.capturedAtMs?.let { "Disconnected · last weigh ${clockTime(it.toLong())}" } ?: "Disconnected for this session.")
    }
    val v = view ?: return RowStatus(TARE_THEN_WEIGH)
    return when (v.status) {
        DoseFollowStatus.Off -> RowStatus(if (fillBrew) TARE_THEN_WEIGH else "Shows a weight · doesn't fill Brew's dose")
        DoseFollowStatus.Waiting -> if (v.aboveRange == true && v.liveG != null) {
            RowStatus("${g(v.liveG!!)} on the scale · tare with the cup on")
        } else {
            RowStatus(TARE_THEN_WEIGH)
        }
        DoseFollowStatus.Weighing -> RowStatus("Weighing… holds when steady")
        DoseFollowStatus.Captured -> RowStatus("Steady · fills Brew's dose", RowStatus.Tone.OK, "Steady")
        DoseFollowStatus.Used -> RowStatus(v.usedAtMs?.let { "Used by the ${clockTime(it.toLong())} shot · weigh again" } ?: "Used · weigh again")
        DoseFollowStatus.Typed -> RowStatus("The next steady weigh replaces it")
        DoseFollowStatus.Held -> RowStatus(v.doseG?.let { "Held · next shot ${g(it)}" } ?: "Held for the next shot")
        DoseFollowStatus.Paused -> RowStatus("Following paused for today")
        DoseFollowStatus.Stale -> RowStatus(v.capturedAtMs?.let { "Disconnected · last weigh ${clockTime(it.toLong())}" } ?: "Disconnected")
    }
}

/** The grams a row shows, and whether they are greyed: the live weight while
 *  connected; a dropped dose scale keeps its last weigh; else no number. */
internal fun rowGrams(role: ScaleRowRole, link: ScaleLink, liveG: Float?, lastDoseG: Float?): Pair<Float?, Boolean> = when {
    link == ScaleLink.CONNECTED -> liveG to false
    role == ScaleRowRole.DOSE && link != ScaleLink.CONNECTING && lastDoseG != null -> lastDoseG to true
    else -> null to true
}

/** The scale's built-in timer as "M:SS", or null before it reports one. */
internal fun timerClock(ms: Long?): String? {
    if (ms == null) return null
    val total = ms / 1000
    return "${total / 60}:${(total % 60).toString().padStart(2, '0')}"
}

/** The row head's meta: model · short id · battery (while connected). */
internal fun rowMeta(name: String?, address: String?, battery: Int?, connected: Boolean): String =
    listOfNotNull(
        name?.takeIf { it.isNotBlank() } ?: "Scale",
        shortScaleId(address),
        battery?.takeIf { connected }?.let { "$it%" },
    ).joinToString(" · ")
