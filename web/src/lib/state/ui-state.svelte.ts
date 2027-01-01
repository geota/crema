/**
 * `#lib/state/ui-state` — the `MainUiState`-equivalent Svelte 5 runes store,
 * plus the event-folding logic. The web mirror of the Android shell's
 * `MainUiState` data class and `MainViewModel.applyEvent`.
 *
 * A flat snapshot of everything the screen shows. The Android shell models it
 * as an immutable `data class` inside a `StateFlow`; the web shell models it
 * as a `$state`-backed class — assigning a field re-renders any view that
 * reads it. The original POC fields trace back to the Android `MainUiState`,
 * but the web snapshot has since grown well beyond it — the brew-dashboard
 * telemetry, the active profile, the DE1 diagnostics / firmware / MMR / idle
 * read-paths and the capture-replay status are all web-only — so it is no
 * longer a one-for-one mirror of any Android type.
 *
 * The folding (`applyEvent`) is exported as a **pure function** over a plain
 * snapshot so it can be unit-tested without a rune runtime — `CremaUiState`
 * then just applies the returned snapshot.
 */

import { machineRequestDropText, machineRequestRefusalText, shotStopTimedText } from './machine-requests';
import { calibrationRefusalMessage } from '#lib/calibration/refusal.js';
import type {
	Event,
	MachineState,
	ScaleCapabilities,
	MmrRegister,
	CalTarget
} from '#lib/core/index.js';
import type {
	DescaleBoiler,
	GrindSession,
	GrinderCapabilities,
	GrinderApplyView,
	GrinderInfo,
	GrinderPreset,
	GrinderReading,
	HotWaterTarget,
	MilkProbeView,
	TimeToReadyView
} from '#lib/core/crema-core.js';
import type { BleConnectionState } from '#lib/ble/connection-state.js';
import type { GrinderProblem } from '#lib/ble/grinder.js';
import type { ThermometerProblem } from '#lib/ble/thermometer.js';
import { ButtonAction, StartPolicy, StopReason, SubState } from '#lib/core/crema-core.js';
import { buttonActionLogLine } from '#lib/scale/button-actions.js';
import { MaintenanceFailure, ScaleLinkDeadReason, ScaleTimerStage } from '#lib/core/crema-core.js';
import type { De1State, De1Diagnostics } from '#lib/ble/de1.js';
import type { ShotStep } from '#lib/core/crema-core.js';
import { EMPTY_DE1_DIAGNOSTICS } from '#lib/ble/de1.js';
import type { ScaleState } from '#lib/ble/scale.js';
import {
	water_tank_ml as wasmWaterTankMl,
	water_tank_percent as wasmWaterTankPercent,
	water_tank_depth_mm as wasmWaterTankDepthMm,
	default_refill_point_mm as wasmDefaultRefillPointMm,
	refillSoon as wasmRefillSoon,
	waterConstants as wasmWaterConstants,
	subStateErrorMessage
} from '#lib/wasm/de1_wasm.js';
import type { DoseFollowView, MeasureView, WaterConstants } from '#lib/core/crema-core.js';
import { ScaleRole, VesselSource } from '#lib/core/crema-core.js';

/** Default scale beeper-volume step shown before the first live reading. */
export const DEFAULT_SCALE_VOLUME = 3;

/** Default scale auto-standby timeout (minutes) shown before the first reading. */
export const DEFAULT_SCALE_STANDBY = 15;

/** Cap on the rolling event log — newest-first, oldest dropped past this. */
export const MAX_LOG_LINES = 200;

/**
 * One entry in the rolling event log. The `id` is a process-wide monotonic
 * counter — a *stable* key the UI can `{#each}` on. The log is a newest-first,
 * prepended list, so an index key would re-bind every row on each new entry;
 * the `id` does not, and never repeats.
 */
export interface LogLine {
	/** Process-wide monotonic id — stable across prepends, never reused. */
	readonly id: number;
	/** The `HH:mm:ss` timestamp the line was logged at. */
	readonly time: string;
	/** When it was logged, Unix ms (the log upload's timestamps). */
	readonly at?: number;
	/** The log message. */
	readonly text: string;
}

/** The monotonic source for {@link LogLine.id} — bumped once per logged line. */
let nextLogId = 0;

/**
 * Cap on the buffered shot-telemetry series. At the DE1's ~25 Hz sample rate
 * this holds a little over a minute of samples — longer than any shot — so the
 * cap only ever trims a runaway session, never a real one.
 */
export const MAX_TELEMETRY_SAMPLES = 2000;

/**
 * One decoded telemetry sample, the structured form the dashboard renders.
 * `Event::Telemetry` carries the DE1 channels; the scale weight is folded in
 * from the most recent `ScaleReading` so a sample is a complete 4-channel
 * snapshot at a point in time. Numeric fields keep their flat-number shape —
 * the units (`ms`, `bar`, `ml/s`, `°C`, `g`) live in the doc-comments.
 */
export interface TelemetrySample {
	/** Milliseconds since the shot began; `0` when no shot is in progress. */
	readonly elapsed: number;
	/** Group pressure, bar. */
	readonly pressure: number;
	/** Group flow, ml/s. */
	readonly flow: number;
	/** Group-head temperature, °C. */
	readonly temp: number;
	/** Mix temperature, °C — the DE1's blended "group" water temperature. */
	readonly mixTemp: number;
	/** Steam-heater temperature, °C. */
	readonly steamTemp: number;
	/** Latest scale weight at this instant, grams, or `null` if no scale. */
	readonly weight: number | null;
	/**
	 * Latest scale-reported mass-flow rate at this instant, grams per second,
	 * or `null` if no scale. Mirrors the {@link weight} fold-in pattern: the
	 * scale's reading cadence is independent of the DE1's Telemetry cadence,
	 * so each sample carries the *last known* value. Optional so a recorded
	 * shot pre-dating this field still parses cleanly.
	 */
	readonly weightFlow?: number | null;
	/**
	 * Running shot volume dispensed at this instant, millilitres — the DE1's
	 * `dispensed_volume`, integrated by the core. `0` when no shot is in
	 * progress. Optional so a recorded shot pre-dating this field still
	 * parses cleanly.
	 */
	readonly dispensedVolume?: number;
	/**
	 * Puck resistance — `pressure / flow²`, the de1app/DSx derived "resistance"
	 * metric (R4). `null` when flow is too low to divide by meaningfully, so a
	 * reader can skip the noisy near-zero-flow region. Units are bar / (ml/s)².
	 */
	readonly resistance: number | null;
	/**
	 * Scale-derived puck resistance — `pressure / weight_flow²` where
	 * `weight_flow` is the scale's mass-flow rate (g/s). Optional because
	 * a shot pulled without a scale paired has no value; a shot
	 * pulled with a scale carries one for every sample after the scale
	 * starts streaming. The chart prefers this over {@link resistance}
	 * per-sample (with {@link resistance} as the per-sample fallback)
	 * so shots with and without a scale render coherently. Units are
	 * bar / (g/s)². See `puck_resistance_weight` in the Rust core.
	 */
	readonly resistanceWeight?: number | null;
	/**
	 * The DE1's per-sample setpoints — what the firmware was *aiming* for at
	 * the moment this sample was taken, as opposed to the measured value
	 * above. Used for the live chart's dashed "goal" overlay. Mirrors the
	 * legacy app's `goal_*` mapping in `de1_de1.tcl:539-541`:
	 *   `setHeadTemp` ← `SetHeadTemp` (NOT `SetMixTemp` — legacy explicit)
	 *   `setGroupPressure` ← `SetGroupPressure`
	 *   `setGroupFlow` ← `SetGroupFlow`
	 */
	readonly setHeadTemp: number;
	readonly setGroupPressure: number;
	readonly setGroupFlow: number;
	/**
	 * The profile frame the DE1 was running (zero-based) — the latest
	 * `ShotFrameChanged`, like Android's capture. Persisted as the wire
	 * `frameNumber`, which drives the Visualizer step bars and the quality
	 * phases. Optional: samples recorded before this field have none.
	 */
	readonly frameNumber?: number;
}

/**
 * A summary of the just-finished shot — its duration, yield and peak pressure
 * / temperature. Captured on `Event::ShotCompleted` and held until the next
 * `ShotStarted`, so the Brew dashboard can show a "Last shot" card after the
 * shot ends. The live readouts are *not* frozen — temperature in particular
 * is the machine's warmed-up signal and must stay live.
 */
export interface CompletedShot {
	/** Authoritative shot duration, ms (the `Event::ShotCompleted` duration). */
	readonly duration: number;
	/** Final yield — scale weight at shot end, grams, or `null` if no scale. */
	readonly yieldOut: number | null;
	/** The flow-estimated cup weight at shot end when no scale weighed it,
	 *  grams (`Event::ShotCompleted.estimated_weight`). Never the yield. */
	readonly estimatedYield?: number | null;
	/** Peak group pressure reached during the shot, bar. */
	readonly peakPressure: number;
	/** Peak group-head temperature reached during the shot, °C. */
	readonly peakTemp: number;
	/**
	 * When the shot finished — `performance.now()` value at the
	 * `Event::ShotCompleted` fold. Unread today; kept co-located with
	 * the rest of the shot summary so a future "time since last shot"
	 * surface (if needed) doesn't need a structural change.
	 */
	readonly completedAt: number;
}

/**
 * A plain, immutable snapshot of every UI field — the shape `applyEvent`
 * folds over. `CremaUiState` holds one of these in a `$state` rune.
 */
/**
 * The core's stop-target projection. `armed` distinguishes "a shot is running
 * and these ARE the armed targets" from "this is what would arm if you pulled
 * now"; every field null means nothing whatsoever will stop the next shot.
 */
export interface StopTargetsView {
	readonly weightG: number | null;
	readonly volumeMl: number | null;
	readonly maxTimeS: number | null;
	readonly armed: boolean;
	/** The weight target that WOULD apply, armed or not — so a row the user
	 *  configured stays on screen when a scale drops instead of vanishing. */
	readonly weightConfiguredG: number | null;
	/** Why `weightG` is null despite `weightConfiguredG` being set —
	 *  `'no-scale'`, `'scale-silent'`, `'began-unseen'`, `'untared-cup'`, `'scale-lost'`, `'scale-rezeroed'`, `'scale-disturbed'`, `'scale-not-tared'` or `'scale-too-slow'`; null when armed, unset, or the user
	 *  turned the stop off (a choice, not an impediment). */
	readonly weightBlocked: string | null;
	/** The core's note for `weightBlocked`, the same on both shells. */
	readonly weightBlockedNote: string | null;
	/** The yield dot is off. The core turns it back on for each new desired
	 *  profile (`DESIGN.md` §3.10), so the dot reads it from here. */
	readonly weightTargetDisabled: boolean;
}

