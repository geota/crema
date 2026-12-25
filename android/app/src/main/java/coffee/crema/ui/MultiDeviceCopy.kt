package coffee.crema.ui

import coffee.crema.ble.BleTransport
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.proxy.DeviceInfo
import coffee.crema.ble.proxy.Peer

/*
 * The words and enablement of the multi-device surfaces (hub, remote,
 * normal), kept pure so both shells say the same thing and the tests can pin
 * them without composing a screen. Users see "hub" and "remote"; the code's
 * roles stay `primary` and `secondary`.
 */

/** The remote's status line: "Connecting through <hub>…" until the first
 *  Welcome since the pick ([connecting]), "Connected through <hub>",
 *  "Reconnecting to <hub>…" while its link redials, or "<hub> isn't
 *  connected to the machine" while the link is up but the hub's roster has no
 *  DE1. While redialing, "Couldn't verify <hub>…" once the re-find gave up
 *  ([refindGaveUp]), and "<hub> isn't a hub any more" when NSD lists its
 *  address as a device that turned Hub mode off ([hubStoppedHosting]). */
internal fun remoteStatusLine(
    hub: String,
    reconnecting: Boolean,
    hubHasMachine: Boolean,
    viewOnly: Boolean = false,
    refindGaveUp: Boolean = false,
    hubStoppedHosting: Boolean = false,
    connecting: Boolean = false,
): String =
    when {
        reconnecting && refindGaveUp -> hubUnverified(hub)
        reconnecting && hubStoppedHosting -> "$hub isn't a hub any more"
        connecting -> "Connecting through $hub…"
        reconnecting -> "Reconnecting to $hub…"
        !hubHasMachine -> "$hub isn't connected to the machine"
        viewOnly -> "Connected through $hub · view-only"
        else -> "Connected through $hub"
    }

/** The hub this remote connects through, by name: from its Welcome (then its
 *  snapshots), else the name it had when this device paired with the hub at
 *  the address it dials, else that address. */
internal fun MainUiState.remoteHubLabel(): String =
    multiDevice.mirroringPrimaryName.ifBlank {
        multiDevice.pairedHubs.firstOrNull { !it.superseded && it.host == multiDevice.proxyPrimaryHost }?.name ?: multiDevice.proxyPrimaryHost.ifBlank { "the hub" }
    }

/** The status line while this device is a remote, else null. Relay v4: a
 *  remote whose keys couldn't be read, or that must pair again after the
 *  upgrade, doesn't dial and says why (spec §6.3, §6.4). */
internal fun MainUiState.remoteStatus(): String? = when {
    multiDevice.proxyRole != "secondary" -> null
    multiDevice.relayKeysUnavailable -> keysUnavailableCopy(multiDevice.relayKeysDamaged)
    multiDevice.relayNeedsRepair -> upgradeRemote(remoteHubLabel())
    else -> remoteStatusLine(remoteHubLabel(), multiDevice.mirrorReconnecting, multiDevice.remoteHubHasMachine, multiDevice.mirrorViewOnly, multiDevice.refindGaveUp, multiDevice.hubStoppedHosting, multiDevice.remoteConnecting)
}

/** The phone Brew card's cue beside its readiness badge while this device is
 *  a remote: the same words as the status line, so it never says "Connected
 *  through" while the banner says the hub has no machine. Nor beside "Not
 *  connected": with no DE1 link here ([connected] false) while the hub has
 *  the machine (attaching, or disconnected on this device), there is no cue. */
internal fun MainUiState.remoteBrewCue(connected: Boolean): String? {
    val hubHasIt = !multiDevice.mirrorReconnecting && !multiDevice.remoteConnecting && multiDevice.remoteHubHasMachine
    return if (!connected && hubHasIt) null else remoteStatus()?.let { "· $it" }
}

/** The hub's DE1 as its roster lists it: a hub keeps the address while it
 *  looks for a DE1 it lost, so the link's state says whether it has it.
 *  FAILED, not CONNECTING, so a remote can't miss the drop. */
