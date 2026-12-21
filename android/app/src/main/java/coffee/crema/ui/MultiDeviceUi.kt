package coffee.crema.ui

import coffee.crema.ble.proxy.Peer
import coffee.crema.ble.proxy.RemoteClient

/**
 * The hub, remote and relay part of [MainUiState] (#880): the proxy role and
 * its target, a remote's link to its hub, pairing and the relay keys, and
 * the devices found on the LAN.
 */
data class MultiDeviceUi(
    // Multi-device LAN proxy (M1/M2). Live mode switches via the device picker.
    val proxyRole: String = "normal",
    val proxyPrimaryHost: String = "",
    val proxyPrimaryPort: Int = 0,
    /** Debug: a primary replays the newest capture as a fake DE1 instead of using
     *  live BT (emulator demos only; default off — see [coffee.crema.settings.AppPrefs.replayPrimary]). */
    val replayPrimary: Boolean = false,
    /** A remote's link is mid-redial (hub dropped) or not yet welcomed —
     *  distinguishes a reconnecting remote from a healthy one so a frozen view
     *  doesn't read as live (issue 03). Only meaningful while [proxyRole] ==
     *  "secondary". */
    val mirrorReconnecting: Boolean = false,
    /** The hub's display name while this device is a remote (issue 10), from
     *  the hub's Welcome and then its config snapshots — names the hub in the
     *  "Connected through <hub>" status. Blank when not a remote. */
    val mirroringPrimaryName: String = "",
    /** A remote's hub lists the DE1 in its roster (it holds the machine).
     *  Only meaningful while [proxyRole] == "secondary". */
    val remoteHubHasMachine: Boolean = false,
    /** A remote's re-find gave up: no hub it found proved this device's
     *  pairing ("Couldn't verify <hub>"). */
    val refindGaveUp: Boolean = false,
    /** NSD lists a remote's hub address as a device that isn't a hub any more. */
    val hubStoppedHosting: Boolean = false,
    /** This secondary was granted **view-only** (mirror, not control) by the host
     *  (issue 02) — its control attempts are refused, so the UI can say "view-only". */
    val mirrorViewOnly: Boolean = false,
    /** On a remote, the hub's clock is known: without it a tap on its run can't say when it was made (#860). */
    val hubClockKnown: Boolean = false,
    /** The hub's code-entry dialog (relay v4): a remote asks to pair. Non-null ⟺
     *  the Activity shows "Pair ‹remote›?" with the 6-digit field and the scope. */
    val pendingPairing: PairingPrompt? = null,
    /** The remotes this hub has paired (relay v4 pins), for Settings ▸ Paired
     *  devices: name, scope, last connected, Forget. */
    val pairedDevices: List<PairedDevice> = emptyList(),
    /** Seconds left in this host's pairing window; 0 = closed. */
    val pairingSecondsLeft: Int = 0,
    /** Seconds left in the pairing lockout after three wrong codes; 0 = not locked. */
    val pairingLockedSecondsLeft: Int = 0,
    /** A remote's first session since the pick hasn't been welcomed yet:
     *  "Connecting through ‹hub›…" (spec §6.1). */
    val remoteConnecting: Boolean = false,
    /** The hubs this remote has pinned (relay v4 Paired hubs). */
    val pairedHubs: List<coffee.crema.ble.proxy.RelayHubPin> = emptyList(),
    /** The remote's pairing with a hub, for the code sheet (relay v4, spec §6.1). */
    val relayPairing: coffee.crema.ble.proxy.PairingState = coffee.crema.ble.proxy.PairingState.Idle,
    /** The relay keys couldn't be read this start: the relay is off until a restart. */
    val relayKeysUnavailable: Boolean = false,
    /** With [relayKeysUnavailable]: the keys file is damaged, and only Reset pairing key gets past it. */
    val relayKeysDamaged: Boolean = false,
    /** The pairing key was reset (a definitive loss): the one-time notice. */
    val relayKeyResetNotice: Boolean = false,
    /** The v3 upgrade: this remote pairs again before it dials. */
    val relayNeedsRepair: Boolean = false,
    /** The v3 upgrade: this hub's one-time "pair your phones again" banner. */
    val relayUpgradeNotice: Boolean = false,
    /** Remotes connected through THIS device while it's the hub: the
     *  read-only "Remotes connected" list. */
    val remotes: List<RemoteClient> = emptyList(),
    /** On a normal device: a discovered hub (not this device) whose NSD
     *  advertisement says it holds the DE1. Unauthenticated, so only advice:
     *  the connect surfaces and the Hub mode switch warn, and name it only
     *  when [MainUiState.isVerifiedHub]. Null in the other roles. */
    val hubHoldingMachine: Peer? = null,
    /** This device holds a pairing secret for its pinned hub (the target at
     *  [proxyPrimaryHost]): what [isVerifiedHub] checks a discovered hub against. */
    val pairedHubPinned: Boolean = false,
    /** A host whose identity changed (it couldn't prove this device's pairing),
     *  as (host id, name): non-null ⟺ the Activity offers to forget it. */
    val changedHost: Pair<String, String>? = null,
    /** Crema instances discovered on the LAN (NSD) — the device picker's list. */
    val peers: List<Peer> = emptyList(),
    /** Local network access (API 37+) for the hub and remotes; the picker
     *  offers Allow while it is missing ([LocalNetworkGate]). */
    val localNetwork: LocalNetworkAccess = LocalNetworkAccess.GRANTED,
)