export interface UiSnapshot {
	/** Coarse state of the DE1 connection. */
	readonly de1State: De1State;
	/** Coarse state of the scale connection. */
	readonly scaleState: ScaleState;
	/** Most recent status line (connect / error transitions). */
	readonly status: string;
	/**
	 * Display-formatted `"<state> / <substate>"` string for the live status
	 * pills + Machine Section label, or null before the first
	 * `MachineStateChanged` arrives. **For display only** — code that
	 * branches on the state should compare against {@link machineStateName}
	 * (strict equality vs the {@link MachineState} enum), not parse this
	 * string.
	 */
	readonly machineState: string | null;
	/**
	 * The raw machine state, suitable for `===` comparison against the
	 * {@link MachineState} enum — `Espresso`, `Steam`, `HotWater`,
	 * `HotWaterRinse`, `Idle`, `Sleep`, …. `null` before the first
	 * `MachineStateChanged`.
	 */
	readonly machineStateName: MachineState | null;
	/**
	 * The raw substate, suitable for `===` comparison against the
	 * {@link SubState} enum. `null` before the first
	 * `MachineStateChanged`.
	 */
	readonly machineSubstate: SubState | null;
	/** Latest shot phase. */
	readonly shotPhase: string | null;
	/** Latest telemetry sample, pre-formatted. */
	readonly telemetry: string | null;
	/** Latest scale weight in grams, or null before the first reading. */
	readonly scaleWeight: number | null;
	/** That reading's net of the vessel on the scale (#670), or null with none on it. */
	readonly scaleNet: number | null;
	/**
	 * The running shot's cup weight estimated from the DE1's flow, grams
	 * (`Event::Telemetry.estimated_weight`): only while no scale speaks for
	 * the cup. An estimate, never a scale weight — shown marked as one.
	 * Cleared on `ShotStarted`.
	 */
	readonly estimatedWeight: number | null;
	/** Latest scale-reported native mass-flow rate in g/s, or null. */
	readonly scaleFlow: number | null;
	/** Latest scale-reported built-in-timer reading in ms, or null. */
	readonly scaleTimer: number | null;
	/** What the connected scale can do, or null before a scale is connected. */
	readonly scaleCapabilities: ScaleCapabilities | null;
	/** The scale beeper-volume step the UI currently shows (two-way). */
	readonly scaleVolume: number;
	/** The scale auto-standby timeout (minutes) the UI shows (two-way). */
	readonly scaleStandby: number;
	/** The scale's battery charge percentage, or null. Read-only. */
	readonly scaleBattery: number | null;
	/** The connected scale's BLE advertised name, or null. Read-only. */
	readonly scaleName: string | null;
	/**
	 * The connected scale's model, the core's label ("Skale II", "Decent
	 * Scale"), or null. The scale-button map's key.
	 */
	readonly scaleModel: string | null;
	/** The connected scale's firmware version `"M.m.p"`, or null. Read-only. */
	readonly scaleFirmware: string | null;
	/** The connected scale's serial number, or null. Read-only. */
	readonly scaleSerial: string | null;
	/** Whether the scale's flow-smoothing toggle is shown as on (two-way). */
	readonly scaleFlowSmoothing: boolean;
	/** The scale's selected auto-stop mode id (0/1), or null (two-way). */
	readonly scaleAutoStop: number | null;
	/**
	 * The auto-stop mode id last set for each of the scale's
	 * `auto_stop_targets` (target id → mode id). A scale on newer firmware
	 * says what they are; before that, this is what Crema set this connection.
	 */
	readonly scaleAutoStopFor: Readonly<Record<number, number>>;
	/** Whether the scale's anti-mistouch toggle is shown as on (two-way). */
	readonly scaleAntiMistouch: boolean;
	/** The scale's active display mode, an id of its `modes`, or null (two-way). */
	readonly scaleActiveMode: number | null;
	/** How the scale powers on, an id of its `power_on` options, or null until it says. */
	readonly scalePowerOn: number | null;
	/** The ids of its `offered_modes` that are on, or null until the scale says. */
	readonly scaleOfferedModes: readonly number[] | null;
	/** A rolling event log, newest first. See {@link LogLine}. */
	readonly eventLog: readonly LogLine[];

	/**
	 * The DE1 water-tank DEPTH in mm — the raw sensor reading plus the 5 mm
	 * sensor offset, which core applies once at decode (then slosh-smooths),
	 * or `null` before the first `WaterLevel` notification. Convert to a tank
	 * volume for display with {@link waterTankMl}; never add the offset again.
	 */
	readonly waterLevel: number | null;
	/**
	 * The DE1 water-tank refill threshold in RAW sensor mm (as on the wire —
	 * NOT the same scale as {@link waterLevel}; see {@link waterRefillSoon}) —
	 * a refill is wanted at or below it. `null` before the first `WaterLevel` notification. Drives the
	 * "refill soon" cue (E2).
	 */
	readonly waterRefillThreshold: number | null;
	/**
	 * What will actually end the shot, from the core's own projection —
	 * armed targets during a shot, the prospective picture between them.
	 * The ONLY source for stop-condition UI: re-deriving it from the active
	 * profile let the Brew card promise a target the core never armed
	 * (geota/crema#56). `null` until the core has reported once.
	 */
	readonly stopTargets: StopTargetsView | null;

	// ---- Structured telemetry (Task 3 — the brew dashboard) --------------
	//
	// `telemetry` above keeps the Android-parity pre-formatted line for the POC
	// readout. The fields below are the *structured* form the brew dashboard
	// renders — the latest 4-channel values and the buffered shot series.

	/** Latest structured telemetry sample, or `null` before the first one. */
	readonly latestTelemetry: TelemetrySample | null;
	/**
	 * The buffered shot-telemetry series — one sample per `Telemetry` event,
	 * oldest first. Reset on `ShotStarted` and on a machine→idle transition;
	 * the `LiveChart` plots it directly.
	 */
	readonly shotTelemetry: readonly TelemetrySample[];
	/** Whether a shot is currently in progress (between Started and Completed). */
	readonly shotInProgress: boolean;
	/** Elapsed time of the current/last shot, ms — `latestTelemetry.elapsed`. */
	readonly shotElapsed: number;
	/**
	 * Volume dispensed in the current shot, ml — integrated by the core
	 * from each `ShotSample`'s flow against the DE1's `sample_time`
	 * ticks. Resets to 0 on every
	 * `ShotStarted`; updated on every `Telemetry` event.
	 */
	readonly dispensedVolume: number;
	/**
	 * The running or last shot's own volume, ml: {@link dispensedVolume} while
	 * the DE1 is in Espresso, then held. Steam, hot water and a flush count
	 * into that one, so what the shot's volume stop is shown against is this.
	 */
	readonly shotVolume: number;
	/**
	 * Zero-based index of the profile frame the DE1 is currently executing,
	 * from `Event::ShotFrameChanged`. Reset to `0` on `ShotStarted`; drives the
	 * brew dashboard's phase indicator against the active profile's segments.
	 */
	readonly shotFrame: number;
	/**
	 * The running or last shot's steps up to its last step change, in the
	 * core's words (`runningShotSteps`): what ended each finished one. The app
	 * reads them on each `ShotFrameChanged`.
	 */
	readonly shotSteps: readonly ShotStep[];
	/**
	 * A summary of the last finished shot, or `null` when none has finished
	 * since the last start / connect. While set and no new shot is in progress,
	 * the Brew dashboard shows a "Last shot" card; the live readouts stay live
	 * throughout. Cleared on `ShotStarted` and on connect / disconnect.
	 */
	readonly completedShot: CompletedShot | null;

	// ---- DE1 connection diagnostics --------------------------------------
	//
	// Proof, after a connect, that the device the chooser selected is genuinely
	// a DE1: the selected device's name + id, whether the `A000` service and
	// the three DE1 characteristics resolved (`gattVerified`), and a live
	// notification tally so the Machine settings panel can show data flowing.

	/** The DE1 connection-diagnostics snapshot, folded in from `De1Manager`. */
	readonly de1Diagnostics: De1Diagnostics;

	// ---- DE1 firmware (doc 10, D4 — the Machine settings card) -----------
	//
	// The DE1's CPU-board firmware label, decoded from the version
	// characteristic and folded in from `Event::Firmware`. Read-only.

	/** The DE1 firmware label, e.g. `"FW 1.4.142 (API 4)"`, or `null`. */
	readonly de1Firmware: string | null;

	// ---- DE1 profile (active + loaded shape) -----------------------------
	//
	// The "active profile" — the name of the profile Crema most recently
	// uploaded successfully. Set on `Event::ProfileUploadCompleted`; stays
	// at the prior value if a new upload fails (the DE1 is still running
	// the old one). Cleared by `reset()` on disconnect.

	/**
	 * Display name of the profile most recently uploaded by Crema; `null`
	 * until the first successful upload completes. Mirrors the core's
	 * `active_profile_title` getter (Rust-side method name still uses
	 * `title` to match the DE1 community-v2 JSON contract's `Profile.title`
	 * field; the snapshot uses `Name` for UI clarity).
	 *
	 * The brew page's header and the profile picker's "active" outline
	 * both read this field. For instant click feedback during an upload,
	 * UI components also fall back to the local `profileStore.active` for
	 * the in-flight window — see `BrewDashboard.svelte`.
	 */
	readonly activeProfileName: string | null;
	/** Which auto-stop condition ended the last shot (weight / volume /
	 *  max-time), or null when the user stopped it (or no shot yet). Cleared
	 *  on the next ShotStarted — the stop-conditions card highlights the
	 *  fired row instead of toasting. */
	readonly lastStopReason: StopReason | null;
	/**
	 * The DE1's currently-loaded profile shape (from a `HeaderWrite` read at
	 * connect time, populated by `Event::ProfileHeaderRead`). `null` before
	 * the first connect-time read, or if the read failed.
	 */
	readonly loadedProfileShape: LoadedProfileShape | null;
	/**
	 * In-flight profile-upload progress. `null` when no upload is running;
	 * the brew page shows "Uploading … (acks/total)" while this is set.
	 */
	readonly profileUploadProgress: ProfileUploadProgress | null;
	/**
	 * True while a shot start is pending (05 F2): from the Coffee tap
	 * through the sync and the pre-flush until the machine reports
	 * Espresso. The Coffee button offers Stop meanwhile, which cancels it.
	 * Set by `CremaApp.startShot`'s start sequence.
	 */
	readonly shotStarting: boolean;
	/** A tapped Wake is under way (the core's `WakePending`): Wake reads "Waking…". */
	readonly wakePending: boolean;
	/**
	 * Whether this DE1 starts flows only from its group head (#653), as the
	 * core reports it (`StartPolicyChanged`, on each GhcInfo read and on a
	 * reset). Settings shows it; Brew looks the same on every machine and
	 * every tap sends its request (#808, #811).
	 */
	readonly startPolicy: StartPolicy;

	// ---- DE1 diagnostics — READ side of doc 11 (R1, R3, R5) --------------
	//
	// Plumbing only: these fields land the MMR registers, sensor calibration
	// and machine-error text in the snapshot. NO component reads them yet —
	// the "Machine diagnostics screen" and "Error banner" are the deferred UI
	// half of doc 11.