internal fun hubDe1(address: String, state: De1BleManager.State): DeviceInfo {
    val up = state == De1BleManager.State.DISCOVERING || state == De1BleManager.State.SUBSCRIBING || state == De1BleManager.State.READY
    return DeviceInfo(address, "DE1", "de1", (if (up) BleTransport.ConnState.CONNECTED else BleTransport.ConnState.FAILED).name)
}

/** The hub's cup scale as its roster lists it, as [hubDe1]. A remote attaches it when it
 *  turns CONNECTED: its attach needs no read, so a lost scale would show as connected. */
internal fun hubScale(address: String, name: String?, state: ScaleBleManager.State): DeviceInfo {
    val up = state == ScaleBleManager.State.DISCOVERING || state == ScaleBleManager.State.SUBSCRIBING || state == ScaleBleManager.State.READY
    return DeviceInfo(address, name ?: "Scale", "scale", (if (up) BleTransport.ConnState.CONNECTED else BleTransport.ConnState.FAILED).name)
}

/** A remote may connect the machine itself when its hub is unreachable, no
 *  longer holds the DE1, or couldn't be verified. */
internal fun MainUiState.canConnectDirectly(): Boolean =
    multiDevice.proxyRole == "secondary" && (multiDevice.mirrorReconnecting || !multiDevice.remoteHubHasMachine || multiDevice.refindGaveUp)

/** Why Hub mode can't be turned on here, or null: this device is a remote
 *  and its hub, which proved the pairing this device holds, has the DE1. */
internal fun MainUiState.hubModeBlockedReason(): String? =
    if (multiDevice.proxyRole == "secondary" && !multiDevice.mirrorReconnecting && multiDevice.remoteHubHasMachine) {
        "Turn off hub mode on ${remoteHubLabel()} first"
    } else {
        null
    }

/**
 * Whether [peer] is a hub this device has paired with: its advertised `kid`
 * starts one of this device's hub pins' ids, or, with no `kid`, its address
 * is a pinned hub's. NSD advertisements are unauthenticated, so this only
 * words the picker and the advice ("Paired", the hub's name). Nothing is
 * trusted on it: a pick dials with the pin's key, and only that hub's
 * handshake gets through (spec §6.1).
 */
internal fun MainUiState.isVerifiedHub(peer: Peer): Boolean {
    val kid = peer.kid
    return multiDevice.pairedHubs.any { pin -> !pin.superseded && if (kid != null) pin.id.startsWith(kid) else pin.host == peer.host }
}

/** A hub's picker line: "Paired", or unverified, and "Needs a Crema update"
 *  for one on the old protocol, which can't be picked (spec §4.8, §6.1). */
internal fun MainUiState.pickerLine(peer: Peer): String = when {
    !peer.upToDate -> "Needs a Crema update · ${peer.host}"
    isVerifiedHub(peer) -> "Paired · holds the DE1 · ${peer.host}"
    else -> "Says it's a hub · unverified · ${peer.host}"
}

/** A remote offers Pair again when it must pair before it dials: after the
 *  upgrade, or once its hub couldn't be verified (spec §6.3, §6.4). */
internal fun MainUiState.canPairAgain(): Boolean =
    multiDevice.proxyRole == "secondary" && !multiDevice.relayKeysUnavailable && (multiDevice.relayNeedsRepair || (multiDevice.mirrorReconnecting && multiDevice.refindGaveUp))

/**
 * The advice on a normal device while a discovered hub says it holds the DE1,
 * or null. Advisory only: an advertisement can't block Hub mode, since any
 * device on the LAN can send one. A verified hub ([isVerifiedHub]) is named;
 * any other is "a device on this network".
 */
internal fun MainUiState.discoveredHubWarning(): String? {
    if (multiDevice.proxyRole != "normal") return null
    val hub = multiDevice.hubHoldingMachine ?: return null
    val who = if (isVerifiedHub(hub)) "${hub.name} is already the hub for this machine" else UNVERIFIED_HUB
    return "$who — turning on Hub mode here will fail to connect while it holds the machine"
}

