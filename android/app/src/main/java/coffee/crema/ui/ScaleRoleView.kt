package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ScaleRole
import coffee.crema.ui.components.scaleLabel

/** Device identity and operation availability, not editable settings. Hub
 * ownership is resolved here so the phone/tablet rows render only permitted
 * actions and never read the local saved identities on a remote. */
internal data class ScaleRoleView(
    val title: String,
    val identity: String,
    val connected: Boolean,
    val status: String,
    val linkAction: String?,
    val linkActionEnabled: Boolean,
    val linkActive: Boolean,
    val showRetry: Boolean,
    val showAssignmentActions: Boolean,
    val canChooseAnother: Boolean,
    val canForget: Boolean,
)

internal fun MainUiState.scaleRoleView(role: ScaleRole): ScaleRoleView {
    val cup = role == ScaleRole.Cup
    val kind = if (cup) "Brew scale" else "Dose scale"
    val remote = multiDevice.proxyRole == "secondary"
    val link = if (cup) scaleState else doseScale.link
    val reconnecting = if (cup) scaleReconnecting else doseScale.reconnecting
    val address = if (remote) null else if (cup) rememberedScaleAddress else doseScale.rememberedAddress
    val hub = if (cup) mirror?.snapshot?.brewScale else mirror?.doseScale
    val name = if (remote) hub?.name ?: scaleName.takeIf { cup } else if (cup) scaleName ?: rememberedScaleName else doseScale.rememberedName
    val localConnected = link == ScaleBleManager.State.READY
    val connected = if (remote) hub?.connected ?: (cup && localConnected) else localConnected
    val busy = link.isConnectingScale() || reconnecting
    val identity = when {
        address == null && name == null -> if (remote) "No hub scale reported" else "No scale assigned"
        remote -> listOfNotNull(name ?: "Scale", hub?.shortId).joinToString(" · ")
        else -> scaleLabel(name, address)
    }
    val idle = scaleAssignmentIdle()
    // Forget and Choose another stay offered while a connect or reconnect is
    // under way: a scale that never comes back must not hide them (owner
    // report 2026-12-11). Either one cancels the attempt first.
    val canAssign = !remote && address != null
    return ScaleRoleView(
        title = if (remote) "$kind · Hub" else kind,
        identity = identity,
        connected = connected,
        status = when {
            connected -> "Connected"
            reconnecting -> "Reconnecting…"
            busy -> "Connecting…"
            else -> "Not connected"
        },
        linkAction = if (remote && !cup) null else when {
            localConnected -> "Disconnect"
            busy -> "Cancel"
            address != null || remote -> "Reconnect"
            else -> "Pair"
        },
        linkActionEnabled = (!remote || cup) && (localConnected || busy || remote || (bluetoothOn && (address != null || idle))),
        linkActive = localConnected || busy,
        // Both roles, from the first attempt: a retry abandons a stuck one.
        showRetry = !remote && address != null && busy,
        showAssignmentActions = canAssign,
        canChooseAnother = canAssign && idle && bluetoothOn,
        canForget = canAssign && idle,
    )
}