	/**
	 * The DE1's memory-mapped diagnostic registers (R1) — serial number,
	 * model / variant, board revision, fan / tank thresholds, flow rates and
	 * so on. Filled in one register at a time as `MmrValue` events arrive;
	 * empty until the first MMR read. See {@link De1MachineInfo}.
	 */
	readonly de1MachineInfo: De1MachineInfo;
	/**
	 * The DE1's sensor calibration (R3) — current vs. factory pressure, flow
	 * and temperature calibration. Filled in as `Calibration` events arrive.
	 */
	readonly de1Calibration: De1Calibration;
	/**
	 * The DE1's last-read steam / hot-water / group-temp `ShotSettings`
	 * (`cuuid_0B`). Populated at connect time from a one-shot Read and
	 * kept fresh by the notify subscription (any on-machine or host
	 * write fires a notification). `null` until the first read lands.
	 * Drives the Steam / Hot Water settings panels.
	 */
	readonly de1ShotSettings: De1ShotSettingsSnapshot | null;
	/**
	 * The core's resolved hot-water target (`HotWaterTarget` events, or a
	 * re-read after our own input changes). The hot-water chip and mode card
	 * show its amount, never the machine echo (which can carry the 250 ml
	 * scale backstop). `null` until the core has a dose.
	 */
	readonly hotWaterTarget: HotWaterTarget | null;
	/**
	 * The time to ready while the DE1 heats after a wake (#671, the core's
	 * `TimeToReady` events). `null` before the first: the surfaces show plain
	 * "Heating".
	 */
	readonly timeToReady: TimeToReadyView | null;
	/** When {@link timeToReady} came, wall clock: its seconds count from here (#1485). */
	readonly timeToReadyFromWallMs: number | null;
	/**
	 * Readable text for the machine's current error substate (R5), or `null`
	 * when the machine is healthy. Set from `MachineStateChanged` whenever the
	 * substate is one of the DE1's `Error*` fault codes; cleared on any
	 * non-error substate. The deferred UI surfaces it as an error banner.
	 */
	readonly machineError: string | null;
	/**
	 * The maintenance cycle (Descale / Clean / AirPurge) the core is
	 * following, from `Event::MaintenanceProgress` — held for preheat on old
	 * firmware, requested, or running (with the descale countdown). `null`
	 * when none is, including once it finishes, is cancelled or fails. Drives the
	 * progress line + Cancel on Settings → Water.
	 */
	readonly maintenance: MaintenanceView | null;
	/** Whether the steam boiler is cool enough to descale (`DescaleBoilerChanged`), for the descale confirm. */
	readonly descaleBoiler: DescaleBoiler;

	// ---- Idle / session timers — READ side of doc 11 (R6) ----------------
	//
	// Derived in the state layer from event timestamps; no core change. The
	// raw `performance.now()`-style timestamps are stored — a reader computes
	// "time since" against the current clock. NO component reads them yet.
	//
	// The "last shot completed at + duration" data used to live as two
	// top-level fields here; both moved into `completedShot` on 2026-05-22.
	// Duration was a verbatim copy of `completedShot.duration`; the
	// `completedAt` timestamp is now `completedShot.completedAt`. That
	// trades the "survives the next ShotStarted" lifetime for cleaner
	// co-location with the rest of the shot summary — once a new shot is
	// in flight, "time since last shot" is moot anyway.

	/**
	 * Timestamp (ms, the event clock) the machine last entered a resting state
	 * (Idle / Sleep), or `null` before the first such transition. Idle-elapsed
	 * is `now - idleSince`.
	 *
	 * Tracked but currently unread — screensaver / idle-fade is a
	 * conscious skip; the field stays so a future hint can read it
	 * without re-introducing state.
	 */
	readonly idleSince: number | null;

	/**
	 * When the machine last left a run (a shot, steam, hot water or a flush),
	 * on `performance.now()`, or `null` when none has ended this session.
	 * Brew's Steam, Hot water and Flush start nothing for a second after (X60).
	 */
	readonly runEndedAt: number | null;

	// ---- Capture replay (developer tool) ---------------------------------
	//
	// State for the Settings → Advanced "Replay a capture" developer control:
	// playing a recorded BLE capture file back through the core so a shot can
	// be watched with no live machine. Purely UI-level; never persisted.

	/** The current capture-replay status, or `null` when no replay has run. */
	readonly replay: ReplayStatus | null;

	/** The connected grinder (beta, Devices → Grinder). */
	readonly grinder: ConnectedGrinderView;
	/** The milk thermometer's link, or {@link NO_THERMOMETER}. */
	readonly thermometer: ThermometerView;
	/** The milk probe as the core sees it, wired or BLE; null until there was one. */
	readonly milkProbe: MilkProbeView | null;
	/**
	 * The last automatic grinder apply (grind-by-weight GW3): Brew's grind
	 * note with its Undo, the core's words verbatim. Null when there is none
	 * or it was dropped. Kept across a drop, which it may report.
	 */
	readonly grinderApply: GrinderApplyView | null;

	/** The dose scale beside the grinder (#666), or {@link NO_DOSE_SCALE}. */
	readonly doseScale: DoseScaleView;
	/** The vessel on each scale (#670), as the core last reported it. */
	readonly vessels: Readonly<Record<ScaleRole, VesselView>>;
}

/** The vessel on one scale: which container, how it got there, and what its net weight means. */
export interface VesselView {
	/** The active container's id, or null with none (or one that matches nothing). */
	readonly containerId: string | null;
	/** How it came to be there; null before any. */
	readonly source: VesselSource | null;
	/** Other containers the reading also matched: the chip offers them. */
	readonly others: readonly string[];
	/** What the net weight means now, with the ledger; null with no vessel. */
	readonly measure: MeasureView | null;
}

/** No vessel on a scale. */
export const NO_VESSEL: VesselView = { containerId: null, source: null, others: [], measure: null };

/** `view` after the core reports a vessel change. */
function vesselAfter(view: VesselView, e: Extract<Event, { type: 'VesselChanged' }>['content']): VesselView {
	if (e.source === VesselSource.Cleared) return NO_VESSEL;
	const containerId = e.container_id ?? null;
	// Put back: the same vessel, with what was in it.
	if (e.source === VesselSource.Returned && containerId === view.containerId) return { ...view, source: e.source };
	return { containerId, source: e.source, others: e.others, measure: null };
}

/**
 * The dose scale's own settings as it last said them, or as the user just set
 * them. Null: not said yet on this link.
 */
export interface DoseScaleSettings {
	readonly volume: number | null;
	readonly standby: number | null;
	readonly antiMistouch: boolean | null;
	readonly activeMode: number | null;
	readonly powerOn: number | null;
	readonly offeredModes: readonly number[] | null;
	readonly firmware: string | null;
}

/** Nothing said yet. */
export const NO_DOSE_SCALE_SETTINGS: DoseScaleSettings = {
	volume: null,
	standby: null,
	antiMistouch: null,
	activeMode: null,
	powerOn: null,
	offeredModes: null,
	firmware: null
};

/**
 * The dose scale (#664, #666): a second scale whose steady weight fills
 * Brew's dose. It never touches the shot. Its identity is device-local.
 */
export interface DoseScaleView {
	/** The link's coarse state. */
	readonly state: BleConnectionState;
	/** The browser's Bluetooth id of the connected (or connecting) scale, or null. */
	readonly deviceId: string | null;
	/** The advertised name, or null before identify. */
	readonly name: string | null;
	/** The core's model label ("Skale II"), or null. */
	readonly model: string | null;
	/** Whether a dose scale is remembered for launch reconnect. */
	readonly remembered: boolean;
	/** Its battery, percent, or null: not said, or not reported by the model. */
	readonly battery: number | null;
	/** The latest dose-scale weight, grams; null when disconnected or stale. */
	readonly weight: number | null;
	/** The flow onto it, g/s, while a recipe run weighs on it (#877); else null. */
	readonly flow: number | null;
	/** That reading's net of the vessel on it (#670), or null with none on it. */
	readonly net: number | null;
	/** The dose follow as the core last reported it, or null before any. */
	readonly follow: DoseFollowView | null;
	/** What the connected dose scale can do (its settings and buttons), or null. */
	readonly capabilities: ScaleCapabilities | null;
	/** What it said of its own settings. */
	readonly settings: DoseScaleSettings;
	/**
	 * "Fill Brew's dose" (device-local, default on): off, the dose scale only
	 * shows a weight.
	 */
	readonly fillBrew: boolean;
	/** "Tare a dosing cup" (device-local, default off): the core tares one it recognizes. */
	readonly tareCup: boolean;
	/**
	 * "Avoid Auto when dosing" (device-local, default off): the core switches a
	 * scale in its automatic mode to another when it connects.
	 */
	readonly avoidAuto: boolean;
}

/** No dose scale. */
export const NO_DOSE_SCALE: DoseScaleView = {
	state: 'idle',
	deviceId: null,
	name: null,
	model: null,
	remembered: false,
	battery: null,
	weight: null,
	flow: null,
	net: null,
	follow: null,
	capabilities: null,
	settings: NO_DOSE_SCALE_SETTINGS,
	fillBrew: true,
	tareCup: false,
	avoidAuto: false
};

/**
 * The connected grinder as Devices → Grinder shows it. The serial is held in
 * memory only, like a scale's, and never logged.
 */
export interface ConnectedGrinderView {
	/** The link's coarse state. */
	readonly state: BleConnectionState;
	/** The browser's Bluetooth id (the link's key, `#lib/grinder/connected-link`), or null. */
	readonly deviceId: string | null;
	/** The advertised name as shown: its model prefix only ("BOOKOO MT80"),
	 *  since the suffix may derive from the serial. Null before identify. */
	readonly name: string | null;
	/** The model id the core identified (a grinder catalogue id), or null. */
	readonly model: string | null;
	/** What it reports (units, ranges), from the core once identified, or null. */
	readonly capabilities: GrinderCapabilities | null;
	/** What it said about itself (firmware; serial in memory only), or null. */
	readonly info: GrinderInfo | null;
	/** The latest reading, kept while the link recovers; null when disconnected. */
	readonly reading: GrinderReading | null;
	/** The last completed grind or purge on this link, or null. */
	readonly lastRun: GrindSession | null;
	/** Why the link ended without a retry, or null. */
	readonly problem: GrinderProblem | null;
	/** The grinder's presets from its export on this connection, or null. */
	readonly presets: readonly GrinderPreset[] | null;
}

/**
 * The BLE milk thermometer's link (alpha, #854). What it reads is in
 * {@link UiSnapshot.milkProbe}, with the Bengle's wired probe.
 */
export interface ThermometerView {
	/** The link's coarse state. */
	readonly state: BleConnectionState;
	/** The model id the core identified, or null. */
	readonly model: string | null;
	/** Why the link ended without a retry, or null. */
	readonly problem: ThermometerProblem | null;
}

/** No thermometer connected. */
export const NO_THERMOMETER: ThermometerView = { state: 'idle', model: null, problem: null };

/** No grinder connected. */
export const NO_GRINDER: ConnectedGrinderView = {
	state: 'idle',
	deviceId: null,
	name: null,
	model: null,
	capabilities: null,
	info: null,
	reading: null,
	lastRun: null,
	problem: null,
	presets: null
};

/**
 * The DE1's memory-mapped diagnostic registers (R1) — the raw 32-bit value of
 * every {@link MmrRegister} that has been read back since the last connect, or
 * `undefined` for one not yet read.
 *
 * The values are surfaced **raw**: some registers are scaled (e.g.
 * `CalibrationFlowMultiplier` is `int(1000 × multiplier)`, `FlushTimeout` is
 * `int(10 × seconds)`), and a register like `GhcInfo` or `FeatureFlags` is a
 * bitmask — the eventual diagnostics screen (deferred) decodes each field for
 * display. A `Partial` because registers fill in one reply at a time.
 */