/** The Hub mode switch's subtitle. [device] is "tablet" or "phone". */
internal fun MainUiState.hubModeSubtitle(device: String): String {
    hubModeBlockedReason()?.let { return it }
    discoveredHubWarning()?.let { return it }
    return if (multiDevice.proxyRole == "primary") {
        "This $device will disconnect from the machine so another device can connect."
    } else {
        "Hold the machine on this $device so other devices can connect through it."
    }
}

/** The DE1 connect surfaces on a normal device while a discovered hub says it
 *  holds the machine: named for a verified hub, unverified otherwise. */
internal fun turnOffHubToConnect(hub: Peer, verified: Boolean): String =
    if (verified) {
        "Turn off hub mode on ${hub.name} to connect this device"
    } else {
        "$UNVERIFIED_HUB (“${hub.name}”, unverified) — turn off hub mode there to connect this device"
    }

/** [turnOffHubToConnect] for this state's [MainUiState.hubHoldingMachine], or null. */
internal fun MainUiState.turnOffHubCopy(): String? = multiDevice.hubHoldingMachine?.let { turnOffHubToConnect(it, isVerifiedHub(it)) }

/** The action that makes this device a remote of [hub]. An unverified hub
 *  isn't named: connecting to it asks to pair first. */
internal fun connectThroughLabel(hub: Peer, verified: Boolean): String =
    if (verified) "Connect through ${hub.name}" else "Connect through it"

private const val UNVERIFIED_HUB = "A device on this network says it's the hub"

// ── Relay v4 pairing and trust (spec §6). Every pairing string both shells
// show lives here, pinned by MultiDeviceCopyTest. ‹hub› and ‹remote› are the
// paired or advertised names. ─────────────────────────────────────────────

/** The core's refusal names the controller acts on (PROTOCOL.md §10). */
internal const val REFUSED_REVOKED = "Revoked"
internal const val REFUSED_NOT_PAIRED = "NotPaired"
internal const val REFUSED_HUB_STOPPED = "HubStopped"

/** §6.1: how many automatic attempts one tap runs. */
internal const val PAIR_ATTEMPTS = coffee.crema.ble.proxy.PairingDialer.MAX_PAIR_ATTEMPTS

/** What a remote shows when its hub refuses pairing or the session (spec
 *  §6.1's advisory table, §6.3), from the core's reason. */
internal fun refusalMessage(reason: String, hub: String): String {
    val name = hub.ifBlank { "The hub" }
    return when (reason) {
        REFUSED_REVOKED, REFUSED_NOT_PAIRED -> "$name removed this device. Pair again to reconnect."
        REFUSED_HUB_STOPPED -> "$name turned off Hub mode."
        "HubUnverified", "HostMismatch" -> hubUnverified(name)
        "HubOutdated" -> olderCrema(name)
        "Version", "VERSION" -> "Update Crema on both devices to connect."
        "PairingClosed", "PAIRING_CLOSED" ->
            "$name isn't accepting new devices. On $name, open Settings ▸ Advanced ▸ Paired devices ▸ Pair a device, then try again."
        "Busy", "BUSY" -> "$name is pairing another device. Try again in a moment."
        "LockedOut", "LOCKED_OUT" -> "$name paused pairing after too many wrong codes. Try again in a minute."
        "Cancelled", "CANCELLED" -> "Pairing was cancelled on $name."
        "Timeout", "TIMEOUT" -> "The code expired. Try again."
        coffee.crema.ble.proxy.PairingDialer.UNREACHABLE -> "Couldn't reach $name. Check that it's on and on this network, then try again."
        else -> "Reconnecting to $name…"
    }
}

/** §6.3: a hub that couldn't prove the pinned key (after the re-find gave up). */
internal fun hubUnverified(hub: String): String =
    "Couldn't verify $hub. If Crema on $hub was reset or reinstalled, pair again."

