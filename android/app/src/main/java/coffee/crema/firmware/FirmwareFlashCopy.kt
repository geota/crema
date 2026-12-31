package coffee.crema.firmware

import coffee.crema.ble.De1BleManager
import coffee.crema.core.FirmwareChannel
import coffee.crema.core.FirmwareLabel
import coffee.crema.core.FirmwareArtifact
import coffee.crema.core.FirmwareImageCheck
import coffee.crema.core.FirmwareImageError
import coffee.crema.core.FlashBlocker
import coffee.crema.core.FlashFailure
import coffee.crema.core.FlashPhase
import coffee.crema.core.FlashStatus

// English copy for the firmware-update flow — web parity with
// `$lib/firmware/flash-copy.ts` and `source.ts` (`imageProblem`).

/** The alpha warning, one point per line. */
val ALPHA_POINTS: List<String> = listOf(
    "Firmware updates in Crema are alpha and have not yet been tried on a real DE1. Updating takes about 15 to 25 minutes.",
    "Crema writes only the DE1’s spare memory bank. Decent’s apps report that the DE1 switches to it only after checking every byte, so a failed update leaves the current firmware in place.",
    "Keep this device charging and near the DE1, and keep Crema open until it finishes.",
    "You’ll need to switch the DE1 off and on at the end.",
)

/** Under every failure before the verify request. */
const val STILL_SAFE =
    "Decent’s apps report that the DE1 stays on its previous firmware when an update stops before it is checked. The DE1 was left asleep. You can retry; the update starts again from the beginning."

/** When the verify outcome was lost. */
const val UNCONFIRMED =
    "The connection dropped or the DE1 didn’t answer while it was checking the firmware. The DE1 may be running either build. Switch it off and on and Crema will read which."

/** The link dropped while the DE1 checks the image: it keeps checking without it. */
const val VERIFY_OFFLINE =
    "The connection dropped while the DE1 checks the new firmware. Don’t switch it off: it keeps checking without Bluetooth. Crema waits up to 2 minutes for its answer, then tells you when to restart it."

/** While an interrupted erase may still be running. */
const val ERASE_SETTLING =
    "The DE1 may still be erasing. Crema keeps other commands away from it until it finishes (up to a minute)."

/** The exit confirmation on the power-cycle step. */
const val EXIT_QUESTION =
    "Exit without confirming the build? Switch the DE1 off and on before using it, and don’t start another update until it has restarted."

/** The cancel confirmation. */
fun cancelQuestion(installedBuild: UInt?): String =
    if (installedBuild == null) {
        "Stop the update? Your DE1 stays on its current build."
    } else {
        "Stop the update? Your DE1 stays on build $installedBuild."
    }

/** Under the power-cycle steps: what Crema sees right now. */
fun waitingText(s: FlashStatus): String {
    val old = s.restartedOnBuild
    val now = when {
        s.foreignMachine != null ->
            "A different DE1 is connected. Crema only accepts the build from the DE1 it updated: disconnect this one and connect that one, or exit."
        old != null && s.verifyUnconfirmed ->
            "The DE1 reports build $old, not ${s.targetBuild}. If it still says $old after you switch it off and on, the update didn’t take: your DE1 is fine on build $old, and you can exit and try again."
        old != null ->
            "The DE1 reconnected but reports build $old, not ${s.targetBuild}. Switch it off at the back, wait 10 seconds and switch it on again."
        s.machineRestarted && s.linkUp -> "The DE1 is connected. Reading its build…"
        s.machineRestarted -> "The DE1 is offline. Waiting for it to come back and report its build…"
        else -> "Waiting for the DE1 to be switched off…"
    }
    val unsure = if (s.identityUnknown && s.foreignMachine == null) {
        " Crema can’t confirm this is the DE1 it updated (no serial number to compare)."
    } else {
        ""
    }
    return "$now$unsure Crema keeps other commands away from the DE1 until then."
}

/** What the updater calls a build. The core decides; the serving channel doesn't. */
fun buildLabel(label: FirmwareLabel): String = when (label) {
    FirmwareLabel.Stable -> "Stable"
    FirmwareLabel.Older -> "Older build"
    FirmwareLabel.EarlyAccess -> "Early access"
    FirmwareLabel.NightlyDecenza -> "Nightly (Decenza)"
}

/** Who serves a channel's file. */
fun serverName(channel: FirmwareChannel): String = when (channel) {
    FirmwareChannel.Stable, FirmwareChannel.Beta, FirmwareChannel.Nightly -> "Decent"
    FirmwareChannel.NightlyDecenza -> "Decenza’s GitHub"
}

/** The start was refused: the file isn't the build the confirm step showed. */
fun notConfirmed(build: UInt): String =
    "The file is build $build, not the build you confirmed. Nothing was written to your DE1."

/** Why the file didn't arrive. Nothing goes to the DE1 before it is verified. */
fun downloadProblem(artifact: FirmwareArtifact, error: Exception): String {
    val server = serverName(artifact.channel)
    val gone = (error as? FirmwareHttpException)?.status in listOf(404, 410)
    val what = if (gone) {
        "$server no longer has the file for build ${artifact.build}."
    } else {
        "Couldn’t download the firmware from $server (${error.message ?: "network error"})."
    }
    return "$what Nothing was written to your DE1."
}