/** The payload of a core `MaintenanceProgress` event. */
export type MaintenanceView = Extract<Event, { type: 'MaintenanceProgress' }>['content'];

/**
 * Whether a `MaintenanceProgress` phase ends the cycle: it finished, was
 * cancelled, ended without the core knowing how, or (old firmware) never started because the cold-start profile
 * did not load (`Failed`).
 */
export function isMaintenanceTerminal(phase: string): boolean {
	return phase === 'Finished' || phase === 'Cancelled' || phase === 'Ended' || phase === 'Failed';
}

/**
 * The user-facing name of a maintenance `state` — Settings → Water's progress
 * row and the failure notice share it (C3 #11). Android `maintenanceTitle`.
 */
export function maintenanceTitle(state: string): string {
	return state === 'Clean' ? 'Clean cycle' : state === 'AirPurge' ? 'Air purge' : state;
}

/**
 * The progress row's subtitle for a cycle the core follows, e.g.
 * `42% · Step 4 of 5 · 7 min 0 s left` (Decenza's descale readout from the
 * firmware's fixed 720 s schedule). Android `maintenanceRunText`.
 */
export function maintenanceProgressText(view: MaintenanceView): string {
	// The held request waits for the cold profile's upload AND the end of
	// preheat, whichever is last (C3 #7).
	if (view.phase === 'WaitingForPreheat') {
		return 'Loading the cold-start profile and waiting for heating to stop (older firmware workaround)…';
	}
	if (view.phase === 'Requested') return 'Starting…';
	if (view.step_count > 0 && view.step_index > 0) {
		const pct = Math.floor(view.progress * 100);
		const min = Math.floor(view.seconds_remaining / 60);
		const sec = view.seconds_remaining % 60;
		const cycle = view.cycle > 1 ? ` · pass ${view.cycle}` : '';
		return `${pct}% · Step ${view.step_index} of ${view.step_count} · ${min} min ${sec} s left${cycle}`;
	}
	return 'Running…';
}

/**
 * The notice for a cycle the core never started (core
 * `MaintenancePhase::Failed`, round-2 verification V3 #4), worded by the
 * core's `failure`: another profile loaded while the machine was still
 * heating (the user picked one or started a shot), or the cold-start profile
 * did not load (round-3 clean check C1 P3-1). Android `maintenanceFailedText`
 * uses the same copy.
 */
export function maintenanceFailedMessage(
	state: string,
	failure: MaintenanceFailure | null | undefined
): string {
	const title = maintenanceTitle(state);
	if (failure === MaintenanceFailure.ProfileReplaced) {
		return `${title} didn't start: another profile was loaded before the cycle could start. Start it again when you're ready.`;
	}
	return `${title} didn't start: the cold-start profile older DE1 firmware needs could not be loaded. Try again.`;
}

export type De1MachineInfo = Partial<Record<MmrRegister, number>>;

/**
 * One DE1 sensor's calibration (R3) — the current (in-use) and factory
 * calibration values, each `null` until that calibration has been read back.
 */
export interface SensorCalibration {
	/** The current (in-use) calibration: the value the sensor reported. */
	readonly current: number | null;
	/** The factory calibration the machine shipped with. */
	readonly factory: number | null;
}

/**
 * The DE1's sensor calibration (R3) — one {@link SensorCalibration} per
 * sensor, filled in as `Calibration` events arrive.
 */
export type De1Calibration = Partial<Record<CalTarget, SensorCalibration>>;

/** The empty calibration snapshot — before any calibration has been read. */
export const EMPTY_DE1_CALIBRATION: De1Calibration = {};

/**
 * The DE1's steam / hot-water / group-temp settings, as read back from
 * the firmware (one snapshot of `cuuid_0B`).
 */
export interface De1ShotSettingsSnapshot {
	/** Target steam temperature, °C. */
	readonly steamTemp: number;
	/** Steam timeout, seconds. */
	readonly steamTimeout: number;
	/** Target hot-water temperature, °C. */
	readonly hotWaterTemp: number;
	/** Hot-water target volume, ml. */
	readonly hotWaterVolume: number;
	/** Hot-water timeout, seconds. */
	readonly hotWaterTimeout: number;
	/** Espresso target volume, ml. */
	readonly espressoVolume: number;
	/** Espresso group target temperature, °C. */
	readonly groupTemp: number;
}

/**
 * Shape of the profile the DE1 currently has loaded — read at connect time
 * from `HeaderWrite` (`cuuid_0F`). All four fields come from the 5-byte
 * `ShotHeader`; populated by `Event::ProfileHeaderRead`.
 */
export interface LoadedProfileShape {
	/** Total number of frames in the loaded profile. */
	readonly frameCount: number;
	/** How many leading frames count as preinfusion. */
	readonly preinfuseFrameCount: number;
	/** Minimum pressure allowed in flow-priority frames, bar. */
	readonly minimumPressure: number;
	/** Maximum flow allowed in pressure-priority frames, ml/s. */
	readonly maximumFlow: number;
}

/**
 * In-flight profile-upload progress — drives the brew page's progress UI.
 * `null` when no upload is running.
 */
export interface ProfileUploadProgress {
	/** Title of the profile being uploaded. */
	readonly title: string;
	/** Total number of acks the upload expects (frames + extensions + tail). */
	readonly totalAcks: number;
	/** Number of acks received so far (0 just after Started). */
	readonly acksReceived: number;
}

/** Where a {@link ReplayStatus} is in its lifecycle. */
export type ReplayPhase = 'running' | 'done' | 'cancelled' | 'error';

/** The progress / outcome of a capture replay — drives the Advanced dev control. */
export interface ReplayStatus {
	/** Lifecycle phase. */
	readonly phase: ReplayPhase;
	/** The replayed file's name, for display. */
	readonly fileName: string;
	/** Events delivered so far. */
	readonly done: number;
	/** Total replayable events in the capture. */
	readonly total: number;
	/** A human-readable message — the error text on `phase === 'error'`. */
	readonly message: string;
}

/** The initial snapshot — every default matches the Android `MainUiState`. */
export const INITIAL_SNAPSHOT: UiSnapshot = {
	de1State: 'idle',
	scaleState: 'idle',
	status: 'Idle',
	machineState: null,
	machineStateName: null,
	machineSubstate: null,
	shotPhase: null,
	telemetry: null,
	scaleWeight: null,
	scaleNet: null,
	estimatedWeight: null,
	scaleFlow: null,
	scaleTimer: null,
	scaleCapabilities: null,
	scaleVolume: DEFAULT_SCALE_VOLUME,
	scaleStandby: DEFAULT_SCALE_STANDBY,
	scaleBattery: null,
	scaleName: null,
	scaleModel: null,
	scaleFirmware: null,
	scaleSerial: null,
	scaleFlowSmoothing: false,
	scaleAutoStop: null,
	scaleAutoStopFor: {},
	scaleAntiMistouch: false,
	scaleActiveMode: null,
	scalePowerOn: null,
	scaleOfferedModes: null,
	eventLog: [],
	waterLevel: null,
	waterRefillThreshold: null,
	stopTargets: null,
	latestTelemetry: null,
	shotTelemetry: [],
	shotInProgress: false,
	shotElapsed: 0,
	dispensedVolume: 0,
	shotVolume: 0,
	shotFrame: 0,
	shotSteps: [],
	completedShot: null,
	de1Diagnostics: EMPTY_DE1_DIAGNOSTICS,
	de1Firmware: null,
	activeProfileName: null,
	lastStopReason: null,
	loadedProfileShape: null,
	profileUploadProgress: null,
	shotStarting: false,
	wakePending: false,
	startPolicy: StartPolicy.Unknown,
	de1MachineInfo: {},
	de1Calibration: EMPTY_DE1_CALIBRATION,
	de1ShotSettings: null,
	hotWaterTarget: null,
	timeToReady: null,
	timeToReadyFromWallMs: null,
	machineError: null,
	maintenance: null,
	descaleBoiler: { type: 'unknown' },
	idleSince: null,
	runEndedAt: null,
	replay: null,
	grinder: NO_GRINDER,
	thermometer: NO_THERMOMETER,
	milkProbe: null,
	grinderApply: null,
	doseScale: NO_DOSE_SCALE,
	vessels: { [ScaleRole.Cup]: NO_VESSEL, [ScaleRole.Dose]: NO_VESSEL }
};

// The DE1 tank-level → ml lookup moved to the core 2026-05-22
// (`de1_domain::water_tank_ml` via the wasm bridge — audit #2). The shell
// wrapper below adds the `null` propagation (the wasm fn takes a finite
// f32 only); every shell consumes the same calibration. Old `null` /
// non-finite inputs still return `null` rather than 0 — the bare wasm
// fn returns 0 for both 0 mm and a missing reading, so the shell
// distinguishes them here.

/**
 * Convert a tank DEPTH (mm, see {@link UiSnapshot.waterLevel} — already
 * offset-corrected) to the tank's water volume in ml via the core's
 * `water_tank_ml` helper (`core/de1-domain/src/tank.rs`), which adds no
 * offset of its own. Returns `null` for a missing reading;
 * the depth is clamped to the lookup table's range — a depth past the top
 * reads as the 2058 ml full ceiling, a negative depth (a sensor glitch) as
 * the 0 ml empty floor — matching the de1app / DSx behaviour.
 */
export function waterTankMl(mm: number | null | undefined): number | null {
	if (mm == null || !Number.isFinite(mm)) return null;
	return wasmWaterTankMl(mm);
}

/**
 * Convert a tank DEPTH (mm, {@link UiSnapshot.waterLevel}) to a whole
 * percentage of a typical full fill (the core's `water_tank_percent`,
 * clamped 0..=100). Returns `null` for a missing reading.
 */
export function waterTankPercent(mm: number | null | undefined): number | null {
	if (mm == null || !Number.isFinite(mm)) return null;
	return wasmWaterTankPercent(mm);
}

/**
 * The tank's true water DEPTH (mm) for a RAW sensor value — the value plus
 * the core's 5 mm sensor offset. The DE1's level sensor sits above the water
 * uptake point, so a raw value understates the depth; de1app
 * (`water_level_mm_correction`) and Decenza (`SENSOR_OFFSET`) both correct
 * for it. For raw values only — the refill threshold / refill point:
 * {@link UiSnapshot.waterLevel} is already a depth. Returns `null` for a
 * missing value.
 */
export function waterTankDepthMm(mm: number | null | undefined): number | null {
	if (mm == null || !Number.isFinite(mm)) return null;
	return wasmWaterTankDepthMm(mm);
}

/**
 * The refill threshold (raw sensor mm) to write to the machine when the user
 * hasn't dialled one — core's `DEFAULT_REFILL_POINT_MM`, which is de1app's
 * and Decenza's 5 mm default too.
 */
export function defaultRefillPointMm(): number {
	return wasmDefaultRefillPointMm();
}

/**
 * Whether the tank is low enough to warrant a "refill soon" cue — the core's
 * rule (`refill_soon`, shared with Android): the level is within 5 mm of, or
 * already below, the DE1's refill threshold. `false` when either reading is
 * missing.
 *
 * `levelMm` is the event's depth (offset-corrected); `rawThresholdMm` is the
 * machine's raw threshold — the core converts it to depth first.
 */