/** §6.1, §6.3: a peer on the old protocol. */
internal fun olderCrema(name: String): String = "$name runs an older Crema — update it to connect."

/** §6.3: the keys couldn't be read this start. */
internal const val KEYS_UNAVAILABLE_COPY = "Pairing keys couldn't be read. Restart Crema to try again."

/** §6.3: the keys file doesn't parse, which no restart fixes (#578 follow-up). */
internal const val KEYS_DAMAGED_COPY =
    "This device's pairing keys are damaged. Reset pairing key in Paired devices; every paired device then has to pair again."

/** The keys couldn't be read: [damaged], the file doesn't parse; else it may pass with a restart. */
internal fun keysUnavailableCopy(damaged: Boolean): String = if (damaged) KEYS_DAMAGED_COPY else KEYS_UNAVAILABLE_COPY

/** §6.3: the key was lost for good and replaced (shown once). */
internal const val KEY_RESET_COPY = "This device's pairing key was reset (for example after a restore). Pair it with your devices again."

/** §6.3: the hub's key changed since the last pairing, and this device paired again. */
internal fun hubKeyChanged(hub: String): String = "$hub's pairing key changed since you last paired. It's paired again now."

/** §6.4: the upgrade, on a remote (no dial until it pairs again). */
internal fun upgradeRemote(saved: String): String = "Crema updated how devices connect. Pair again with $saved."

/** §6.4: the upgrade, on a hub (a one-time banner in Paired devices). */
internal const val UPGRADE_HUB_COPY = "Crema updated how devices connect. Pair your phones again: Pair a device."

// §6.1, the remote's sheet.

internal fun pairingWaitingTitle(hub: String): String = "Pairing with $hub…"
internal fun pairingCodeTitle(hub: String): String = "Enter this code on $hub"
internal fun pairingRetryLine(hub: String): String = "That code didn't work. Here's a new one: enter it on $hub."
internal fun pairingFailedLine(hub: String): String =
    "Pairing with $hub didn't work. Make sure you're entering the code on $hub itself, then try again."
internal fun pairingAttemptLine(attempt: Int): String = "Attempt $attempt of $PAIR_ATTEMPTS"
internal fun pairedWith(hub: String): String = "Paired with $hub"

/** "Expires in 1:52". */
internal fun expiresIn(seconds: Long): String = "Expires in ${seconds / 60}:${(seconds % 60).toString().padStart(2, '0')}"

/** The code as the sheet shows it: `482 913`. */
internal fun groupedCode(code: String): String = code.take(3) + " " + code.drop(3)

/** What TalkBack reads for the code: digit by digit, in its two groups ("4 8 2, 9 1 3"). */
internal fun spokenCode(code: String): String =
    code.take(3).toList().joinToString(" ") + ", " + code.drop(3).toList().joinToString(" ")

// §6.2, the hub's window and dialog.

internal fun pairRemoteTitle(remote: String): String = "Pair $remote?"
internal fun enterCodeLine(remote: String): String = "Enter the 6-digit code shown on $remote."
internal fun wrongCodeLine(remote: String, nextAttempt: Int): String =
    "That code didn't match. $remote is showing a new code — enter that one. ($nextAttempt of $PAIR_ATTEMPTS)"
internal const val LOCKED_OUT_COPY = "Too many wrong codes. Pairing is paused for a minute."
internal const val NOT_SAVED_COPY = "Pairing couldn't be saved on this device. Try again."
internal fun pairedRemote(remote: String, canControl: Boolean): String = "Paired $remote (${scopeLabel(canControl)})"
internal fun scopeLabel(canControl: Boolean): String = if (canControl) "View and control" else "View only"

/** "1:58". */
internal fun clock(seconds: Int): String = "${seconds / 60}:${(seconds % 60).toString().padStart(2, '0')}"