fun phaseLabel(phase: FlashPhase): String = when (phase) {
    FlashPhase.Preparing -> "Putting the DE1 to sleep"
    FlashPhase.Erasing -> "Erasing the spare memory bank"
    FlashPhase.Uploading -> "Sending firmware"
    FlashPhase.Verifying -> "DE1 is checking the firmware"
    FlashPhase.AwaitingPowerCycle -> "Switch the DE1 off and on"
    FlashPhase.Succeeded -> "Firmware updated"
    FlashPhase.Failed -> "Update stopped"
    FlashPhase.Cancelled -> "Update cancelled"
}

/** "About 14 min left" / "40 s left". */
fun etaText(status: FlashStatus): String {
    val s = status.etaSeconds?.toInt() ?: return ""
    val about = if (status.etaIsEstimate) "About " else ""
    return if (s >= 90) "$about${Math.round(s / 60.0)} min left" else "$about${maxOf(1, s)} s left"
}

fun blockerText(b: FlashBlocker): String = when (b) {
    FlashBlocker.NotConnected -> "Connect your DE1."
    FlashBlocker.NotReady -> "Wait for the DE1 to finish connecting."
    FlashBlocker.ReadOnlyMirror -> "This device is connected through a hub. Update the firmware from the hub."
    FlashBlocker.FlashInProgress -> "A firmware update is already running."
    FlashBlocker.BuildUnknown -> "The DE1 hasn’t reported its firmware build yet."
    FlashBlocker.ModelUnknown -> "The DE1 hasn’t reported its model yet."
    is FlashBlocker.UnsupportedModel ->
        if (b.content.model >= 128u) {
            "Bengle firmware can’t be updated from Crema yet."
        } else {
            "Crema doesn’t recognise this DE1 model (${b.content.model}), so it won’t update it."
        }
    FlashBlocker.StateUnknown -> "The DE1 hasn’t reported its state yet."
    is FlashBlocker.MachineBusy -> "Wait until the DE1 is idle or asleep."
    FlashBlocker.Refilling -> "Refill the water tank first."
    FlashBlocker.RefillStopped -> "The DE1 gave up refilling. Refill the water tank first."
    FlashBlocker.MachineError -> "The DE1 reports an error. Clear it first."
    FlashBlocker.ShotInProgress -> "Wait for the shot, steam or hot water to finish."
    FlashBlocker.GuidedBrewActive -> "Finish the recipe first."
    FlashBlocker.ProfileUploading -> "Wait for the profile upload to finish."
    FlashBlocker.MaintenanceRunning -> "Wait for the cleaning or descaling cycle to finish."
    FlashBlocker.LowPower -> "Plug this device in, or charge it above 50 %."
}

fun failureText(f: FlashFailure): String = when (f) {
    is FlashFailure.LinkLost -> "The DE1 disconnected during the update."
    is FlashFailure.WriteFailed -> "A Bluetooth write failed (${f.content.message})."
    is FlashFailure.AckTimeout -> "The DE1 stopped answering."
    FlashFailure.EraseTimeout -> "The DE1 didn’t finish erasing within a minute."
    is FlashFailure.VerifyFailed ->
        "The DE1 found a damaged block at 0x${f.content.first_error.toString(16).padStart(6, '0')} and kept its current firmware."
}

/** Plain-English reason a firmware file from [source] was refused. */
fun imageProblem(check: FirmwareImageCheck, channel: FirmwareChannel): String = when (val e = check.error) {
    is FirmwareImageError.TooShort -> "This file is too small to be DE1 firmware."
    FirmwareImageError.BengleImage -> "This is Bengle firmware. Crema only updates classic DE1 machines."
    is FirmwareImageError.NotADe1Image -> "This file isn’t DE1 firmware."
    is FirmwareImageError.NotInManifest ->
        "${serverName(channel)} is serving DE1 build ${e.content.build}, but not a copy Crema has verified (it may be newer, or damaged). Crema only installs builds it knows byte for byte; update Crema to get it."
    is FirmwareImageError.Malformed -> "This file failed a firmware check (${e.content.reason})."
    null -> "This file could not be checked."
}

/** The power rule: charging, or battery at 50 % or more. */
fun powerOk(charging: Boolean, levelPercent: Int?): Boolean =
    charging || levelPercent == null || levelPercent >= 50

/** What the power-cycle step offers for the DE1 link ([powerCycleLinkAction]). */
enum class PowerCycleLinkAction { Connect, ConnectNow, Disconnect }

/**
 * Which link control the power-cycle step offers (audit r7 M-1 / L-1, r8
 * L-1). The modal covers the app while the flash holds the DE1, so the step
 * carries them: Disconnect when a different DE1 is connected; Connect when
 * no DE1 is linked; a quieter Connect now while a scan or connect is under
 * way (a reconnect may be chasing the wrong DE1, or be stuck without a
 * permission, and a connect replaces it); nothing while a link is being set
 * up.
 */
fun powerCycleLinkAction(s: FlashStatus, state: De1BleManager.State): PowerCycleLinkAction? = when (state) {
    De1BleManager.State.READY -> if (s.foreignMachine != null) PowerCycleLinkAction.Disconnect else null
    De1BleManager.State.DISCOVERING, De1BleManager.State.SUBSCRIBING -> null
    De1BleManager.State.SCANNING, De1BleManager.State.CONNECTING -> PowerCycleLinkAction.ConnectNow
    De1BleManager.State.IDLE, De1BleManager.State.DISCONNECTED -> PowerCycleLinkAction.Connect
}