export function waterRefillSoon(
	levelMm: number | null | undefined,
	rawThresholdMm: number | null | undefined
): boolean {
	return wasmRefillSoon(levelMm ?? undefined, rawThresholdMm ?? undefined);
}

let waterConstantsCache: WaterConstants | null = null;

/**
 * The core's water constants — the tank-full ml, the low-water default and
 * the refill-point default and range (de1app's 3–70 mm), the same numbers
 * Android's settings show. Read lazily (the wasm bundle loads first).
 */
export function waterConstants(): WaterConstants {
	return (waterConstantsCache ??= JSON.parse(wasmWaterConstants()) as WaterConstants);
}

/**
 * Readable text for an error substate (R5), or `null` for a healthy
 * (non-error) substate. `substate` is the bare `SubState` variant name
 * the core emits — an unknown name (a substate added to the firmware
 * but not yet to the lookup) also yields `null`.
 *
 * Sourced from `de1_protocol::SubState::error_message_for_name` via the
 * wasm bridge, so both shells render the identical English copy.
 */
export function machineErrorText(substate: string | null | undefined): string | null {
	if (substate == null) return null;
	return subStateErrorMessage(substate) ?? null;
}

// The puck-resistance derivation moved to the core 2026-05-22 (audit #3 —
// `Event::Telemetry.resistance: Option<f32>`); each shell now consumes the
// same computation instead of duplicating the formula + flow threshold.
// See `core/de1-app/src/lib.rs::puck_resistance`.

/**
 * Prepend a timestamped {@link LogLine} to the log, capping it at
 * {@link MAX_LOG_LINES}. Newest-first, like the Android shell's `appendLog`;
 * each line carries a monotonic {@link LogLine.id} so a prepended-list UI can
 * key on a stable id rather than the shifting array index.
 */
/** What the dose scale said of its own settings, folded in as the cup scale's
 *  are, into its own state. */
function doseScaleConfig(snapshot: UiSnapshot, c: Extract<Event, { type: 'ScaleConfig' }>['content']): UiSnapshot {
	const was = snapshot.doseScale.settings;
	const settings: DoseScaleSettings = {
		...was,
		antiMistouch: c.anti_mistouch ?? was.antiMistouch,
		activeMode: c.active_mode ?? was.activeMode,
		powerOn: c.power_on ?? was.powerOn,
		offeredModes: c.offered_modes ?? was.offeredModes,
		firmware: c.firmware ?? was.firmware
	};
	const said =
		c.anti_mistouch != null
			? `anti-mistouch=${c.anti_mistouch}${c.firmware != null ? `, fw=${c.firmware}` : ''}`
			: c.active_mode != null
				? `active mode=${c.active_mode}, enabled modes=${c.enabled_modes}`
				: c.power_on != null
					? `power on=${c.power_on}`
					: null;
	return {
		...snapshot,
		doseScale: { ...snapshot.doseScale, settings },
		eventLog: said === null ? snapshot.eventLog : appendLog(snapshot.eventLog, `Dose scale config: ${said}`)
	};
}

function appendLog(log: readonly LogLine[], text: string): readonly LogLine[] {
	const now = new Date();
	const time = now.toLocaleTimeString('en-GB', { hour12: false });
	return [{ id: nextLogId++, time, at: now.getTime(), text }, ...log].slice(0, MAX_LOG_LINES);
}

/**
 * Display text for a substate: its variant name, except substate `0x11`,
 * which is the refill kit giving up on a refill (decaid `ac3e433d`).
 */
export function substateLabel(substate: SubState): string {
	return substate === SubState.RefillStopped ? 'Refill stopped' : substate;
}

/** A run: a shot, steam, hot water or a flush (the core's `is_flow_state`). */
function isRun(state: MachineState | null): boolean {
	return state === 'Espresso' || state === 'Steam' || state === 'HotWater' || state === 'HotWaterRinse';
}

/**
 * Fold one core `Event` into a snapshot, returning the next snapshot.
 *
 * A faithful, pure port of the Android shell's `MainViewModel.applyEvent`:
 * the same events update the same fields, the same events append a log line,
 * and — like Android — `Telemetry` and `ScaleReading` are **not** logged
 * (they are high-rate). The result is a fresh object; the input is untouched.
 */