/** The Pair a device row's title: closed, open with its countdown, or paused after three wrong codes. */
internal fun pairWindowTitle(openSeconds: Int, lockedSeconds: Int): String = when {
    lockedSeconds > 0 -> "Pairing paused · ${clock(lockedSeconds)}"
    openSeconds > 0 -> "Pairing open · ${clock(openSeconds)}"
    else -> "Pair a device"
}

/** The Pair a device row's line. [thisHub] is this device's name. */
internal fun pairWindowLine(openSeconds: Int, lockedSeconds: Int, thisHub: String): String = when {
    lockedSeconds > 0 -> LOCKED_OUT_COPY
    openSeconds > 0 -> "On your phone, open Other devices and choose $thisHub."
    else -> "Lets a new phone or tablet pair for the next 2 minutes."
}

// §6.5, forgetting and the key.

// The confirms' words are the core's ([confirmText]).
/** The Reset pairing key row's line. */
internal const val RESET_KEY_SUB = "Every paired device has to pair with this one again."

/** A superseded hub pin's line (§2.10): "Last seen 3 days ago · replaced". */
internal fun lastSeenReplaced(lastSeenMs: Long, nowMs: Long): String =
    lastConnected(lastSeenMs, nowMs).replace("Last connected", "Last seen").replace("Never connected", "Never seen") + " · replaced"

/** "Last connected 5 minutes ago"; "Never connected" before the first session. */
internal fun lastConnected(lastSeenMs: Long, nowMs: Long): String {
    if (lastSeenMs <= 0L) return "Never connected"
    val minutes = ((nowMs - lastSeenMs).coerceAtLeast(0L) / 60_000L)
    val ago = when {
        minutes < 1 -> "just now"
        minutes < 60 -> if (minutes == 1L) "1 minute ago" else "$minutes minutes ago"
        minutes < 60 * 24 -> (minutes / 60).let { if (it == 1L) "1 hour ago" else "$it hours ago" }
        else -> (minutes / (60 * 24)).let { if (it == 1L) "yesterday" else "$it days ago" }
    }
    return "Last connected $ago"
}

/*
 * A remote's own library (REVIEW-FINAL-2 N4): libraries aren't synced, so on
 * a remote Brew reads the hub's grinder, scale and bag grinds and the hub's
 * auto-save setting decides. The controls that edit this device's own copy
 * say so; null when this device isn't a remote.
 */

/** Devices → Grinder on a remote: its grinders and their scales are this device's own. */
internal fun MainUiState.remoteGrindersNote(): String? =
    mirror?.let { "Brew uses ${remoteHubLabel()}’s grinder and grind scale. These grinders are this device’s own." }

/** "Save each shot's grind to its bag" on a remote: off here, the hub's setting decides. */
internal fun MainUiState.remoteAutoSaveNote(): String? =
    mirror?.let { "Brew uses ${remoteHubLabel()}’s setting: ${remoteHubLabel()} saves its shots’ grinds, this device never does." }

/** A bag's saved grinds on a remote (Devices' "Saved on bags", the bag editor): this device's own copy. */
internal fun MainUiState.remoteBagGrindsNote(): String? =
    mirror?.let { "Brew uses ${remoteHubLabel()}’s saved grinds. These are this device’s own." }

/**
 * What a remote's Undo of its relayed bag pick can't send back to [hub]
 * (#50, REVIEW-521 follow-up 2): "no profile" and "no grind" have no relay
 * command, so where the Undo would clear them they stay as the hub has
 * them, and the message says so. Null when every part went back.
 */
internal fun relayedUndoLeftover(change: coffee.crema.core.SelectionChange, hub: String): String? {
    val profile = change.profileId != null && change.profileId.value == null
    val grind = change.grind != null && change.grind.value == null
    return when {
        profile && grind -> "$hub keeps its profile and grind: a remote’s Undo can’t clear them."
        profile -> "$hub keeps its profile: a remote’s Undo can’t clear it."
        grind -> "$hub keeps its grind: a remote’s Undo can’t clear it."
        else -> null
    }
}