export function applyEvent(snapshot: UiSnapshot, event: Event): UiSnapshot {
	switch (event.type) {
		case 'MachineStateChanged': {
			const stateName = event.content.state;
			const substate = event.content.substate;
			const machineState = `${stateName} / ${substateLabel(substate)}`;
			// A drop to a resting state (Idle / Sleep) ends any shot in progress,
			// but the finished curve STAYS on screen — it is reset only when the
			// next shot starts (`ShotStarted`) or on connect/disconnect. Clearing
			// `shotTelemetry` here wiped the just-finished shot the instant the
			// machine idled — and wiped a whole replayed capture, which always
			// ends with a return to Idle.
			const resting =
				stateName === 'Idle' ||
				stateName === 'Sleep' ||
				stateName === 'SchedIdle' ||
				stateName === 'GoingToSleep';
			// **Reload-recovery**: if a page reload (or HMR) caught us mid-shot,
			// `ShotStarted` was emitted before we attached, so `shotInProgress`
			// is false and the Telemetry buffer below skips every sample —
			// hence the brew dashboard's "cards update but chart stays blank"
			// bug after a mid-shot reload. Treat entering `Espresso` as an
			// implicit ShotStarted: flip `shotInProgress` on so the next
			// Telemetry sample lands on the chart.
			//
			// Gate on `completedShot === null` so this only fires on the
			// *first* Espresso entry of a fresh session — `ShotStarted`
			// always clears `completedShot`, `ShotCompleted` sets it.
			// Without this gate, the DE1's tail Espresso substates
			// (`Espresso / Ending`) re-fired the recovery branch right
			// after a normal `ShotCompleted` and let the now-finished
			// chart keep absorbing live scale weights (lifting the cup
			// pushed the line up).
			const espressoEntering =
				stateName === 'Espresso' &&
				!snapshot.shotInProgress &&
				snapshot.completedShot === null;
			// R6 — stamp when the machine first entered a resting state, so an
			// idle-elapsed readout can count up from it. Only re-stamp on the
			// transition *into* rest, not on every notification while resting.
			const enteringRest = resting && snapshot.idleSince === null;
			// X60: a run ended (into Idle, Sleep or anything not a run).
			const runEnded = isRun(snapshot.machineStateName) && !isRun(stateName);
			return {
				...snapshot,
				machineState,
				machineStateName: stateName,
				machineSubstate: substate,
				...(resting ? { shotInProgress: false } : null),
				...(espressoEntering ? { shotInProgress: true } : null),
				...(enteringRest ? { idleSince: performance.now() } : null),
				...(resting ? null : { idleSince: null }),
				...(runEnded ? { runEndedAt: performance.now() } : null),
				eventLog: appendLog(snapshot.eventLog, `MachineState -> ${machineState}`)
			};
		}
		case 'MaintenanceProgress': {
			const m = event.content;
			const terminal = isMaintenanceTerminal(m.phase);
			// Log the phase changes, not every countdown second.
			const phaseChanged = snapshot.maintenance?.phase !== m.phase;
			return {
				...snapshot,
				maintenance: terminal ? null : m,
				eventLog: phaseChanged
					? appendLog(
							snapshot.eventLog,
							`Maintenance ${m.state}: ${m.phase}${m.cold_workaround ? ' (cold-start workaround)' : ''}`
						)
					: snapshot.eventLog
			};
		}
		case 'MachineErrorChanged': {
			// R5 — the fault to surface, decided in core: every Error* substate
			// immediately, except ErrorNoAc, which the DE1 reports spuriously
			// while waking / heating and is held until it persists (firmware
			// >= 1337, 6 s — Decenza 98215217 / b8d625ba). `null` = cleared.
			const message = event.content.message ?? null;
			return {
				...snapshot,
				machineError: message,
				eventLog: appendLog(
					snapshot.eventLog,
					message === null
						? `Machine fault cleared (${event.content.substate})`
						: `Machine fault: ${event.content.substate} — ${message}`
				)
			};
		}
		case 'ShotStarted':
			// A new shot begins — clear the buffered series, drop the previous
			// shot's summary, and arm the timer.
			return {
				...snapshot,
				shotTelemetry: [],
				shotInProgress: true,
				shotElapsed: 0,
				dispensedVolume: 0,
				shotVolume: 0,
				shotFrame: 0,
				shotSteps: [],
				estimatedWeight: null,
				// Fresh shot — the previous stop attribution no longer applies.
				lastStopReason: null,
				completedShot: null,
				eventLog: appendLog(snapshot.eventLog, 'Shot started')
			};
		case 'ShotPhaseChanged': {
			const phase = event.content.phase;
			return {
				...snapshot,
				shotPhase: phase,
				eventLog: appendLog(snapshot.eventLog, `Shot phase -> ${phase}`)
			};
		}
		case 'ShotFrameChanged':
			return {
				...snapshot,
				shotFrame: event.content.frame,
				eventLog: appendLog(snapshot.eventLog, `Shot frame -> ${event.content.frame}`)
			};
		case 'Telemetry': {
			const t = event.content;
			// Telemetry is high-rate — update the readout, never log it.
			const line =
				`t=${Math.round(t.elapsed)}ms  P=${t.group_pressure.toFixed(1)}bar  ` +
				`flow=${t.group_flow.toFixed(1)}ml/s  head=${t.head_temp.toFixed(1)}°C`;
			// Build the structured sample, folding in the latest scale weight so
			// every sample is a complete 4-channel snapshot.
			const sample: TelemetrySample = {
				elapsed: t.elapsed,
				pressure: t.group_pressure,
				flow: t.group_flow,
				temp: t.head_temp,
				mixTemp: t.mix_temp,
				steamTemp: t.steam_temp,
				weight: snapshot.scaleWeight,
				weightFlow: snapshot.scaleFlow,
				dispensedVolume: t.dispensed_volume,
				resistance: t.resistance ?? null,
				// Scale-derived puck resistance — `null` when the
				// core didn't compute one (no scale paired, sub-floor
				// scale flow). The chart's per-sample fallback uses
				// the DE1-flow `resistance` when this is `null`.
				resistanceWeight: t.resistance_weight ?? null,
				setHeadTemp: t.set_head_temp,
				setGroupPressure: t.set_group_pressure,
				setGroupFlow: t.set_group_flow,
				frameNumber: snapshot.shotFrame
			};
			// Append to the series only during the FLOW window (preinfusion /
			// pouring), like the core's own ShotRecord: idle-state telemetry
			// never grows the chart, the pre-pour heating phase piles
			// zero-elapsed points, and the Espresso/Ending tail (pump
			// wind-down after the stop) used to keep the curve growing past
			// the stop point — issue #44's "truncate at the stop" report.
			const flowing =
				snapshot.shotPhase === 'Preinfusion' || snapshot.shotPhase === 'Pouring';
			const series =
				snapshot.shotInProgress && flowing
					? [...snapshot.shotTelemetry, sample].slice(-MAX_TELEMETRY_SAMPLES)
					: snapshot.shotTelemetry;
			return {
				...snapshot,
				telemetry: line,
				latestTelemetry: sample,
				shotTelemetry: series,
				shotElapsed: t.elapsed,
				dispensedVolume: t.dispensed_volume,
				shotVolume:
					snapshot.machineStateName === 'Espresso' ? t.dispensed_volume : snapshot.shotVolume,
				// Held between samples outside a shot, like the last shot's curve.
				estimatedWeight: snapshot.shotInProgress
					? (t.estimated_weight ?? null)
					: snapshot.estimatedWeight
			};
		}
		case 'ScaleReading': {
			const r = event.content;
			// The Bookoo echoes its live settings in every weight notification.
			// `device_*` is absent for scales that do not report a setting — in
			// which case the field keeps its last value. High-rate: not logged.
			//
			// `scaleFlow` falls back to `r.flow` — the core-side FlowEstimator's
			// host-computed mass-flow rate, which exists for *every* scale
			// (`Event::ScaleReading.flow` per core/de1-app/src/event.rs). A
			// Bookoo's native `device_flow` is preferred when present (matches
			// the scale's internal smoothing); weight-only scales (Acaia, etc.)
			// fall back to the estimator. Pre-fix this field was null on every
			// non-Bookoo scale even though the data existed — audit §5.2 #3.
			return {
				...snapshot,
				scaleWeight: r.weight,
				scaleNet: r.net ?? null,
				scaleFlow: r.device_flow ?? r.flow ?? null,
				scaleTimer: r.device_timer ?? null,
				scaleVolume: r.device_volume ?? snapshot.scaleVolume,
				scaleStandby: r.device_standby ?? snapshot.scaleStandby,
				// The core keeps it between reports; null is a scale on USB power.
				scaleBattery: r.device_battery ?? null,
				scaleFlowSmoothing: r.device_flow_smoothing ?? snapshot.scaleFlowSmoothing,
				scaleAutoStop: r.device_auto_stop ?? snapshot.scaleAutoStop
			};
		}
		case 'WaterLow':
			// The app shows the toast (in the user's tank unit); log it too.
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `Water low: ${Math.round(event.content.ml)} ml`)
			};
		case 'WaterLevel': {
			// Log only when the whole millimetre changes. The DE1 reports the
			// tank level continuously, and logging every report drowned the
			// event log — a real diagnostics dump on geota/crema#56 was 299
			// identical water-level lines out of 300, covering two minutes.
			// Decenza throttles the same channel for the same reason.
			const mm = Math.round(event.content.level);
			const changed = Math.round(snapshot.waterLevel ?? Number.NaN) !== mm;
			return {
				...snapshot,
				waterLevel: event.content.level,
				waterRefillThreshold: event.content.refill_threshold,
				eventLog: changed
					? appendLog(snapshot.eventLog, `Water level: ${mm}mm`)
					: snapshot.eventLog
			};
		}
		case 'StopTargetsArmed': {
			// The SAW-visibility line (issue #15): what will stop this shot,
			// straight from the core's armed targets — a silent arming
			// failure now reads as "weight —" in the log.
			const c = event.content;
			const part = (v: number | null | undefined, unit: string) =>
				v != null ? `${v.toFixed(unit === 'g' ? 1 : 0)} ${unit}` : '—';
			return {
				...snapshot,
				stopTargets: {
					weightG: c.weight ?? null,
					volumeMl: c.volume ?? null,
					maxTimeS: c.max_time ?? null,
					armed: c.armed,
					weightConfiguredG: c.weight_configured ?? null,
					weightBlocked: c.weight_blocked ?? null,
					weightBlockedNote: c.weight_blocked_note ?? null,
					// The event doesn't carry the dot; only a shell action or a
					// new desired profile moves it, and both re-read the projection.
					weightTargetDisabled: snapshot.stopTargets?.weightTargetDisabled ?? false
				},
				eventLog: appendLog(
					snapshot.eventLog,
					`${c.armed ? 'Stop targets armed' : 'Stop targets (next shot)'}: weight ${part(c.weight, 'g')} · volume ${part(c.volume, 'ml')} · max ${part(c.max_time, 's')}`
				)
			};
		}
		case 'StopNotHonoured':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `Stop not honoured: ${event.content.message}`)
			};
		case 'CancelledWaterStopped':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, event.content.message) };
		case 'ShotStopTimed':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, shotStopTimedText(event.content.ahead_ms)) };
		case 'StopRetried':
			// The machine hasn't honoured a commanded stop — the core is
			// re-commanding it (issue #15). Loud on purpose.
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Stop NOT honoured — re-commanding (attempt ${event.content.attempt}, ${event.content.reason ?? 'your Stop'})`
				)
			};
		case 'StopTriggered':
			// Attribution lives on the stop-conditions card (gold ring on the
			// fired row), not a toast. Espresso only: a hot-water weight stop
			// must not ring the espresso stop cards.
			return {
				...snapshot,
				lastStopReason: snapshot.shotInProgress
					? event.content.reason
					: snapshot.lastStopReason,
				eventLog: appendLog(
					snapshot.eventLog,
					event.content.reason === StopReason.EstimatedWeight
						? 'Auto-stop: on estimate, scale lost'
						: event.content.reason === StopReason.FlowEstimate
							? 'Auto-stop: on the flow estimate, no scale'
							: `Auto-stop: ${event.content.reason}`
				)
			};
		case 'ShotCompleted': {
			// The shot ended — stop the timer, but keep the buffered series so
			// the finished curve stays on screen until the next shot or idle.
			// Summarise the shot into `completedShot` (duration, yield, peaks)
			// so the dashboard can show a "Last shot" card until the next pull.
			// R6 — record when it finished and how long it ran so an idle screen
			// can show "time since last shot" and the last-shot duration.
			//
			// Peak pressure / temperature and final yield ride on the event
			// itself now — the core's `ShotMetricsAccumulator` tracks them
			// in real time. `peak_*` are `None` when no telemetry arrived;
			// `final_weight` is `None` when no scale was paired. The card
			// uses `0` / `null` as the displayable fallback (matches what
			// the previous re-derivation produced for an empty series).
			let eventLog = appendLog(
				snapshot.eventLog,
				`Shot completed: ${event.content.duration}ms, ` +
					`${event.content.sample_count} samples`
			);
			// A weight/volume/max-time target was armed, yet the app never
			// triggered its own stop — the DE1's own profile frame timing
			// ended the pour on its own instead (most often a Quick
			// Controls yield bump past what the profile's frames can
			// physically produce in their configured duration). Called out
			// distinctly so "why did my shot end short" doesn't require
			// correlating timestamps by hand.
			if (event.content.ended_without_triggering_stop) {
				const st = snapshot.stopTargets;
				const part = (v: number | null | undefined, unit: string) =>
					v != null ? `${v.toFixed(unit === 'g' ? 1 : 0)} ${unit}` : '—';
				const armed = st
					? `weight ${part(st.weightG, 'g')} · volume ${part(st.volumeMl, 'ml')} · max ${part(st.maxTimeS, 's')}`
					: 'unknown';
				eventLog = appendLog(
					eventLog,
					`Shot ended on the profile's own timing, not the app's stop ` +
						`(armed: ${armed}) — the profile's frames ran out before the target could be reached`
				);
			}
			return {
				...snapshot,
				shotInProgress: false,
				completedShot: {
					duration: event.content.duration,
					yieldOut: event.content.final_weight ?? null,
					estimatedYield: event.content.estimated_weight ?? null,
					peakPressure: event.content.peak_pressure ?? 0,
					peakTemp: event.content.peak_temp ?? 0,
					completedAt: performance.now()
				},
				eventLog
			};
		}
		case 'WaterSessionStarted':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Water session started: ${event.content.kind}`
				)
			};
		case 'WaterSessionCompleted':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Water session completed: ${event.content.kind}`
				)
			};
		case 'SteamSessionStarted':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, 'Steam session started')
			};
		case 'SteamSessionCompleted':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Steam session completed: steamed ${event.content.steaming_duration}ms of ${event.content.duration}ms`
				)
			};
		case 'SteamClogSuspected':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Steam clog suspected: ${event.content.reason}`
				)
			};
		case 'SteamEcoModeChanged':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `Steam eco mode: ${event.content.eco}`)
			};
		case 'ScaleStale':
			return {
				...snapshot,
				scaleWeight: null,
				scaleFlow: null,
				eventLog: appendLog(snapshot.eventLog, 'Scale stale')
			};
		case 'ScaleLinkDead':
			// The app drops the link so the reconnect loop recovers it.
			return {
				...snapshot,
				scaleWeight: null,
				eventLog: appendLog(
					snapshot.eventLog,
					event.content.reason === ScaleLinkDeadReason.Silent
						? 'Scale link dead: no readings for 6 s'
						: 'Scale link dead: three writes failed in a row'
				)
			};
		case 'SawAutoZeroed':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`SAW re-zeroed on the fly (${Math.round(event.content.offset_g)} g cup)`
				)
			};
		case 'SawSuppressedUntaredCup':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`SAW suppressed — untared cup (${Math.round(event.content.weight_g)} g)`
				)
			};
		case 'TareRefusedMidShot':
			// The core dropped a tare that arrived mid-pour (geota/crema#50).
			// The user-facing toast lives in app.svelte.ts; log it here so the
			// event trail shows why the scale never zeroed.
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, 'Tare refused — a shot is pouring')
			};
		case 'TareRefusedHotWater':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, 'Tare refused — hot water is pouring')
			};
		case 'ScaleTimerUnresponsive':
			// Diagnostic (#654): the scale's timer didn't follow the shot.
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					event.content.stage === ScaleTimerStage.AfterReset
						? 'Scale timer did not reset'
						: 'Scale timer did not start: restarted it'
				)
			};
		case 'ScaleTrail':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, event.content.line) };
		case 'ScaleButtonPressed':
			// Logged like de1app (bluetooth.tcl:2825-2828); what the press did
			// follows as `ScaleButtonAction` (`scale-buttons.md`).
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Scale button pressed: ${event.content.button}`
				)
			};
		case 'ScaleButtonAction': {
			// The mapped action and its outcome (#672): the pill and the
			// chart mark are the app's (`#lib/scale/button-feedback`). A press
			// that stopped the shot is its stop reason on the Last shot card,
			// as a leg's `StopTriggered` is.
			const c = event.content;
			const stopped =
				snapshot.shotInProgress &&
				c.outcome.kind === 'Done' &&
				(c.action === ButtonAction.StartStopShot || c.action === ButtonAction.StopRunning);
			return {
				...snapshot,
				lastStopReason: stopped ? StopReason.ScaleButton : snapshot.lastStopReason,
				eventLog: appendLog(snapshot.eventLog, buttonActionLogLine(event.content))
			};
		}
		case 'ScaleConfig': {
			const c = event.content;
			if (c.role === ScaleRole.Dose) return doseScaleConfig(snapshot, c);
			// The Bookoo's `ff12` channel reports its dynamic config: a `03 0c`
			// serial response carries anti_mistouch (plus serial / firmware), a
			// `03 0e` settings response carries active_mode (and an Ultra's
			// offered modes); newer firmware also says how it powers on or its
			// auto-stop per mode. Any one frame fills
			// only one set — fold in whatever is present, keep the last value
			// for the rest, exactly the Android two-way pattern.
			const next: UiSnapshot = {
				...snapshot,
				scaleAntiMistouch: c.anti_mistouch ?? snapshot.scaleAntiMistouch,
				scaleActiveMode: c.active_mode ?? snapshot.scaleActiveMode,
				scalePowerOn: c.power_on ?? snapshot.scalePowerOn,
				scaleOfferedModes: c.offered_modes ?? snapshot.scaleOfferedModes,
				scaleAutoStopFor: c.auto_stop_for
					? { ...snapshot.scaleAutoStopFor, ...Object.fromEntries(c.auto_stop_for.map((a) => [a.target, a.mode])) }
					: snapshot.scaleAutoStopFor,
				scaleFirmware: c.firmware ?? snapshot.scaleFirmware,
				scaleSerial: c.serial ?? snapshot.scaleSerial
			};
			// The core sends an absent field as `null` (its `Option` has no
			// `skip_serializing_if`), though the generated type says `?:`, so
			// test both with `!= null` (round-3 clean check C1 P3-2).
			if (c.anti_mistouch != null) {
				const serial = c.serial != null ? `, serial=${c.serial}` : '';
				const fw = c.firmware != null ? `, fw=${c.firmware}` : '';
				return {
					...next,
					eventLog: appendLog(
						snapshot.eventLog,
						`Scale config: anti-mistouch=${c.anti_mistouch}${serial}${fw}`
					)
				};
			}
			if (c.active_mode != null) {
				return {
					...next,
					eventLog: appendLog(
						snapshot.eventLog,
						`Scale config: active mode=${c.active_mode}, ` +
							`enabled modes=${c.enabled_modes}`
					)
				};
			}
			if (c.power_on != null) {
				return { ...next, eventLog: appendLog(snapshot.eventLog, `Scale config: power on=${c.power_on}`) };
			}
			if (c.auto_stop_for != null) {
				const set = c.auto_stop_for.map((a) => `${a.target}:${a.mode}`).join(', ');
				return { ...next, eventLog: appendLog(snapshot.eventLog, `Scale config: auto-stop=${set}`) };
			}
			return next;
		}
		case 'Firmware':
			// The DE1 reported its firmware versions — surface the label on the
			// Machine settings card. Logged once; it arrives at connect time.
			return {
				...snapshot,
				de1Firmware: event.content.firmware_string,
				eventLog: appendLog(
					snapshot.eventLog,
					`DE1 firmware: ${event.content.firmware_string}`
				)
			};
		case 'MmrValue':
			// R1 — a memory-mapped diagnostic register was read back. Store the
			// raw value under its register; the deferred diagnostics screen
			// decodes scaled / bitmask registers for display.
			return {
				...snapshot,
				de1MachineInfo: {
					...snapshot.de1MachineInfo,
					[event.content.register]: event.content.value
				},
				eventLog: appendLog(
					snapshot.eventLog,
					`MMR ${event.content.register} = ${event.content.value}`
				)
			};
		case 'Calibration': {
			// R3 — a sensor calibration was read back (core only surfaces value
			// replies, WriteKey 0 — never echoes of our own requests). The value
			// is `measured` (MeasuredVal), as de1app / decaid / Decenza read it.
			// A ReadFactory reply fills the `factory` slot, any other the
			// `current` slot; the other slot keeps whatever it already held.
			const c = event.content;
			const prior = snapshot.de1Calibration[c.target] ?? {
				current: null,
				factory: null
			};
			const isFactory = c.command === 'ReadFactory';
			return {
				...snapshot,
				de1Calibration: {
					...snapshot.de1Calibration,
					[c.target]: {
						current: isFactory ? prior.current : c.measured,
						factory: isFactory ? c.measured : prior.factory
					}
				},
				eventLog: appendLog(
					snapshot.eventLog,
					`Calibration ${c.target} (${c.command}): ${c.measured}`
				)
			};
		}
		case 'ProfileSyncHolds':
		case 'ProfileSyncWarning':
			// The app's fold resolves a waiting start / shows the warning.
			return snapshot;
		case 'StoreSelection':
			// A recipe's prepared Shot step: the selection store writes it
			// once the shell arms recipes (recipes-unified §3.6).
			return snapshot;
		case 'FlowCalibrationChanged':
			// Flow calibration (#674): the shell persists the ledger and
			// refreshes its view; nothing in the snapshot.
			return snapshot;
		case 'HotWaterTarget':
			return { ...snapshot, hotWaterTarget: event.content.target };
		case 'TimeToReady':
			return { ...snapshot, timeToReady: event.content.view, timeToReadyFromWallMs: Date.now() };
		case 'WarmupModelChanged':
			// The app's fold saves the learned warm-ups.
			return snapshot;
		case 'CupChanged':
		case 'CupEnded':
			// This cup (#659): the shells read it from the core in #662.
			return snapshot;
		case 'ShotSettingsForeignChange':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					event.content.restored
						? 'Steam / hot-water settings changed outside Crema: restoring them'
						: 'Steam / hot-water settings changed outside Crema again: left as they are'
				)
			};
		case 'CalibrationRefused':
			// The core's calibration guard, or the DE1's error reply. The
			// modal shows the sentence; the log keeps the record.
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Calibration refused${event.content.target ? ` (${event.content.target})` : ''}: ${calibrationRefusalMessage(event.content.reason)}`
				)
			};
		case 'FirmwareLockoutHit':
			// v1 stub never fires this in practice. Logged so the data is
			// visible when v2 lands, without a dedicated UI surface yet.
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Write refused (firmware update in progress): ${event.content.method}`
				)
			};
		case 'ShotSettingsRead': {
			// Steam / hot-water / group-temp settings either at connect
			// (one-shot Read) or after a change (notify). Lands as the
			// `de1ShotSettings` snapshot field; consumers are the Steam /
			// Hot Water settings panels + the brew-page mode
			// chips (target sub-labels can switch from the hardcoded
			// "148 °C · 8 s" to live values once the panels exist).
			const c = event.content;
			return {
				...snapshot,
				de1ShotSettings: {
					steamTemp: c.steam_temp,
					steamTimeout: c.steam_timeout,
					hotWaterTemp: c.hot_water_temp,
					hotWaterVolume: c.hot_water_volume,
					hotWaterTimeout: c.hot_water_timeout,
					espressoVolume: c.espresso_volume,
					groupTemp: c.group_temp
				},
				eventLog: appendLog(
					snapshot.eventLog,
					`ShotSettings read: steam ${c.steam_temp} °C/${c.steam_timeout} s · ` +
						`hot water ${c.hot_water_temp} °C/${c.hot_water_volume} ml/${c.hot_water_timeout} s · ` +
						`group ${c.group_temp} °C`
				)
			};
		}
		case 'ProfileHeaderRead': {
			// The DE1 reported the shape of whatever profile it currently has
			// loaded — read once at connect time.
			//
			// UNVERIFIED — hypothesis recorded 2026-05-21: empirically the
			// DE1 returns an all-zero header (frame_count == 0) on the first
			// connect after a power-cycle, suggesting the firmware does not
			// persist the loaded-profile buffer across reboots (or does not
			// expose it via the Read side of cuuid_0F at all). The legacy
			// app may mask this by re-uploading on every connect via
			// `save_settings_to_de1`. A Bluetooth HCI snoop of a legacy-app
			// connect should confirm whether this Read returns useful bytes
			// at all, and if so under what condition.
			//
			// Until verified: treat zero frames as "unknown / not loaded"
			// rather than storing a misleading 0-frame `loadedProfileShape`.
			const fc = event.content.frame_count;
			const note =
				fc === 0
					? 'DE1 reports no profile loaded (read returned 0 frames — power-cycle since last upload?)'
					: `DE1 loaded profile: ${fc} frame${fc === 1 ? '' : 's'}`;
			return {
				...snapshot,
				loadedProfileShape:
					fc === 0
						? null
						: {
								frameCount: fc,
								preinfuseFrameCount: event.content.preinfuse_frame_count,
								minimumPressure: event.content.minimum_pressure,
								maximumFlow: event.content.maximum_flow
							},
				eventLog: appendLog(snapshot.eventLog, note)
			};
		}
		case 'ProfileUploadStarted':
			return {
				...snapshot,
				profileUploadProgress: {
					title: event.content.title,
					totalAcks:
						event.content.frame_count + event.content.extension_frame_count + 1,
					acksReceived: 0
				},
				eventLog: appendLog(
					snapshot.eventLog,
					`Uploading profile: ${event.content.title}`
				)
			};
		case 'ProfileUploadWaitingForModel':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Waiting for the machine model before uploading ${event.content.title}`
				)
			};
		case 'ProfileUploadProgress':
			return {
				...snapshot,
				profileUploadProgress: snapshot.profileUploadProgress
					? {
							...snapshot.profileUploadProgress,
							acksReceived: event.content.acks_received
						}
					: null
			};
		case 'ProfileUploadCompleted':
			return {
				...snapshot,
				activeProfileName: event.content.title,
				profileUploadProgress: null,
				eventLog: appendLog(
					snapshot.eventLog,
					`Profile uploaded: ${event.content.title}`
				)
			};
		case 'ProfileUploadFailed': {
			// `Internal` is the catch-all the bridge produces for an
			// `AppError` variant it didn't classify; surface its `Display`
			// message so the log line carries the real cause rather than
			// the generic kind tag.
			const reason = event.content.reason;
			const detail =
				reason.kind === 'Internal'
					? `Internal: ${reason.details.message}`
					: reason.kind;
			return {
				...snapshot,
				profileUploadProgress: null,
				eventLog: appendLog(snapshot.eventLog, `Profile upload failed: ${detail}`)
			};
		}
		case 'DecodeError':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `Decode error: ${event.content.message}`)
			};
		// The connected grinder (G2a core only): the web shell has no grinder
		// transport yet, so these don't arrive; G2b gives them a home.
		// The connected grinder (beta). Its events carry the serial
		// (`GrinderInfo.serial`), so none is logged whole: the log names the
		// firmware only, and readings (5 a second) aren't logged at all.
		case 'GrinderReady':
			return {
				...snapshot,
				grinder: { ...snapshot.grinder, info: event.content.info },
				eventLog: appendLog(
					snapshot.eventLog,
					`Grinder ready${event.content.info.firmware ? ` (firmware ${event.content.info.firmware})` : ''}`
				)
			};
		case 'GrinderReading':
			return { ...snapshot, grinder: { ...snapshot.grinder, reading: event.content.reading } };
		case 'GrinderInfoChanged': {
			const prior = snapshot.grinder.info?.firmware;
			const firmware = event.content.info.firmware;
			return {
				...snapshot,
				grinder: { ...snapshot.grinder, info: event.content.info },
				eventLog:
					firmware && firmware !== prior
						? appendLog(snapshot.eventLog, `Grinder firmware ${firmware}`)
						: snapshot.eventLog
			};
		}
		case 'GrinderLinkDead':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `Grinder link dead: ${event.content.reason}`)
			};
		case 'GrinderUnsupported':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Grinder firmware ${event.content.firmware} unsupported (needs ${event.content.minimum})`
				)
			};
		case 'GrindCompleted': {
			const run = event.content.session;
			const what = run.kind === 'Purge' ? 'Purge' : 'Grind';
			const cut = run.ended_by === 'LinkLost' ? ', cut off by a drop' : '';
			return {
				...snapshot,
				grinder: { ...snapshot.grinder, lastRun: run },
				eventLog: appendLog(
					snapshot.eventLog,
					`${what} finished: ${(run.duration_ms / 1000).toFixed(1)} s${cut}`
				)
			};
		}
		// A refused grinder write is logged as the core words it (#687).
		case 'GrinderWriteFailed':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, event.content.message) };
		// The dose scale (#666). High-rate readings are not logged.
		case 'VesselChanged': {
			const scale = event.content.scale;
			return {
				...snapshot,
				vessels: { ...snapshot.vessels, [scale]: vesselAfter(snapshot.vessels[scale], event.content) }
			};
		}
		case 'MeasureChanged': {
			const { measure } = event.content;
			const view = snapshot.vessels[measure.scale];
			return { ...snapshot, vessels: { ...snapshot.vessels, [measure.scale]: { ...view, measure } } };
		}
		case 'DoseScaleReading': {
			const { weight, battery = null, net = null, flow = null, device_volume, device_standby } = event.content;
			const { follow, settings } = snapshot.doseScale;
			return {
				...snapshot,
				doseScale: {
					...snapshot.doseScale,
					battery,
					weight,
					flow,
					net,
					settings: {
						...settings,
						volume: device_volume ?? settings.volume,
						standby: device_standby ?? settings.standby
					},
					// `DoseFollowChanged` comes only when the status moves: the live
					// weight it carries moves here, less the container (as the core reads it).
					follow: follow && { ...follow, liveG: net ?? weight }
				}
			};
		}
		case 'DoseFollowChanged':
			return {
				...snapshot,
				doseScale: { ...snapshot.doseScale, follow: event.content.follow }
			};
		case 'DoseScaleStale':
			return {
				...snapshot,
				doseScale: { ...snapshot.doseScale, weight: null, flow: null },
				eventLog: appendLog(snapshot.eventLog, 'Dose scale stopped reporting')
			};
		case 'DoseScaleLinkDead':
			// The app drops the link so the reconnect loop recovers it.
			return {
				...snapshot,
				doseScale: { ...snapshot.doseScale, weight: null, flow: null },
				eventLog: appendLog(
					snapshot.eventLog,
					event.content.reason === ScaleLinkDeadReason.Silent
						? 'Dose scale link dead: no readings'
						: 'Dose scale link dead: writes keep failing'
				)
			};
		// The capture is already this cup's dose in the core: Brew redraws from
		// `ResolvedCup`. A dose-scale button press lights
		// its settings row in the app.
		case 'FollowDose':
		case 'DoseScaleButtonPressed':
		// Follow mode (grinder-ble G3): the core API lands first; the web
		// shell's Brew follow-mode UI and grind application come with G3 shells.
		case 'GrinderFollowChanged':
		case 'FollowGrind':
		// Write successes: no screen shows them. The capabilities land in the
		// app's grinder view.
		case 'GrinderWriteDone':
		case 'GrinderCapabilitiesChanged':
		// Steam from milk weight (#848) lives in `#lib/steam/store`.
		case 'SteamFromMilk':
		case 'SteamCalibrationChanged':
		case 'SteamStopRecorded':
			return snapshot;
		// The milk probe (#852, #854). Its readings aren't logged: they come
		// up to twice a second.
		case 'MilkProbe':
			return { ...snapshot, milkProbe: event.content.view };
		case 'MilkProbeRecorded': {
			const { stop, reading_at_stop_c: at, peak_after_stop_c: peak } = event.content.record;
			const milk = at == null ? 'no milk reading at the stop' : `milk ${at.toFixed(1)} °C at the stop`;
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Steam ended (${stop}): ${milk}${peak == null ? '' : `, peak ${peak.toFixed(1)} °C`}`
				)
			};
		}
		case 'ThermometerReady':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `Thermometer ready: ${event.content.info.name}`)
			};
		// The app saves the leads; the manager logs a dead link.
		case 'MilkLeadChanged':
		case 'ThermometerLinkDead':
			return snapshot;
		case 'GrinderPresets':
			return { ...snapshot, grinder: { ...snapshot.grinder, presets: event.content.presets } };
		// Brew's grind note: the core's view, cleared when dropped.
		case 'GrinderApply': {
			const apply = event.content.apply;
			return { ...snapshot, grinderApply: apply.status.type === 'Dropped' ? null : apply };
		}
		case 'UnknownMachineByte':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `Unknown machine substate byte: ${event.content.byte}`)
			};
		// F16: the core holds a request through the profile-download guard;
		// the log keeps the record (no toast — it goes out on its own).
		case 'MachineRequestHeld':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`${event.content.state} request held until the profile finishes loading`
				)
			};
		case 'WakeAt':
			// The app arms its wake-up tick.
			return snapshot;
		// F16: the core's shot start — the app patches `shotStarting` and
		// tells the user; the log keeps the notices.
		case 'ShotStartProgress':
		case 'ShotStartEnded':
			return snapshot;
		// #653: whether the DE1 starts flows only from its group head.
		case 'StartPolicyChanged':
			return { ...snapshot, startPolicy: event.content.policy };
		// #653: the app's steam / water / flush never began — the app tells
		// the user (with Try again); the log keeps it.
		// #808, #811: a flow that may be waiting for its group-head press —
		// the app shows the hint; the log keeps it.
		case 'StartHint':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `${event.content.state}: ${event.content.message}`)
			};
		// #808: the wait for a group-head press ended with none; nothing failed.
		case 'GroupHeadNotPressed':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, `${event.content.state}: did not begin within 60 s`)
			};
		case 'FlowNotEntered':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`${event.content.state}: ${event.content.message}`
				)
			};
		case 'StartNotice':
			return {
				...snapshot,
				eventLog: appendLog(snapshot.eventLog, event.content.notice.message)
			};
		case 'GroupHeadStartUnchecked':
			return snapshot;
		// #864: the app reads the run's view and the setting's row again.
		case 'WaterFollowChanged':
			return snapshot;
		case 'DescaleBoilerChanged':
			return { ...snapshot, descaleBoiler: event.content.boiler };
		case 'WakePending':
			return { ...snapshot, wakePending: event.content.pending };
		case 'WakeExpired':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, event.content.message) };
		case 'MachineRequestDropped':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					machineRequestDropText(event.content.state, event.content.reason)
				)
			};
		case 'MachineRequestRefused':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Request refused: ${machineRequestRefusalText(event.content.state, event.content.reason)}`
				)
			};
		// The idle-sleep timer ("Sleep after") — log only; the Sleep state
		// report that follows updates the machine readout as usual.
		case 'ScheduleDue':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					event.content.action === 'Wake' ? 'Schedule — wake time' : 'Schedule — sleep time'
				)
			};
		case 'ScheduleWoke':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, 'Schedule — waking the DE1') };
		case 'ScheduleSlept':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, 'Schedule — putting the DE1 to sleep') };
		// Android's alarm (B1-4): the web keeps the cap in the running core.
		case 'UnattendedWake':
			return snapshot;
		case 'IdleSleepRequested':
			return { ...snapshot, eventLog: appendLog(snapshot.eventLog, 'Idle — putting the DE1 to sleep') };
		case 'IdleSleepBlocked':
			return {
				...snapshot,
				eventLog: appendLog(
					snapshot.eventLog,
					`Idle sleep due but waiting: ${event.content.reason}${
						event.content.state ? ` (${event.content.state})` : ''
					}`
				)
			};
	}
}

/**
 * The reactive UI state — a thin `$state` wrapper over a {@link UiSnapshot}.
 *
 * The orchestrator mutates it via {@link applyEvent} and the connection-state
 * setters; the screen reads `state.current`, which is reactive in any Svelte 5
 * component. The web equivalent of the Android shell's `StateFlow<MainUiState>`.
 */
export class CremaUiState {
	/** The current snapshot — reactive; assigning re-renders readers. */
	current = $state.raw<UiSnapshot>(INITIAL_SNAPSHOT);

	/** Fold one core `Event` into the snapshot. */
	applyEvent(event: Event): void {
		this.current = applyEvent(this.current, event);
	}

	/** Patch arbitrary snapshot fields — used by connection-state plumbing. */
	patch(partial: Partial<UiSnapshot>): void {
		this.current = { ...this.current, ...partial };
	}

	/**
	 * Append a one-off line to the event log for something that is not a core
	 * `Event` — e.g. an outgoing command write. Same newest-first 200-line cap
	 * and `HH:mm:ss` stamp as event-driven log lines.
	 */
	log(line: string): void {
		this.current = { ...this.current, eventLog: appendLog(this.current.eventLog, line) };
	}
}

let cremaUiState: CremaUiState | undefined;
/**
 * Singleton accessor. The orchestrator and the read-side context
 * classes (`BrewContext`, `MachineReadout`) share the same instance —
 * promoted to a singleton so the contexts can construct themselves
 * lazily without a separate bind step, matching the pattern every
 * other store in `#lib` follows.
 */
/**
 * Re-read the core's stop-target projection into the UI snapshot.
 *
 * The core pushes `StopTargetsArmed` on every change, but only from the
 * scale-reading and telemetry paths — with nothing connected there is no beat
 * to ride, so `stopTargets` would stay `null` and every stop-condition surface
 * would render nothing at all. (That is exactly what shipped in 8a71b01d: the
 * Brew card vanished on a freshly loaded page because the only refresh hooks
 * were on `CremaApp`'s setters, and the profile store pushes targets to the
 * core directly, bypassing them.)
 *
 * Lives here, not on `CremaApp`, so BOTH callers share one implementation —
 * the app's setting setters and the profile store's activation path.
 */
export async function refreshStopTargetsProjection(core: {
	stopTargetsProjection(): Promise<{
		armed: boolean;
		weight: number | null;
		volume: number | null;
		maxTime: number | null;
		weightConfigured: number | null;
		weightBlocked: string | null;
		weightBlockedNote: string | null;
		weightTargetDisabled?: boolean;
	}>;
	/** The core's hot-water target, re-read alongside (see below). */
	hotWaterTarget?(): Promise<HotWaterTarget | null>;
}): Promise<void> {
	try {
		const p = await core.stopTargetsProjection();
		getCremaUiState().patch({
			stopTargets: {
				weightG: p.weight ?? null,
				volumeMl: p.volume ?? null,
				maxTimeS: p.maxTime ?? null,
				armed: p.armed,
				weightConfiguredG: p.weightConfigured ?? null,
				weightBlocked: p.weightBlocked ?? null,
				weightBlockedNote: p.weightBlockedNote ?? null,
				weightTargetDisabled: p.weightTargetDisabled ?? false
			}
		});
	} catch {
		// Best-effort: the event path still covers the connected case.
	}
	// The target yield is also the hot-water ratio's basis: re-read the
	// core's hot-water target too, so a profile select or yield edit with
	// nothing connected still moves the readout.
	if (core.hotWaterTarget) {
		try {
			setHotWaterTarget(await core.hotWaterTarget());
		} catch {
			// Best-effort, as above.
		}
	}
}

/** Land a re-read hot-water target (see `CremaApp.refreshHotWaterTarget`). */
export function setHotWaterTarget(target: HotWaterTarget | null): void {
	getCremaUiState().patch({ hotWaterTarget: target });
}

export function getCremaUiState(): CremaUiState {
	if (!cremaUiState) cremaUiState = new CremaUiState();
	return cremaUiState;
}
