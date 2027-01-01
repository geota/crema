/**
 * `#lib/core` — the async facade over the `de1-wasm` `CremaBridge`.
 *
 * The Crema core is a sans-IO event processor: feed it raw BLE bytes and clock
 * ticks, get back a `CoreOutput` of observed `Event`s and `Command`s to
 * perform. `de1-wasm` exposes it as a wasm-bindgen `CremaBridge` whose
 * `CoreOutput`-producing methods return a JSON **string** (the "Option S"
 * encoding — every CoreOutput crosses as one JSON string). This module wraps that bridge so callers never see
 * the wasm or the JSON: every method parses the string into the typed
 * `CoreOutput` / `ScaleCapabilities` / `ScaleUuids` from `crema-core.ts`.
 *
 * ## Why every method is `async`
 *
 * The core runs on the main thread today — it is microsecond-scale work — so
 * each method resolves synchronously. They are nonetheless declared `async`
 * (return a `Promise`) on purpose: keeps the facade
 * swappable to a Web Worker later (a `postMessage` round-trip is inherently
 * async) with **zero caller changes**. `loadCore()` is genuinely async — it
 * dynamic-imports the wasm bundle and `await`s its `init()`.
 *
 * Mirrors the role of the Android shell's `CremaBridge` Kotlin binding.
 */

import type { ChangeSet } from '#lib/history-db/protocol.js';
import type {
	CoreOutput,
	GrinderApplyTarget,
	GrinderCapabilities,
	GrinderSyncSettings,
	GrinderUuids,
	ScaleCapabilities,
	ScaleUuids,
	ThermometerUuids,
	DoseFollowView,
	TimedSample,
	WeightChipView
} from './crema-core';
import type { CalTarget, MmrRegister } from './crema-core';
import type { Container } from './crema-core';
import { ScaleRole } from './crema-core';
import type { CalibrationPoint, SteamCalibration, SteamCalibrationSummary, SteamMilkView, SteamStepTime } from './crema-core';
import type { ShotQualityInput, ShotQualityReport, ShotStep, StepUnits, SawModelLoad, FlowCalView, FlowCalShotLine, RetentionView } from './crema-core';
import type { FlashBlocker, FlashShellConditions, FlashStep } from './crema-core';
import type {
	BrewDefaults,
	CupField,
	ProfileSyncOutput,
	RecipeGrinderPick,
	ProfileSyncStatus,
	ResolvedCup,
	CupUndoRefusal,
	CupView,
	CupViewRequest,
	YieldMode,
	StartShotResult
} from './crema-core';
import type { HotWaterBounds, HotWaterTarget, SteamHotWaterTargets } from './crema-core';
import type { BehindShot, BehindShots, ButtonMapEntry, GraphBehind, ScaleTimerMode, ShotCaptureContext, ShotSelections } from './crema-core';
import { guardStoppedBridge } from './stopped-guard';

/** Parse a bridge `FlashStep` JSON; `status: null` reads as "no flash". */
function parseStep(raw: string): FlashStep {
	return JSON.parse(raw) as FlashStep;
}

/**
 * The web shell stores the user's weight pref as `'g' | 'oz'` (legacy
 * names baked into many components); the core's wire form is `'grams' |
 * 'ounces'` (the {@link import('./crema-core').WeightUnit} typeshare
 * enum). This is the one-line bridge converter — kept here so the rest
 * of the shell never has to think about the discrepancy.
 */
type ShellWeightUnit = 'g' | 'oz';
function weightUnitToWire(unit: ShellWeightUnit): 'grams' | 'ounces' {
	return unit === 'oz' ? 'ounces' : 'grams';
}

/**
 * Which quantity a profile step holds at its target — mirrors the core's
 * `Pump` enum (lowercase wire spelling per the community v2 JSON contract).
 */
export type ProfilePump = 'pressure' | 'flow';

/** How a profile step moves to its target — mirrors the core's `Transition`. */
export type ProfileTransition = 'fast' | 'smooth';

/**
 * Which temperature sensor a step regulates — mirrors `TempSensor`.
 * `'coffee'` = regulate the basket (head_temp); `'water'` = regulate
 * the water exiting the group (mix_temp). Lowercase wire spelling per
 * the community v2 contract.
 */
export type ProfileTempSensor = 'coffee' | 'water';

/** The metric an exit condition watches — mirrors `ExitMetric`. */
export type ProfileExitMetric = 'pressure' | 'flow';

/** The direction of an exit comparison — mirrors `Compare`. */
export type ProfileCompare = 'over' | 'under';

/**
 * What kind of beverage a profile produces — mirrors the core's
 * `BeverageType` enum. Lowercase wire spelling per the v2 contract.
 */
export type ProfileBeverageType =
	| 'espresso'
	| 'calibrate'
	| 'cleaning'
	| 'manual'
	| 'pourover';

/** An early-exit condition on a step — mirrors the core's `ExitCondition`. */
export interface ProfileExit {
	/** Which metric to watch. */
	metric: ProfileExitMetric;
	/** Exit above (`Over`) or below (`Under`) the threshold. */
	compare: ProfileCompare;
	/** The threshold value, bar or ml/s per `metric`. */
	threshold: number;
}

/** An advanced max-flow-or-pressure limiter — mirrors the core's `Limiter`. */
export interface ProfileLimiter {
	/** The limit value. */
	value: number;
	/** Tolerance band around the limit. */
	range: number;
}

/** One step of an espresso {@link Profile} — mirrors the core's `ProfileStep`. */
export interface ProfileStep {
	/** Human-readable step name. */
	name: string;
	/** Whether the step holds pressure or flow. */
	pump: ProfilePump;
	/** Target value — bar (pressure) or ml/s (flow), per `pump`. */
	target: number;
	/** Target temperature, °C. */
	temperature_c: number;
	/** Which temperature sensor the step regulates. */
	temp_sensor: ProfileTempSensor;
	/** How the step transitions to its target. */
	transition: ProfileTransition;
	/** Maximum step duration, seconds. */
	duration_seconds: number;
	/** Optional early-exit condition. */
	exit: ProfileExit | null;
	/** Per-step dispensed-volume limit, ml (0 = no limit). */
	volume_limit_ml: number;
	/** Optional advanced limiter. */
	limiter: ProfileLimiter | null;
	/**
	 * Optional per-step target weight, grams. `null` = no per-step
	 * target. Reaprime emits `null` explicitly for hash-stability;
	 * Crema preserves the Option<f32>.
	 */
	weight: number | null;
}

/**
 * An espresso profile — the JSON shape the wasm bridge's
 * `builtin_profiles_json()` produces (one element of its array). A faithful
 * mirror of the core's `de1_domain::Profile`; defined here rather than in the
 * typeshare-generated `crema-core.ts` because `Profile` is not a `#[typeshare]`
 * type — it only crosses the bridge as a JSON string.
 */
export interface Profile {
	/**
	 * Stable profile ID — a UUID v7 (RFC 9562) string. Built-ins ship
	 * with their ID baked into `core/de1-domain/profiles/builtin.json`;
	 * custom profiles get a fresh ID from {@link newProfileId}. Empty
	 * string ("") for profiles imported from the v2 community JSON
	 * format (which has no `id` field) — the shell mints a fresh ID
	 * for an imported profile before persisting it.
	 */
	id: string;
	/** Profile title. */
	title: string;
	/** Free-text notes. */
	notes: string;
	/** The ordered steps (1–32). */
	steps: ProfileStep[];
	/** How many leading steps count as preinfusion. */
	preinfuse_step_count: number;
	/** Minimum pressure for flow-priority steps, bar. */
	minimum_pressure: number;
	/** Maximum flow for pressure-priority steps, ml/s. */
	maximum_flow: number;
	/** Whole-shot dispensed-volume limit, ml (0 = no limit). */
	max_total_volume_ml: number;
	/**
	 * Desired final shot weight, grams (0 = no target). App-side metadata —
	 * the DE1 protocol has no target-weight field; it only round-trips
	 * through JSON. Mirrors the legacy `final_desired_shot_weight`.
	 */
	target_weight: number;
	/**
	 * Recommended dry coffee dose, grams (0 = unspecified). App-side metadata
	 * like `target_weight` — the DE1 protocol has no dose field; it only
	 * round-trips through JSON. Mirrors the legacy `profile_grinder_dose_weight`.
	 */
	dose: number;
	/** Profile author — free text, may be empty. */
	author: string;
	/** What kind of beverage the profile produces — defaults to `espresso`. */
	beverage_type: ProfileBeverageType;
	/** Target tank temperature, °C — `0` for "no override". */
	tank_temperature: number;
	/** Community v2 schema version — always `"2"` in this generation. */
	version: string;
}

/**
 * A `Duration` as serialized by the Rust core — a `u64` of milliseconds
 * via the `duration_ms` serde adapter. Used on the wire for
 * `StoredShot.record.duration` and every `TimedSample.elapsed`;
 * the shell holds the same shape so no boundary conversion is needed.
 */
export type RustDuration = number;

// `ShotSample` + `TimedSample` are now the typeshare-generated bindings
// (re-exported below from `./crema-core`): the Rust structs carry `#[typeshare]`,
// so the wire shape rides the bindings diff-gate instead of being hand-declared
// here (review #01 F24). `TimedSample`'s overlay fields (`scaleWeight?`, …) are
// `Option<f32>` with `skip_serializing_if`, so they're optional on the wire — a
// shot pulled without a scale carries none; the shell treats `undefined`/`0` as
// "no signal" for the resistance / scale fallback.

/** Barista journal metadata as the Rust core emits it. */
export interface RustShotMetadata {
	dose: number | null;
	yieldOut: number | null;
	beans: string | null;
	grinderSetting: string | null;
	notes: string | null;
	rating: number | null;
	tds: number | null;
	extractionYield: number | null;
	/** Water in, grams — the pour total for filter/immersion brews. */
	waterG?: number | null;
	/** Who made the shot (de1app `my_name`). Absent when unset. */
	barista?: string | null;
	/** Who drank it (de1app `drinker_name`). Absent when unset. */
	drinker?: string | null;
}

/**
 * The Rust-shape `StoredShot` the bridge returns from
 * `importLegacyTclShot` / `importV2JsonShot`. Field names match the
 * Rust struct's serde projection (`#[serde(rename_all = "camelCase")]`),
 * so this is the actual wire shape — not the Rust source-level names.
 * The shell maps this onto its own (`#lib/history` `StoredShot`) shape
 * at the import boundary.
 */
export interface RustStoredShot {
	formatVersion: number;
	completedAt: number;
	profile: Profile | null;
	stopReason: unknown | null;
	metadata: RustShotMetadata;
	record: {
		duration: RustDuration;
		samples: TimedSample[];
	};
	/** Frozen-at-completion bean snapshot (Rust `ShotBean`, camelCase) —
	 *  feeds the exporter's `meta.bean` + `app.data.settings.bean_*`
	 *  journal fields (issue #44). Optional: absent for bean-less shots.
	 *  Structurally typed (not the generated `ShotBean`) so the web
	 *  history model's null-bearing optionals assign directly — serde
	 *  reads JSON `null` as `None` for every `Option` field. */
	bean?: {
		beanId?: string | null;
		name: string;
		roasterName?: string | null;
		roastedOn?: string | null;
		roastLevel?: number | null;
		tags?: readonly string[];
		grinderSetting?: string | null;
		grinder?: string | null;
		notes?: string | null;
	} | null;
	/** Equipment-level grinder model at completion time — feeds the
	 *  exporter's `app.data.settings.grinder_model`. */
	grinderModel?: string | null;
	/** Shot tags, the dialled targets and the stop switches — the exporter
	 *  writes them to the `metadata.crema` block (F10). */
	tags?: readonly string[];
	yieldTarget?: number | null;
	brewTempTarget?: number | null;
	preinfuseTarget?: number | null;
	stopOnWeight?: boolean;
	autoTare?: boolean;
	/** Brew Log method (`"pourover"`, …); absent/`null` = machine espresso. */
	brewMethod?: string | null;
	/** A custom method's label, snapshotted on save (Rust `brew_method_label`). */
	brewMethodLabel?: string | null;
	/** The guided-session recipe name, snapshot at completion. */
	recipeName?: string | null;
	/** The recipe run this row was part of (Rust `run`), stamped by the core and never rewritten. */
	run?: import('./crema-core').RunRef | null;
	/** The one light row of a run with neither a shot nor a hand brew (Rust `run_only`). */
	runOnly?: boolean;
	/** Weight-only guided-session telemetry (Rust `BrewSeries`). */
	brewSeries?: import('./crema-core').BrewSeries | null;
	/** What a connected grinder reported (Rust `grinder_observed`). */
	grinderObserved?: Record<string, unknown> | null;
	/** Grinding speed, rpm (Rust `grind_rpm`): an imported "15 1200rpm" fills it. */
	grindRpm?: number | null;
}

/**
 * Which BLE characteristic an incoming notification came from. A plain string
 * union mirroring the wasm `NotificationSource` enum — the facade maps it to
 * the wasm enum internally so callers never import a wasm type.
 */
export type NotificationSource =
	| 'De1State'
	| 'De1ShotSample'
	| 'ScaleWeight'
	| 'ScaleCommand'
	| 'De1WaterLevels'
	| 'De1Version'
	| 'De1MmrRead'
	| 'De1Calibration'
	| 'De1ShotSettings'
	| 'De1ProfileHeader'
	| 'De1FrameAck'
	| 'De1HeaderAck'
	| 'ScaleButton'
	| 'GrinderNotify'
	| 'DoseScaleWeight'
	| 'DoseScaleCommand'
	| 'DoseScaleButton'
	| 'De1BengleSample'
	| 'ThermometerNotify'
	| 'ThermometerBattery'
	| 'ScaleBattery'
	| 'DoseScaleBattery';

/**
 * The async core facade. One instance owns one `CremaBridge`; obtain it from
 * {@link loadCore}. Methods that take raw bytes / produce a `CoreOutput`
 * mirror the bridge surface; `reset` is passed through.
 */
/** What a headless wake or sleep did (`de1_app::HeadlessOutcome`). */
export type HeadlessOutcome = 'Sent' | 'AlreadyThere' | 'NotReady' | 'FirmwareUpdate' | 'Busy' | 'ReadOnly' | 'Gone';

/** A headless ask's answer: what it did, and the core's output to apply. */
export interface HeadlessAnswer {
	outcome: HeadlessOutcome;
	/** The power intent it became, for `cancelPower`; `null` when none stands. */
	intent: number | null;
	output: CoreOutput;
}

export interface CremaCore {
	/** Exact ordered capture surface on this same guarded bridge. No second core. */
	readonly recipeCore?: import('#lib/history/recipe-capture.js').RecipeCore;
	/**
	 * Feed a raw GATT notification — `source` identifies the characteristic,
	 * `data` is the payload, `nowMs` is a `performance.now()` timestamp.
	 * Resolves to the parsed `CoreOutput`. `handled` runs once the core has
	 * read it, before its output goes anywhere.
	 */
	onNotification(
		source: NotificationSource,
		data: Uint8Array,
		nowMs: number,
		handled?: () => void
	): Promise<CoreOutput>;
	/**
	 * The synthesised ack for a profile write of upload `uploadId` (its
	 * `ProfileUploadStarted` number); the core ignores it unless that upload is
	 * still running. `source` is `De1HeaderAck` or `De1FrameAck`.
	 */
	onProfileWriteAck(
		source: NotificationSource,
		data: Uint8Array,
		nowMs: number,
		uploadId: number
	): Promise<CoreOutput>;
	/**
	 * The `nowMs` of the most recent `onNotification` call, or `null` before
	 * the first call. Lets the shell pin shot-slice bounds to the same
	 * timebase the rolling capture buffer uses — `performance.now()` during
	 * live BLE, the replay file's original timestamps during a replay — so
	 * `captureSliceJsonl` finds the right entries regardless of source.
	 */
	readonly lastNotificationAtMs: number | null;
	/** Feed a periodic clock tick. Resolves to the parsed `CoreOutput`. */
	onTick(nowMs: number): Promise<CoreOutput>;
	/**
	 * Report how one scale write the shell sent went (`ok` = it landed). The
	 * output may carry `ScaleLinkDead` (consecutive failures with no reading
	 * in between) — see `CremaCore::on_scale_write_result`.
	 */
	onScaleWriteResult(ok: boolean): Promise<CoreOutput>;
	/**
	 * The DE1 acknowledged a `Stop` write at `atMs`, on the link it has now and
	 * on the clock of the notifications' stamps. Never for one that was
	 * cancelled, failed or timed out.
	 */
	stopWritten(atMs: number): Promise<CoreOutput>;
	/**
	 * How many times the bridge reset its core after a panicked call
	 * (`CremaBridge::panic_recoveries`). Optional so test doubles need not
	 * implement it; see `#lib/core/recovery-watch.js`.
	 */
	panicRecoveries?(): number;
	/**
	 * The last finished shot as a `StoredShot` JSON object, assembled by the
	 * core from its own record and `ctx` (F10) — or `null` (nothing waiting,
	 * or no telemetry). Call it on `ShotCompleted`, whatever the disposition;
	 * one-shot. Synchronous: the bridge call runs at once, so it reads the core
	 * that emitted the event (the shadow core during a replay).
	 */
	takeStoredShot(ctx: ShotCaptureContext): Record<string, unknown> | null;
	/**
	 * What Brew has selected for the next shot (REVIEW-CORE H3): call it as
	 * a part changes. The core freezes a copy when a shot starts, from the app
	 * or the group head, and the shot records that copy.
	 */
	setShotSelections(selections: ShotSelections): void;
	/**
	 * Replace the scale-button map (`CommonSettings.scaleButtons`,
	 * `scale-buttons.md`): the core dispatches each press through it. Call
	 * at startup, on every edit and after a backup restore; it survives a
	 * core `reset`. Throws when the bridge can't parse the entries (the map
	 * stays as it was).
	 */
	setScaleButtons(entries: readonly ButtonMapEntry[]): void;
	/**
	 * The mode a shot switches each kind of scale to for its timer
	 * (`CommonSettings.scaleTimerModes`, #1513). Call on an edit;
	 * `applyCommonSettings` carries it otherwise. Throws when the bridge can't
	 * parse the entries (they stay as they were).
	 */
	setScaleTimerModes(modes: readonly ScaleTimerMode[]): void;
	/**
	 * Register `listener` to run once when the bridge stops: a call panicked
	 * after the bridge's last allowed reset (`MAX_PANIC_RECOVERIES` in
	 * de1-wasm), so every core call now fails with `CoreStoppedError` until
	 * the page reloads. `reason` is the bridge's stop message (the context
	 * the shell logs once). Optional so test doubles need not implement it;
	 * see `#lib/core/stopped-guard.js`.
	 */
	onCoreStopped?(listener: (reason: string) => void): void;
	/**
	 * The pick gate (recipes-unified §3.4): a `PickRequest` JSON in, a
	 * `PickVerdict` JSON out, from the core's own lock and run. Synchronous:
	 * it reads, never writes. Optional so test fakes needn't carry it.
	 */
	pick?(requestJson: string): string;
	/** What selecting a bag changes, with the core's own run (#1307): a `BagSelectInput` JSON in, a `BagSelection` JSON out. */
	resolveBagSelection?(inputJson: string): string;
	/**
	 * A recipe not armed yet with the dose this cup would give it: `{ doc,
	 * units? }` JSON in, a `RecipeRunView` JSON out. Synchronous: it only reads.
	 */
	recipeReadyView?(requestJson: string): string;
	/**
	 * What the next Shot step of a recipe would start with now, for the ready
	 * card: `{ doc, shotProfiles?, defaults }` JSON in, a `RecipeShotPreview`
	 * JSON or `null` out. Synchronous: it only reads.
	 */
	recipeShotPreview?(requestJson: string): string;
	/** The hot water running now, how much of it is in and of how much: a `WaterPourView` JSON or `null`. Synchronous: it only reads. */
	waterPourView?(): string;
	/**
	 * Discard all session state — e.g. on disconnect. The output carries a
	 * scale-timer stop when the DE1 went away mid-shot (Decenza 29878266);
	 * route it like any other `CoreOutput`.
	 */
	reset(): Promise<CoreOutput>;
	/**
	 * The DE1 link dropped unexpectedly (auto-reconnect starting). The session
	 * is kept; the output stops the scale's timer if a shot had it running.
	 */
	de1LinkLost(): Promise<CoreOutput>;
	/**
	 * The firmware-flash surface (`de1_app::firmware_flash`). Every call
	 * resolves to a `FlashStep`: `actions` to perform one at a time, the
	 * `status` snapshot (or `null` with no flash), an optional start `error`.
	 */
	firmwareFlashBlockers(conditions: FlashShellConditions): Promise<FlashBlocker[]>;
	firmwareFlashStart(
		image: Uint8Array,
		confirmedId: string,
		conditions: FlashShellConditions,
		nowMs: number
	): Promise<FlashStep>;
	firmwareFlashOnWriteAck(nowMs: number): Promise<FlashStep>;
	firmwareFlashOnWriteFailed(message: string, nowMs: number): Promise<FlashStep>;
	firmwareFlashOnFwMap(data: Uint8Array, nowMs: number): Promise<FlashStep>;
	firmwareFlashOnReadFailed(nowMs: number): Promise<FlashStep>;
	firmwareFlashTick(nowMs: number): Promise<FlashStep>;
	/** The link is back, to the DE1 with id `machine` ('' = unknown). */
	firmwareFlashLinkRestored(nowMs: number, machine: string): Promise<FlashStep>;
	/** Tie the current flash to the DE1 it is for: serial (0 = unknown) and Web Bluetooth id ('' = unknown). */
	firmwareFlashBindMachine(serial: number, linkId: string): Promise<void>;
	firmwareFlashCancel(nowMs: number): Promise<FlashStep>;
	firmwareFlashDismiss(): Promise<boolean>;
	firmwareFlashExit(): Promise<boolean>;
	firmwareFlashRestoreAwaiting(
		build: number,
		unconfirmed: boolean,
		nowMs: number
	): Promise<FlashStep>;
	/** Bring back the lock of an erase that may still be running after a reload. */
	firmwareFlashRestoreEraseHold(build: number, holdMsLeft: number, nowMs: number): Promise<FlashStep>;
	/** Bring back a flash whose verify window was still open at the reload. */
	firmwareFlashRestoreVerifying(build: number, holdMsLeft: number, nowMs: number): Promise<FlashStep>;
	/** Whether a flash (or its erase / reboot window) holds the DE1 link. */
	firmwareLocksWrites(): Promise<boolean>;
	firmwareFlashStatus(nowMs: number): Promise<FlashStep>;
	/**
	 * Slice the rolling BLE-capture buffer to JSONL covering `[fromMs, toMs]`,
	 * with connect-phase identity entries + META prelude prepended. The shell
	 * persists the result to IndexedDB on every `ShotCompleted`; the same
	 * JSONL bytes are the format the Android `BleSessionRecorder`, the Rust
	 * `examples/replay.rs` tool, and the web `#lib/replay/capture.js` parser all
	 * consume. Empty when no notifications have been recorded.
	 */
	captureSliceJsonl(fromMs: number, toMs: number): Promise<string>;
	/**
	 * Drop every captured entry — called by the BLE manager on disconnect,
	 * where the live session is gone but the rest of the core (settings,
	 * history, the active profile, …) must stay intact. Distinct from
	 * {@link reset}, which wipes everything.
	 */
	captureClear(): Promise<void>;
	/**
	 * Enter replay mode: stash the live core into a hidden slot on the
	 * bridge and install a fresh {@link CremaCore} for the replay to run
	 * against. All subsequent {@link onNotification}, {@link captureSliceJsonl},
	 * {@link connectScale}, etc. calls target the shadow core.
	 *
	 * Rejects if a replay is already in progress (double-begin would lose
	 * the live core). Pair with {@link endReplay} in a try/finally.
	 *
	 * See `docs/48-replay-architecture-problem-statement.md` §4 for design.
	 */
	beginReplay(): Promise<void>;
	/**
	 * Whether the replayed shot ran behind the first-step guard (the capture's
	 * `firstStepGuard`): its samples' frames are then one above the profile's
	 * steps. After {@link beginReplay}, before the samples.
	 */
	setFirstStepGuard(on: boolean): Promise<void>;
	/**
	 * Leave replay mode: discard the replay-driven shadow core and
	 * restore the previously-stashed live core. Idempotent — safe to
	 * call from a `finally` whether or not {@link beginReplay} ran.
	 */
	endReplay(): Promise<void>;
	/** True while a replay shadow core is installed. */
	inReplay(): Promise<boolean>;
	/**
	 * Identify and connect a scale from its discovered GATT `serviceUuids` and
	 * BLE `advertisedName`. Resolves to the scale's display label, or
	 * `undefined` if nothing matched. A distinctive discovered service wins over
	 * the name (Acaia generation, rebrand, mixed-case); pass `[]` for name-only.
	 */
	connectScale(advertisedName: string, serviceUuids: readonly string[]): Promise<string | undefined>;
	/**
	 * Disconnect the scale: reset the core's scale slice (the identified codec +
	 * every scale-derived reading) without touching user prefs or the shot /
	 * profile config. Called when the scale's BLE link drops, so a vanished
	 * scale leaves no ghost weight and a reconnect starts clean. The scale-only
	 * sibling of {@link reset}.
	 */
	disconnectScale(): Promise<void>;
	/**
	 * The cup scale's link dropped and is being recovered, the scale still
	 * identified: a tare or timer command sent on it gets no second try on the
	 * next link. Call it as the link drops, then {@link scaleLinkReady}.
	 */
	scaleLinkLost(): Promise<void>;
	/** The cup scale can be written to again after {@link scaleLinkLost}; its
	 *  readings can come earlier. */
	scaleLinkReady(): Promise<void>;
	/** {@link scaleLinkLost} for the dose scale. */
	doseScaleLinkLost(): Promise<void>;
	/** {@link scaleLinkReady} for the dose scale: it is asked for its settings again. */
	doseScaleLinkReady(): Promise<void>;
	/**
	 * Whether a user Disconnect of the DE1 should ask first: the machine is
	 * pouring and Crema's stops need the link (#320). The core owns the rule.
	 */
	disconnectNeedsConfirm(): Promise<boolean>;
	/**
	 * What the connected scale can do beyond reporting a bare weight, or
	 * `undefined` when no scale is connected. Drives capability-gated UI.
	 */
	scaleCapabilities(): Promise<ScaleCapabilities | undefined>;
	/**
	 * The connected scale's BLE service / characteristic UUIDs, or `undefined`
	 * when no scale is connected — tells the BLE layer which Web Bluetooth
	 * characteristics to subscribe to.
	 */
	scaleUuids(): Promise<ScaleUuids | undefined>;
	/**
	 * Identify and connect the dose scale (#664): the second scale beside the
	 * grinder, whose steady weight fills Brew's dose. Resolves to its label,
	 * or `undefined` for an unknown scale. It never touches the shot.
	 */
	connectDoseScale(advertisedName: string, serviceUuids: readonly string[]): Promise<string | undefined>;
	/** The dose scale's link dropped: its follow goes Stale, the capture stays. */
	disconnectDoseScale(): Promise<CoreOutput>;
	/** The dose scale's GATT UUIDs, or `undefined` with no dose scale. */
	doseScaleUuids(): Promise<ScaleUuids | undefined>;
	/** What the dose scale can do, or `undefined` with no dose scale. */
	doseScaleCapabilities(): Promise<ScaleCapabilities | undefined>;
	/** Tare the dose scale: a `CoreOutput` whose command writes it. */
	tareDoseScale(): Promise<CoreOutput>;
	/** Beep the dose scale (rejects when it has no beep). */
	doseScaleBeep(): Promise<CoreOutput>;
	/** Power the dose scale off (rejects when it has no power-off). */
	powerOffDoseScale(): Promise<CoreOutput>;
	/** One keep-alive to the dose scale (rejects when it needs none). */
	doseScaleHeartbeat(): Promise<CoreOutput>;
	/** How a dose-scale write went; may carry `DoseScaleLinkDead`. */
	onDoseScaleWriteResult(ok: boolean): Promise<CoreOutput>;
	/** "Fill Brew's dose" on or off (device-local, re-applied at launch). */
	setDoseFillEnabled(enabled: boolean): Promise<CoreOutput>;
	/** "Tare a dosing cup" on or off (device-local, re-applied at launch). */
	setDoseCupTareEnabled(enabled: boolean): Promise<void>;
	/** "Avoid Auto when dosing" on or off (device-local, re-applied at launch). */
	setDoseAvoidAutoEnabled(enabled: boolean): Promise<CoreOutput>;
	/**
	 * The recipe picked on Brew (a `RecipeDoc` JSON), or null for a profile: its hand brew sets how much the dose
	 * scale takes (#1216), and its one shot takes this cup's changes (#1494). `shotProfilesJson` is what an arm
	 * would freeze, `{ stepId: profile }`. Sent again when either changes.
	 */
	setPickedRecipe(docJson: string | null, shotProfilesJson?: string | null): Promise<CoreOutput>;
	/** The container library (#670), tombstones included: recognition matches against it. */
	setContainers(containers: readonly Container[]): Promise<CoreOutput>;
	/** Pick the vessel on `role`'s scale by hand, or none with `null`. */
	pickContainer(role: ScaleRole, containerId: string | null): Promise<CoreOutput>;
	/** The container active on `role`'s scale, or `null`. Synchronous. */
	activeVessel(role: ScaleRole): string | null;
	/** The steady weight on `role`'s scale, raw grams, or `null` while it moves. Synchronous. */
	steadyWeightG(role: ScaleRole): number | null;
	/** The dose follow now. Synchronous. */
	doseFollow(): DoseFollowView;
	/**
	 * Swap the cup and dose roles: `false` while a shot runs; otherwise both
	 * core slots disconnect for the shell to reconnect into their new roles.
	 */
	swapScaleRoles(): boolean;
	/** The shell's wall clock (Unix ms) at core time `nowMs`, for capture times. */
	setWallClock(nowMs: number, wallMs: number): void;
	/** Pause (or resume) the dose follow for this session. */
	setDoseFollowPaused(paused: boolean): Promise<CoreOutput>;
	/**
	 * Take the cup scale's steady weight as this cup's dose (the one-scale
	 * offer, `DoseFollowView.cupOfferG`); a no-op when the offer no longer holds.
	 */
	useCupWeightAsDose(nowMs: number, wallMs: number): Promise<CoreOutput>;
	/**
	 * Brew's one weight tile with two scales at `nowMs` (display only): which
	 * scale it follows. `asksTare`: Brew says "Lift the cup or tare to start
	 * on the pour". Synchronous.
	 */
	weightChip(nowMs: number, recipeRun: boolean, asksTare: boolean): WeightChipView;
	/**
	 * Connect a BLE milk thermometer from its discovered GATT `serviceUuids`
	 * (#854). Resolves to its model id, or `undefined` if Crema knows none.
	 * `deviceId` is the browser's id for it: its learned lead is kept under
	 * it. A fresh driver each call: every connect and reconnect makes one.
	 */
	connectThermometer(deviceId: string, serviceUuids: readonly string[]): Promise<string | undefined>;
	/** Subscribed to its readings at `nowMs`: the first-reading deadline runs from here. */
	thermometerSubscribed(nowMs: number): Promise<void>;
	/** The thermometer link dropped: a running probe stop disarms. */
	disconnectThermometer(): Promise<CoreOutput>;
	/** The connected thermometer's GATT UUIDs, or `undefined` with none. */
	thermometerUuids(): Promise<ThermometerUuids | undefined>;
	/** The Steam card's "Stop at", °C; `null` turns the probe stop off. */
	setMilkStopTarget(targetC: number | null): Promise<CoreOutput>;
	/** Every thermometer's learned lead, one document to save whole. */
	milkLeadJson(): Promise<string>;
	/** Load the saved {@link milkLeadJson} document. */
	loadMilkLeadJson(json: string | null): Promise<void>;
	/**
	 * Identify and connect a grinder from its BLE `advertisedName` and the
	 * discovered GATT `serviceUuids`. Resolves to its model id (the grinder
	 * catalogue's id, e.g. `bookoo-motto-80`), or `undefined` if nothing
	 * matched. A fresh driver each call: every connect and reconnect makes
	 * one, and a second connect replaces the first.
	 */
	connectGrinder(advertisedName: string, serviceUuids: readonly string[]): Promise<string | undefined>;
	/**
	 * The shell subscribed to the grinder's notify characteristic: the
	 * output's `WriteGrinder` commands (the handshake) go out in order, with
	 * response. `maxPacket` is 20 on web (Web Bluetooth can't tell the MTU).
	 * Starts the core's first-reading deadline.
	 */
	grinderSubscribed(maxPacket: number, nowMs: number): Promise<CoreOutput>;
	/**
	 * The grinder link dropped or the user disconnected: drop its driver. The
	 * output may carry a `GrindCompleted` for a grind the drop cut off.
	 */
	disconnectGrinder(): Promise<CoreOutput>;
	/**
	 * One `WriteGrinder` frame went out at `nowMs`: a request's reply
	 * deadline runs from its last frame written (#687).
	 */
	grinderFrameWritten(nowMs: number): Promise<void>;
	/** The connected grinder's GATT UUIDs, or `undefined` with no grinder. */
	grinderUuids(): Promise<GrinderUuids | undefined>;
	/** What the connected grinder reports, or `undefined` with no grinder. */
	grinderCapabilities(): Promise<GrinderCapabilities | undefined>;
	/**
	 * The grinder record the connected grinder is linked to (the shell's
	 * per-device link), or `null` to unlink. Follow mode needs it to match
	 * Brew's active grinder; a shot's observation is stamped only on a shot of
	 * that grinder. The output may carry `GrinderFollowChanged` / `FollowGrind`.
	 */
	setGrinderLink(grinderId: string | null): Promise<CoreOutput>;
	/** "Pause following" for this session, or resume (which takes the grinder's value again). */
	setGrinderFollowPaused(paused: boolean): Promise<CoreOutput>;
	/**
	 * Devices › Grinder's switch for automatic grinder settings (A16). The
	 * core starts off: pass the stored setting (on by default) at start.
	 * Off drops a waiting apply and the Undo.
	 */
	setGrinderApplyEnabled(enabled: boolean): Promise<CoreOutput>;
	/**
	 * A bag pick's grinder settings (`BagSelection.grinderApply`): sent once
	 * every hold has cleared. The output may carry `GrinderApply` and the
	 * grinder writes.
	 */
	grinderApply(target: GrinderApplyTarget): Promise<CoreOutput>;
	/**
	 * Brew's selected recipe (`null` in Espresso) and the active grinder's
	 * catalogue model: a recipe pick's settings go out only while both are
	 * the pick's. Sends nothing.
	 */
	setBrewRecipe(recipeId: string | null, grinderModel: string | null): void;
	/**
	 * A recipe pick's one submission for the grinder (#861), for every recipe
	 * pick: it also cancels what the pick before left waiting.
	 */
	grinderPickRecipe(pick: RecipeGrinderPick): Promise<CoreOutput>;
	/** The grind note's Undo of the last grinder apply. */
	grinderApplyUndo(): Promise<CoreOutput>;
	/**
	 * The shell held back an apply's grinder write whole (its first frame
	 * reached the queue's head after the switch went off or Brew left the
	 * bag): the core frees the request slot and drops the apply.
	 */
	grinderWriteWithheld(): Promise<CoreOutput>;
	/**
	 * What the connected grinder is set to now, for Brew's Save and the bag
	 * editor's "Use the grinder's current settings"; `null` with none.
	 * Synchronous.
	 */
	grinderLiveSettings(): GrinderSyncSettings | null;
	/**
	 * The grinder record whose grind the collar sets now (a bag pick's and a
	 * grinder switch's `followedGrinderId`), or `null`. Synchronous.
	 */
	followedGrinderId(): string | null;
	/**
	 * How long steam has flowed in the open steam session at `nowMs`
	 * (`performance.now()`), ms, or `null` with no session. Only the
	 * `Steaming` and `Pouring` substates count, so warm-up and the puff hold
	 * the clock. Every steam clock reads this. Synchronous.
	 */
	steamSteamingElapsedMs(nowMs: number): number | null;
	/**
	 * The shell discarded shot `shotId` (an aborted pull, a cleaning run): the
	 * grind before it goes back, so the next shot within the window gets it
	 * (review #554 S2). Synchronous; a no-op for any other shot.
	 */
	releaseShotGrind(shotId: string): void;
	/** The discard's Undo kept shot `shotId` after all: it claims its grind again. Synchronous. */
	claimShotGrind(shotId: string): void;
	/**
	 * Tell the core which profile the DE1 should hold: the library
	 * `CremaProfile` (`null` = no active profile), run with this cup's changes
	 * (the core's own cup, #662). Call on every activation, edit and restore.
	 * The core's profile sync uploads it — the only way a profile reaches the
	 * DE1 — after every connect, on a change, coalesced while an upload runs,
	 * retried with backoff, never while the machine is busy and never on a
	 * read-only mirror. Resolves to the output (an upload it started, applied
	 * like any other) and the sync's status after the call.
	 */
	setDesiredProfile(
		profile: unknown,
		nowMs: number
	): Promise<{ output: CoreOutput; status: ProfileSyncStatus }>;
	/**
	 * Start an espresso shot with the library `CremaProfile`, run with this
	 * cup's changes: the core runs the whole start (sync, guard, pre-flush,
	 * Espresso) and reports it as `ShotStartProgress` / `ShotStartEnded`
	 * events. Resolves to whether it was accepted (or why not) and the first
	 * output. `picked`: what an armed recipe that follows Brew takes first
	 * (`{recipeId, shotProfiles}`, #1488).
	 */
	startShot(profile: unknown, nowMs: number, tappedHere: boolean, picked?: unknown): Promise<StartShotResult>;
	/**
	 * Set (`value`) or clear (`null`, ↺) one of this cup's values (#659,
	 * #662): one value at a time, never all of them. `wallMs` is the wall
	 * clock (`Date.now()`), kept with the cup for the "Set yesterday" chip.
	 */
	setCupValue(
		field: CupField,
		value: number | null,
		nowMs: number,
		wallMs: number
	): Promise<CoreOutput>;
	/**
	 * Type this cup's dose for the hand brew of the recipe on Brew (#1215);
	 * `g` null ends it. `keepWater` keeps the recipe's water, or scales it with
	 * the dose; left out, that stays as it is. `refused`: the core's words for
	 * the person, and nothing changed.
	 */
	setBrewDose(
		dose: { recipeId: string; g: number | null; keepWater?: boolean },
		nowMs: number,
		wallMs: number
	): Promise<CoreOutput & { refused?: string }>;
	/**
	 * Change the one shot of the recipe on Brew for this cup (#1494), armed or
	 * not: `field` with its `value` (null: the recipe's own), or `keepYield`
	 * ("Keep 36 g" / "Scale to 40 g"). `refused` as for {@link setBrewDose}.
	 */
	setRecipeShot(
		set: { recipeId: string; stepId: string } & ({ field: CupField; value: number | null } | { keepYield: boolean }),
		nowMs: number,
		wallMs: number
	): Promise<CoreOutput & { refused?: string }>;
	/** Why this cup's dose and yield can't change now, for the person; null when they can. Synchronous. */
	cupChangeRefusal(): string | null;
	/** Why {@link undoCupEnd} would bring nothing back now; null when it would bring back all of it. Synchronous. */
	cupUndoRefusal(nowMs: number): CupUndoRefusal | null;
	/** This cup's values are a recipe's one shot's, not a profile's. Synchronous. */
	cupIsRecipes(): boolean;
	/** An editor of the recipe's values was opened: hot water that would start by itself waits for a Start (#864). */
	recipeEditorOpened(nowMs: number): Promise<CoreOutput>;
	/** Reset all of this cup's changes (`CupEnded`, reason `reset`, with Undo). */
	resetCup(nowMs: number): Promise<CoreOutput>;
	/** Restore the set the last `CupEnded` cleared. */
	undoCupEnd(nowMs: number): Promise<CoreOutput>;
	/**
	 * The `g | 1:x` toggle (#662): this cup's yield in `mode`, keeping the
	 * number (grams → ratio stores yield ÷ dose; ratio → grams the resolved
	 * grams).
	 */
	setCupYieldMode(
		mode: YieldMode,
		defaults: BrewDefaults,
		nowMs: number,
		wallMs: number
	): Promise<CoreOutput>;
	/**
	 * Save wrote this cup's changes: end the cup (`CupEnded`, reason `saved`)
	 * and make `saved` (the profile as written; `null` = the desired one) the
	 * desired profile, in one step. Call after the write.
	 */
	cupSaved(saved: unknown | null, nowMs: number): Promise<CoreOutput>;
	/** This cup as a JSON `CupState`, saved on each `CupChanged`. */
	cupJson(): Promise<string>;
	/** Seed this cup from its saved blob (`null` = none); the desired profile follows. */
	loadCupJson(json: string | null, nowMs: number): Promise<CoreOutput>;
	/**
	 * The next cup's values with their sources, over the desired profile,
	 * this cup and the app `defaults` (Settings › Brew defaults).
	 */
	resolvedCup(defaults: BrewDefaults): Promise<ResolvedCup>;
	/** The "This cup" chip, its list and Brew's ready-card lines (#662). */
	cupView(request: CupViewRequest): Promise<CupView>;
	/** Latch the start settings: pre-shot flush, require-scale, post-steam purge. */
	setStartSettings(preFlush: boolean, requireScale: boolean, steamPurge: boolean): Promise<void>;
	/** The profile sync's state: desired / last-pushed fingerprints, uploading, retrying. */
	profileSyncStatus(): Promise<ProfileSyncStatus>;
	/** Cancel an in-progress upload; emits `ProfileUploadFailed { Aborted }`. */
	cancelProfileUpload(): Promise<CoreOutput>;
	/**
	 * A profile write of upload `uploadId` (its `ProfileUploadStarted`
	 * number) did not reach the DE1: the core fails that upload at once
	 * (`ProfileUploadFailed { WriteFailed }`). A no-op unless it is still the
	 * running upload. `nowMs` is a `performance.now()` time.
	 */
	profileWriteFailed(nowMs: number, uploadId: number): Promise<CoreOutput>;
	/** `true` from an upload's start until the tail ack / failure / cancel. */
	profileUploadInProgress(): Promise<boolean>;
	/**
	 * Name of the profile most recently uploaded successfully — the
	 * "active profile on the DE1" identity. `null` until the first
	 * successful upload; cleared by `reset`. (Bridge-side Rust method is
	 * `active_profile_title()` because the Rust value comes straight from
	 * `Profile.title`, the community-v2 JSON contract field. The web
	 * facade renames it to `Name` for UI clarity.)
	 */
	activeProfileName(): Promise<string | null>;
	/**
	 * Pin the AC mains frequency the volume integrator uses. `50` or `60`
	 * pins; `0` returns to auto-detect. (The wasm enum can't express
	 * `Option<f32>` cleanly so `0` is the auto sentinel.)
	 */
	setLineFrequencyOverride(hz: 0 | 50 | 60): Promise<void>;
	/**
	 * The effective AC mains frequency in use, Hz — the override if pinned,
	 * else the detector's locked value (after 1+ s of telemetry into a
	 * shot), else `null`.
	 */
	lineFrequencyHz(): Promise<number | null>;
	/**
	 * Parse a legacy de1app `.shot` (Tcl-dict) history file. Returns the
	 * resulting Rust-shape `StoredShot` parsed from the bridge's JSON
	 * reply. Throws with the importer's error message if parsing
	 * fails.
	 */
	importLegacyTclShot(content: string): Promise<RustStoredShot>;
	/**
	 * Parse a modern de1app v2 `.shot.json` history file. Same return
	 * convention as `importLegacyTclShot`.
	 */
	importV2JsonShot(content: string): Promise<RustStoredShot>;
	/** Build a `CoreOutput` whose command queries the connected scale's settings. */
	queryScaleSettings(): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command reads one DE1 memory-mapped register.
	 * The DE1 answers on the `De1MmrRead` characteristic, decoding to an
	 * `MmrValue` event.
	 */
	readMmr(register: MmrRegister): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command reads a DE1 sensor's calibration —
	 * the current (in-use) calibration, or the factory one when `factory` is
	 * `true`. The DE1 answers on the `De1Calibration` characteristic, decoding
	 * to a `Calibration` event.
	 */
	readCalibration(sensor: CalTarget, factory?: boolean): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command writes a new sensor calibration:
	 * the DE1 reported `reported` while the externally-measured true value
	 * was `measured`. Both arguments are in the sensor's canonical units
	 * (°C / bar / ml·s⁻¹); the shell converts at the I/O boundary.
	 */
	writeCalibration(sensor: CalTarget, reported: number, measured: number): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command resets a sensor to its factory
	 * calibration. The DE1 starts applying the factory values immediately;
	 * the caller should follow up with `readCalibration` to surface the
	 * resulting in-use value.
	 */
	resetCalibrationToFactory(sensor: CalTarget): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command tares the connected scale. */
	tareScale(): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command starts the connected scale's built-in
	 * timer. Capability-gated to scales that support software timer commands
	 * (the Bookoo today); empty for weight-only / timer-less scales.
	 */
	startTimer(): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command stops the connected scale's built-in timer. */
	stopTimer(): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command resets the connected scale's built-in timer to zero. */
	resetTimer(): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose commands enable the connected scale's
	 * on-scale LCD in the unit the user has chosen. Capability-driven:
	 * the bridge asks the scale for its LCD-enable wire bytes (Decent
	 * one packet, Skale 2–3 writes); scales without an LCD reject with
	 * an `UnsupportedOnHardware` error. The shell schedules periodic
	 * `scaleHeartbeat` writes once the LCD is enabled for scales whose
	 * `ScaleCapabilities.heartbeat_interval_ms` is non-null. `unit` is the
	 * shell's legacy `'g' | 'oz'` pref; the bridge maps it to the
	 * core's `'grams' | 'ounces'` wire form.
	 */
	enableScaleLcd(unit: ShellWeightUnit): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose commands disable the connected scale's
	 * on-scale LCD. Capability-driven; rejects on scales without a
	 * settable LCD.
	 */
	disableScaleLcd(): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command emits one keep-alive heartbeat
	 * to the connected scale (Decent Scale needs this every ~2 s).
	 * Capability-driven; rejects on scales that don't need a heartbeat.
	 */
	scaleHeartbeat(): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose commands power off the connected scale.
	 * Capability-driven — Decent / Eureka / Solo expose this today;
	 * scales without a host-driven power-off reject with an
	 * `UnsupportedOnHardware` error.
	 */
	powerOffScale(): Promise<CoreOutput>;
	/**
	 * Cache the user's chosen weight unit on the core, so the Decent
	 * Scale LCD-enable auto-policy (triggered on the DE1's Idle entry)
	 * picks the right wire packet without the shell re-dispatching
	 * `enableScaleLcd` on every state change. The shell calls this
	 * whenever the `weightUnit` settings pref changes.
	 */
	setWeightUnitPref(unit: ShellWeightUnit): Promise<void>;
	/**
	 * Set the low-water warning threshold, ml (`undefined` = the 110 ml
	 * default, `0` = off). The core's monitor emits `WaterLow` once per dip
	 * and re-arms it on a refill, a threshold change or a new link.
	 */
	setWaterWarnMl(warnMl: number | undefined): Promise<void>;
	/**
	 * Latch every settings-driven core input from a `CommonSettings` JSON in
	 * one call — auto-tare, stop-on-weight, volume stop, max shot duration,
	 * weight unit, low-water threshold. The core sanitizes the blob first.
	 */
	applyCommonSettings(settingsJson: string): Promise<void>;
	/**
	 * Tell the core which profile is active — `profileJson` is the wire
	 * `Profile` JSON (`JSON.stringify(toCoreProfile(p))`); `undefined` = no
	 * active profile. Latches the
	 * beverage type (`SkipCleaning` disposition) and the per-step weight
	 * exits, so both follow the active profile even when the upload is
	 * skipped (restore at startup, fingerprint-cache hit). Also latched by
	 * every completed upload. Rejects on a JSON parse failure.
	 */
	setActiveProfile(profileJson: string | undefined): Promise<void>;
	/**
	 * Enable or disable auto-tare on shot start. Latched in the core and
	 * consulted on `ShotEvent::Started` regardless of who initiated the
	 * shot (Crema-tap or DE1 group-head touch). Default `true` until set.
	 */
	setAutoTare(enabled: boolean): Promise<void>;
	/**
	 * Enable or disable stop-at-weight. When `false`, SAW never arms even
	 * if a target weight is configured. Default `true` until set.
	 */
	setStopOnWeight(enabled: boolean): Promise<void>;
	/**
	 * Per-shot kill switch for the weight target — when `true`, the core
	 * skips arming weight-based auto-stop for the next shot regardless of
	 * the configured target. Independent of {@link setStopOnWeight} (the
	 * user's persistent pref). The shell flips this when the user toggles
	 * the QC yield dot OFF, and resets to `false` on every profile change.
	 */
	setWeightTargetDisabled(disabled: boolean): Promise<void>;
	/**
	 * What will end the shot — live armed targets while one runs, otherwise
	 * what WOULD arm if a shot started now. The one source of truth for
	 * stop-condition UI; never re-derive it shell-side (geota/crema#56).
	 */
	stopTargetsProjection(): Promise<{
		armed: boolean;
		weight: number | null;
		volume: number | null;
		maxTime: number | null;
		weightConfigured: number | null;
		weightBlocked: string | null;
		weightBlockedNote: string | null;
		/** The yield dot is off (`setWeightTargetDisabled`); the core turns it
		 *  back on for each new desired profile. */
		weightTargetDisabled: boolean;
	}>;
	/**
	 * Opt-in: arm the profile's volume limit (stop-at-volume) even while a
	 * scale is registered. Default off — volume is a no-scale fallback,
	 * never a competitor to stop-at-weight.
	 */
	setVolumeStopWithScale(enabled: boolean): Promise<void>;
	/**
	 * Opt-in: with no scale connected, stop at the weight target on the
	 * cup weight estimated from the DE1's flow. Default off.
	 */
	setFlowEstimateStop(enabled: boolean): Promise<void>;
	/**
	 * "Hot water after the shot" (#864): a recipe's hot water right after its
	 * shot starts by itself. Default off. The core decides which machines and
	 * builds may have it.
	 */
	setWaterFollow(on: boolean): Promise<void>;
	/** The setting's row for the DE1 connected now, a JSON `WaterFollowSetting`. */
	waterFollowSettingJson(): string;
	/**
	 * The learned SAW drip model as a JSON blob — persisted by the shell
	 * (localStorage) and re-seeded at startup via {@link loadSawModelJson}.
	 */
	sawModelJson(): Promise<string>;
	/**
	 * Seed the learned SAW drip model from its persisted blob (`null` when
	 * nothing is stored). `Corrupt` means the blob did not parse: the model
	 * started fresh and the caller must quarantine `content.raw`.
	 */
	loadSawModelJson(json: string | null): Promise<SawModelLoad>;
	/**
	 * The flow-calibration ledger (#673) as a JSON blob — persisted by the
	 * shell after each completed shot, carried in backups, and re-seeded at
	 * startup via {@link loadFlowCalibrationJson}. Never written to the DE1.
	 */
	flowCalibrationJson(): Promise<string>;
	/**
	 * Seed the flow-calibration ledger from its persisted blob (`null` when
	 * nothing is stored), with the same verdicts as {@link loadSawModelJson}.
	 */
	loadFlowCalibrationJson(json: string | null): Promise<SawModelLoad>;
	/**
	 * Merge a restored backup's flow-calibration ledger into the core's (a
	 * restore's merge into a ledger with rows, #697); save
	 * {@link flowCalibrationJson} after. `false` changes nothing.
	 */
	mergeFlowCalibrationJson(json: string): Promise<boolean>;
	/**
	 * The learned warm-ups (#671, time to ready) as a JSON blob, per machine
	 * — saved by the shell on each `WarmupModelChanged` (device-local, never
	 * in a backup) and re-seeded at startup via {@link loadWarmupModelJson}.
	 */
	warmupModelJson(): Promise<string>;
	/** Seed the learned warm-ups (`null` when nothing is stored); an unparsable blob loads empty. */
	loadWarmupModelJson(json: string | null): Promise<void>;
	/**
	 * Run the pure shot-quality analysis (the Decenza port —
	 * `de1_domain::shot_quality::analyze_shot`) over a stored shot's
	 * series. Stateless: a pure function of `input`, untouched by the
	 * live session, so it is safe to call for any historical shot at
	 * any time. Rejects with the core's message when the input fails
	 * to (de)serialize — callers treat a rejection as "no report".
	 */
	analyzeShotQuality(input: ShotQualityInput): Promise<ShotQualityReport>;
	/**
	 * Analyze a persisted shot end-to-end: the core builds the analysis
	 * input from the shot's own samples/profile (exact frame markers) and
	 * runs the detector cascade. `null` = too few samples to analyze —
	 * hide the quality card. Pass the store's `StoredShot` (it IS the
	 * core wire shape).
	 */
	analyzeStoredShotQuality(shot: unknown): Promise<ShotQualityReport | null>;
	/**
	 * What ended each step of a persisted shot, in the words both apps show
	 * (`de1_domain::step_endings`). Empty when it can't be told: no profile, no
	 * step numbers, a brew log.
	 */
	storedShotSteps(shot: unknown, units: StepUnits): Promise<ShotStep[]>;
	/** The running shot's steps so far; read it on each `ShotFrameChanged`. */
	runningShotSteps(units: StepUnits): ShotStep[];
	/** The coffee and profile of the next shot, a `ShotPair` JSON; `null` = nothing is drawn behind it. */
	nextShotPair(): string | null;
	/** The shots the history has for that pair; `pair` as {@link nextShotPair} gave it. */
	setShotsBehind(pair: string, shots: BehindShots): void;
	/** The history changed (`null`: anything may have): the next shot's ones it may have made wrong go at once. Whether one went. */
	shotsBehindChanged(change: ChangeSet | null): boolean;
	/** The shot to draw behind the graph. `shotShown`: the graph shows a shot, not the ready state. */
	graphBehind(setting: GraphBehind, shotShown: boolean): BehindShot | null;
	/**
	 * Clear the running scale-derived peaks (peak weight + final weight)
	 * without disturbing pressure / temperature peaks. The Scale page's
	 * "Reset peak" button.
	 */
	resetScalePeaks(): Promise<void>;
	/**
	 * Enable / disable steam eco mode: after the eco delay without
	 * steaming, the core lowers the idle steam heater to its eco
	 * temperature, and steaming or app activity restores it. Returns the
	 * `CoreOutput` whose commands write the new steam settings to the DE1.
	 */
	enableSteamEcoMode(enabled: boolean): Promise<CoreOutput>;
	/**
	 * Set the global maximum shot duration, seconds. `undefined` means
	 * "no max." Legacy default is 60 s.
	 */
	setMaxShotDuration(seconds: number | undefined): Promise<void>;
	/**
	 * Build a `CoreOutput` whose command fires a beep on the connected
	 * scale. Capability-driven — Eureka / Solo support it; other scales
	 * reject with `UnsupportedOnHardware`.
	 */
	scaleBeep(): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command explicitly sets the connected
	 * scale's display unit to grams. Capability-driven — Eureka / Solo
	 * / Difluid expose this. For scales whose unit lives in the
	 * LCD-enable bytes (Decent / Skale) the unit is set via
	 * `enableScaleLcd`; for toggle-only scales (Hiroia) use
	 * `toggleScaleUnit`.
	 */
	setScaleUnitGrams(): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command toggles the connected scale's
	 * display unit. Capability-driven — Hiroia is the only scale that
	 * exposes a toggle today.
	 */
	toggleScaleUnit(): Promise<CoreOutput>;
	/**
	 * "Turn the scale off when the DE1 sleeps" for `role`'s scale
	 * (`CommonSettings.scaleOffOnSleep` / `doseScaleOffOnSleep`). Call on an
	 * edit; `applyCommonSettings` carries it otherwise.
	 */
	setScaleOffOnSleep(role: ScaleRole, enabled: boolean): Promise<void>;
	/**
	 * Build a `CoreOutput` whose command sets the scale beeper volume. This and
	 * the setters below with a `role` set that scale's: the cup scale's unless
	 * told otherwise.
	 */
	setScaleVolume(level: number, role?: ScaleRole): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command sets the scale auto-standby timeout. */
	setScaleStandby(minutes: number, role?: ScaleRole): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command toggles scale flow smoothing. */
	setScaleFlowSmoothing(enabled: boolean): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command toggles scale anti-mistouch. */
	setScaleAntiMistouch(enabled: boolean, role?: ScaleRole): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose commands switch the scale display mode. */
	setScaleMode(modeId: number, role?: ScaleRole): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command selects the scale auto-stop mode. */
	setScaleAutoStop(modeId: number): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command sets the auto-stop mode for one of the
	 * scale's `auto_stop_targets` (a Bookoo Ultra on firmware 4+: flow rate `1`,
	 * ratio `2`).
	 */
	setScaleAutoStopFor(targetId: number, modeId: number): Promise<CoreOutput>;
	/** Build a `CoreOutput` whose command sets how the scale powers on (an id of its `power_on` options). */
	setScalePowerOn(id: number, role?: ScaleRole): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command has the scale offer one of its
	 * `offered_modes` or not. Empty when it would be left with none.
	 */
	setScaleModeOffered(id: number, offered: boolean, role?: ScaleRole): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command writes the DE1's water-tank refill
	 * threshold (`cuuid_11`). `thresholdMm` is the level at or below which the
	 * DE1 should ask for a refill.
	 */
	setRefillThreshold(thresholdMm: number): Promise<CoreOutput>;
	/**
	 * Build a `CoreOutput` whose command writes one DE1 memory-mapped
	 * register. `value` is the raw little-endian word the register expects
	 * (already scaled); `byteLen` is `1`, `2`, or `4`.
	 */
	writeMmr(register: MmrRegister, value: number, byteLen: number): Promise<CoreOutput>;
	/** Set the fan-on temperature threshold. Celsius is the canonical unit (see docs/25 §7). */
	setFanThreshold(celsius: number): Promise<CoreOutput>;
	/** Set the tank desired water-temperature threshold. Celsius is the canonical unit (see docs/25 §7). */
	setTankThreshold(celsius: number): Promise<CoreOutput>;
	/**
	 * Set the steam / hot-water targets and the hot-water dose. The core keeps
	 * the combined packet (cuuid_0B) in step with them: the hot-water volume
	 * and timeout come from the dose, the group target is the effective
	 * profile's temperature, and the fields it doesn't own (the flag byte, the
	 * espresso volume) are kept.
	 */
	setSteamHotwaterTargets(targets: SteamHotWaterTargets): Promise<CoreOutput>;
	/**
	 * The core's resolved hot-water target (`null` until a dose is set). Read
	 * it after an input change of the shell's own; other changes arrive as
	 * the `HotWaterTarget` event.
	 */
	hotWaterTarget(): Promise<HotWaterTarget | null>;
	/** Set the steam flow rate, ml/s. */
	setSteamFlow(mlPerS: number): Promise<CoreOutput>;
	/** Set the seconds of high-flow steam at the start of a steam cycle. */
	setSteamHighflowStart(seconds: number): Promise<CoreOutput>;
	/** Set the hot-water flow rate, ml/s. */
	setHotWaterFlowRate(mlPerS: number): Promise<CoreOutput>;
	/** Set the flush flow rate, ml/s. */
	setFlushFlowRate(mlPerS: number): Promise<CoreOutput>;
	/** Set the flush water target temperature. Celsius is the canonical unit; wire value is `celsius × 10`. */
	setFlushTemp(celsius: number): Promise<CoreOutput>;
	/** Set the flush timeout, milliseconds. */
	setFlushTimeout(ms: number): Promise<CoreOutput>;
	/** Enable / disable the tablet's USB charging output. */
	setUsbChargerOn(enabled: boolean): Promise<CoreOutput>;
	/**
	 * Ask the DE1 to enter a machine state — Sleep (0), Idle (1),
	 * Espresso (2), Steam (3), HotWater (4), Flush (5), Descale (6),
	 * Clean (7). Writes one byte to RequestedState (cuuid_02). Idle is
	 * Stop; a Wake is {@link requestWake}, never this. Most non-Sleep /
	 * Idle states are normally initiated by the on-machine touch
	 * buttons; the shell exposes them for completeness.
	 */
	requestMachineState(state: import('./crema-core').MachineState): Promise<CoreOutput>;
	/**
	 * A user's Wake, from any button or screen: written only to a DE1 still
	 * asleep at the write, never a Stop. `CremaCore::request_wake` (#1301).
	 */
	requestWake(): Promise<HeadlessAnswer>;
	/**
	 * Whether the request the core prepared under `token` (a wake, a sleep,
	 * the water after a shot)
	 * (its write's `token`) may be written now, as it leaves the GATT queue.
	 * `latestState`: the state byte the link last reported, which can be
	 * ahead of the core's. Synchronous, so nothing comes between the answer
	 * and the write. `CremaCore::accept_request`.
	 */
	acceptRequest(token: string, nowMs: number, latestState: number | null, behind: boolean): boolean;
	/**
	 * The one-way wake at the core's `nowMs` (`performance.now()`): a write
	 * only to a DE1 still asleep, so it never stops a shot as Stop's Idle
	 * would. An ask: it may wait for the link and goes out when
	 * the core admits it. `CremaCore::headless_wake` (#828).
	 */
	headlessWake(nowMs: number, unattended: boolean): Promise<HeadlessAnswer>;
	/** The one-way sleep: a write only to a DE1 still resting. `CremaCore::headless_sleep` (#828). */
	headlessSleep(nowMs: number): Promise<HeadlessAnswer>;
	/** The asker withdraws power intent `intent`: nothing of it goes out after. `CremaCore::cancel_power`. */
	cancelPower(intent: number): Promise<void>;
	/**
	 * Cancel the maintenance cycle the core is following — a Descale /
	 * Clean / AirPurge held for preheat on old DE1 firmware (< 1356 or
	 * unknown), or one running (asks the machine for Idle). Empty when
	 * nothing is followed. Progress arrives as `MaintenanceProgress` events.
	 */
	cancelMaintenance(): Promise<CoreOutput>;
	/**
	 * Run the DE1 connect sweep: every machine setting Crema owns a
	 * preference for (USB charger, fan, heater tweaks, refill point, tank
	 * threshold, steam / hot water, flush, eco) as one core-built write list.
	 */
	connectSweep(
		settings: import('./crema-core').ConnectSweepSettings,
		nowMs: number
	): Promise<CoreOutput>;
	/**
	 * The once-a-minute USB-charger check (Decenza `BatteryManager`) —
	 * `batteryPercent` is the tablet's battery, `null` when unreadable.
	 */
	usbChargerTick(
		mode: import('./crema-core').UsbChargingMode,
		batteryPercent: number | null
	): Promise<CoreOutput>;
	/**
	 * Feed the idle-sleep timer ("Sleep after") one input at the
	 * shell's wall-clock `nowMs` — see `CremaCore::idle_sleep`. On a tick the
	 * output carries the Sleep write when the timer fires; on activity, a
	 * throttled `UserPresent` poke.
	 */
	idleSleep(
		input: import('./crema-core').IdleSleepInput,
		nowMs: number
	): Promise<CoreOutput>;
	/**
	 * Name the DE1 a new link is to (`CremaCore::set_de1_link_id`): the
	 * browser's id for it, empty when not known. Before the link is said to be
	 * ready; the core forgets it when the link ends.
	 */
	setDe1LinkId(id: string): Promise<void>;
	/**
	 * Set the scheduled wake / sleep (`CremaCore::set_machine_schedule`) at
	 * local wall-clock `localMs` ({@link localNowMs}). A Bengle gets its
	 * firmware wake windows in the output.
	 */
	setMachineSchedule(
		schedule: import('./crema-core').MachineSchedule,
		localMs: number
	): Promise<CoreOutput>;
	/**
	 * The one periodic tick (`CremaCore::presence_tick`): the schedule at the
	 * local wall clock and `Date.now()` of the same instant (only their
	 * difference, the zone offset, widens the grace) and the core clock, then
	 * the idle-sleep timer at its own clock `idleNowMs` (the one
	 * {@link idleSleep} takes), always in that order.
	 */
	presenceTick(
		localMs: number,
		utcMs: number,
		nowMs: number,
		idleNowMs: number
	): Promise<CoreOutput>;
	/**
	 * Report one DE1 MMR write's delivery (`CremaCore::on_mmr_write_result`):
	 * a Bengle's wake-schedule push lands once all its writes did.
	 */
	onMmrWriteResult(data: Uint8Array, ok: boolean): Promise<CoreOutput>;
	/**
	 * Report one `De1ShotSettingsWhenIdle` write's outcome, by its token
	 * (`CremaCore::shot_settings_write_result`, #847): `delivered` false when
	 * its idle guard held it, so the core writes it again on the next idle
	 * DE1.
	 */
	shotSettingsWriteResult(token: string, delivered: boolean): Promise<CoreOutput>;
	/**
	 * Report a `De1ShotSettingsWhenIdle` write that failed or was skipped
	 * (`CremaCore::shot_settings_write_unknown`, #1095): the DE1 may hold it.
	 */
	shotSettingsWriteUnknown(token: string): Promise<CoreOutput>;
	/**
	 * The user typed a steam time (`CremaCore::set_steam_time`, #847): it wins
	 * over a time set from milk weight.
	 */
	setSteamTime(seconds: number): Promise<CoreOutput>;
	/** Steam from milk weight on or off (`CremaCore::set_steam_from_milk`, #847). */
	setSteamFromMilk(enabled: boolean): Promise<CoreOutput>;
	/** "Learn from my stops" on or off (`CremaCore::set_steam_learn_from_stops`, #848). */
	setSteamLearnFromStops(enabled: boolean): Promise<void>;
	/** The Steam card's "from milk weight" state now; changes arrive as `SteamFromMilk`. */
	steamFromMilkView(): Promise<SteamMilkView>;
	/** −5 s on the running steam (#848): a stop request, never a timer write. */
	steamStopSooner(): Promise<CoreOutput>;
	/** "Top up 5 s" (#848): the next steam runs 5 s. Does nothing unless offered. */
	steamTopUp(): Promise<CoreOutput>;
	/** The calibration sheet opened or closed (#848): 120 s on the DE1's timer while open. */
	setSteamCalibrating(open: boolean): Promise<CoreOutput>;
	/** Seconds `milkG` would steam with `point` saved, or null when it gives no time. */
	steamCalibrationPreview(point: CalibrationPoint, milkG: number): Promise<number | null>;
	/** What a recipe's Steam step (as stored) would steam for with no milk weighed yet (#856); null for another kind. */
	steamStepPreview(stepJson: string): Promise<SteamStepTime | null>;
	/** Every DE1's steam calibration and stops, saved on `SteamCalibrationChanged`. */
	steamCalibrationJson(): Promise<string>;
	/** Seed the steam calibration from its stored document (null: none). */
	loadSteamCalibrationJson(json: string | null): Promise<CoreOutput>;
	/** The connected DE1's steam calibration (empty before its serial is read). */
	steamCalibrationPoints(): Promise<SteamCalibration>;
	/** The connected DE1's calibrated flows, each with the time `milkG` steams for, and its recorded stops. */
	steamCalibrationSummary(milkG: number | null): Promise<SteamCalibrationSummary>;
	/** Add a point to the connected DE1's calibration. Throws the core's reason. */
	addSteamCalibrationPoint(point: CalibrationPoint): Promise<CoreOutput>;
	/** Remove the connected DE1's points made at `atMs`. */
	removeSteamCalibrationPoint(atMs: number): Promise<CoreOutput>;
	/** Tell the firmware whether the user is present (distinct from feature flags). */
	setUserPresent(present: boolean): Promise<CoreOutput>;
	/** Set the firmware feature-flag bitmask (distinct from user-present). */
	setFeatureFlags(flags: number): Promise<CoreOutput>;
	/** Override the refill-kit presence flag (0/1/2). */
	setRefillKitPresent(state: number): Promise<CoreOutput>;
	/**
	 * Set the mains heater voltage. **Damaging if mis-set** — wrong voltage
	 * on the wrong wall outlet can permanently damage the heater. Gate
	 * behind `MainsConfirmModal`. Only `120` and `230` are accepted; the
	 * core rejects any other value (the call throws). Wire-side the value
	 * carries the firmware's `+1000` user-committed marker.
	 */
	setHeaterVoltage(volts: 120 | 230): Promise<CoreOutput>;
	/**
	 * Reset 7 machine settings to factory baseline — mirrors reaprime's
	 * `DELETE /api/v1/machine/settings/reset`. Emits 7 sequential MMR
	 * writes (fan threshold, hot-water idle temp, heater phase 1/2 flows,
	 * espresso warmup timeout, refill kit auto, steam purge mode). The
	 * flow calibration, profiles, shot history, and app preferences are
	 * untouched.
	 */
	resetMachineDefaults(): Promise<CoreOutput>;
	/** Set the cup-warmer temperature (Bengle models only). Celsius is the canonical unit (see docs/25 §7). */
	setCupWarmerTemp(celsius: number): Promise<CoreOutput>;
	/** Set the flow-calibration multiplier (scaled `int(1000 × multiplier)`). */
	setCalibrationFlowMultiplier(multiplier: number): Promise<CoreOutput>;
	/** The flow-calibration view of the connected DE1 (#674). */
	flowCalView(): Promise<FlowCalView>;
	/** Turn Auto flow calibration on or off (`nowMs`: wall clock). */
	flowCalSetSwitch(on: boolean, nowMs: number): Promise<CoreOutput>;
	/** Set a profile's Fixed multiplier, or turn it off (`null`). */
	flowCalSetFixed(profileId: string, multiplier: number | null, nowMs: number): Promise<CoreOutput>;
	/** Set the machine default multiplier, recorded in its history. */
	flowCalSetMachineDefault(multiplier: number, nowMs: number): Promise<CoreOutput>;
	/** Relearn a profile's Auto value. */
	flowCalRelearn(profileId: string, nowMs: number): Promise<CoreOutput>;
	/** Undo a profile's newest change (`null`: the machine default's). */
	flowCalUndo(profileId: string | null, nowMs: number): Promise<CoreOutput>;
	/** Keep the DE1's changed value, or put Crema's back. */
	flowCalResolveAttention(keep: boolean, nowMs: number): Promise<CoreOutput>;
	/** Hide a profile's suggestion card ("Not now"). */
	flowCalDismissSuggestion(profileId: string): Promise<CoreOutput>;
	/** Try again after a write and its retry didn't land. */
	flowCalTryAgain(): Promise<CoreOutput>;
	/** What the shot line adds for a stored shot of a profile (read-only);
	 *  may hold `{name:ID}`. */
	flowCalShotLine(shotId: string, profileId: string | null): Promise<string>;
	/** The "Weight estimate model" row of the connected DE1 (#675). */
	retentionView(): Promise<RetentionView>;
	/** "Use defaults" on the weight estimate's learned retention (#675). */
	retentionUseDefaults(): Promise<CoreOutput>;
	/** "Learn again", and Undo of "Use defaults" (#675). */
	retentionLearnAgain(): Promise<CoreOutput>;
	/** What a stored shot's estimate line adds for its model (#675):
	 *  " · learned from 12 weighed shots", or empty. */
	retentionShotSuffix(estimateModelShots: number | null): Promise<string>;
	/** Set the hot-water phase-1 flow rate, ml/s (scaled `int(10 × rate)` on the wire). MMR `0x803810`, 4-byte LE. */
	setPhase1FlowRate(mlPerS: number): Promise<CoreOutput>;
	/** Set the hot-water phase-2 flow rate, ml/s (scaled `int(10 × rate)` on the wire). MMR `0x803814`, 4-byte LE. */
	setPhase2FlowRate(mlPerS: number): Promise<CoreOutput>;
	/** Set the hot-water boiler idle target temperature; Celsius is canonical (see docs/25 §7). Wire value is `celsius × 10` (MMR `0x803818`, 4-byte LE). */
	setHotWaterIdleTemp(celsius: number): Promise<CoreOutput>;
	/** Set the espresso group warmup timeout, seconds (scaled `int(10 × s)` on the wire). MMR `0x803838`, 4-byte LE. */
	setEspressoWarmupTimeout(seconds: number): Promise<CoreOutput>;
	/** Set the steam two-tap-stop (`steamPurgeMode`), 0/1. MMR `0x803850`, 4-byte LE int. */
	setSteamTwoTapStop(value: number): Promise<CoreOutput>;
	/**
	 * The standard DE1 profiles Crema ships built in, as a parsed array of
	 * {@link Profile}. The bridge returns a JSON-string of `Profile[]` (the
	 * "Option S" encoding); this method parses it. The list is read-only — the
	 * built-in corpus is fixed at compile time in the core.
	 */
	builtinProfiles(): Promise<Profile[]>;
}

/**
 * The memoized core-load promise. The wasm bundle and its `CremaBridge` are a
 * process-wide singleton: `loadCore()` is called from more than one place (the
 * orchestrator's `createCremaApp` and `ProfileStore.ensureLoaded`), and each
 * must get the *same* `CremaCore` instance — two independent `CremaBridge`es
 * would mean two divergent core sessions. Caching the `Promise` here, rather
 * than the resolved value, also collapses concurrent first calls onto one
 * in-flight load.
 */
let corePromise: Promise<CremaCore> | undefined;

/**
 * The loaded wasm namespace, captured by {@link createCore} so synchronous
 * helpers (e.g. {@link newProfileId}) can reach the pure top-level wasm
 * exports without re-doing the async init. `undefined` until the first
 * {@link loadCore} resolves.
 */
let wasmModule: typeof import('#lib/wasm/de1_wasm.js') | undefined;

/**
 * Mint a fresh profile ID — a UUID v7 (RFC 9562, 2024) in the
 * 36-character dashed form, e.g. `01910f80-7a3b-7c54-b2d1-23a4f8e9cd00`.
 *
 * Synchronous wrapper over the wasm `newProfileId` export, which the
 * Rust core ([`de1_domain::new_profile_id`]) backs. Requires
 * {@link loadCore} to have resolved at least once: every place that
 * calls this (profile create / duplicate / import) sits behind the
 * orchestrator's boot, where the core has already loaded.
 *
 * Used for **custom** profiles. Built-in profile IDs are pre-generated
 * and ship in `core/de1-domain/profiles/builtin.json` — not minted at
 * runtime.
 *
 * @throws `Error` if the wasm module has not been loaded yet
 *  (a programming error — call `await loadCore()` once at boot).
 */
export function newProfileId(): string {
	if (!wasmModule) {
		throw new Error(
			'newProfileId() called before the wasm core was loaded; await loadCore() first'
		);
	}
	return wasmModule.newProfileId();
}

/**
 * The hot-water steppers' ranges, chips and default dose, from the core.
 *
 * @throws `Error` if the wasm module has not been loaded yet.
 */
export function hotWaterBounds(): HotWaterBounds {
	if (!wasmModule) {
		throw new Error('hotWaterBounds() called before the wasm core was loaded');
	}
	return JSON.parse(wasmModule.hotWaterBoundsJson()) as HotWaterBounds;
}

/**
 * Load the wasm core and return the async facade.
 *
 * Dynamic-imports the `de1-wasm` bundle, `await`s its async `init()`, and
 * constructs a `CremaBridge`. The bundle is `--target web`: its default export
 * is the async `init()`, and `CremaBridge` / `NotificationSource` are named
 * exports.
 *
 * Memoized: every call returns the same `Promise<CremaCore>`, so the whole app
 * shares one `CremaBridge` instance.
 */
export function loadCore(): Promise<CremaCore> {
	if (!corePromise) corePromise = createCore();
	return corePromise;
}

/** The actual one-time wasm load + facade construction, memoized by {@link loadCore}. */
async function createCore(): Promise<CremaCore> {
	const wasm = await import('#lib/wasm/de1_wasm.js');
	await wasm.default();
	// Cache the namespace so the synchronous top-level helpers (e.g.
	// `newProfileId`) can reach the wasm without going through the
	// async facade — these helpers run from synchronous edit-shell
	// paths (create / duplicate / import a profile).
	wasmModule = wasm;
	// Mirror the wasm namespace onto `window` so deep modules that
	// can't import `#lib/core` without a cycle (e.g. `$lib/history/model`'s
	// `shotId` minter) can still reach into the Rust UUID-v7 minter
	// once the core is loaded. SSR / test paths fall back to
	// `crypto.randomUUID`.
	if (typeof window !== 'undefined') {
		(window as { __cremaWasmCore?: typeof wasm }).__cremaWasmCore = wasm;
	}
	// Once the bridge stops (too many panics), the guard answers every call
	// itself instead of entering the wasm, and tells the shell once.
	const stoppedListeners: ((reason: string) => void)[] = [];
	const bridge = guardStoppedBridge(new wasm.CremaBridge(), (reason) => {
		for (const listener of stoppedListeners) listener(reason);
	});

	/**
	 * Map a facade `NotificationSource` string onto the wasm numeric enum.
	 * Confining the wasm enum here means no caller ever imports a wasm type.
	 */
	const toWasmSource = (
		source: NotificationSource
	): (typeof wasm.NotificationSource)[keyof typeof wasm.NotificationSource] => {
		switch (source) {
			case 'De1State':
				return wasm.NotificationSource.De1State;
			case 'De1ShotSample':
				return wasm.NotificationSource.De1ShotSample;
			case 'ScaleWeight':
				return wasm.NotificationSource.ScaleWeight;
			case 'ScaleCommand':
				return wasm.NotificationSource.ScaleCommand;
			case 'De1WaterLevels':
				return wasm.NotificationSource.De1WaterLevels;
			case 'De1Version':
				return wasm.NotificationSource.De1Version;
			case 'De1MmrRead':
				return wasm.NotificationSource.De1MmrRead;
			case 'De1Calibration':
				return wasm.NotificationSource.De1Calibration;
			case 'De1ShotSettings':
				return wasm.NotificationSource.De1ShotSettings;
			case 'De1ProfileHeader':
				return wasm.NotificationSource.De1ProfileHeader;
			case 'De1FrameAck':
				return wasm.NotificationSource.De1FrameAck;
			case 'De1HeaderAck':
				return wasm.NotificationSource.De1HeaderAck;
			case 'ScaleButton':
				return wasm.NotificationSource.ScaleButton;
			case 'GrinderNotify':
				return wasm.NotificationSource.GrinderNotify;
			case 'DoseScaleWeight':
				return wasm.NotificationSource.DoseScaleWeight;
			case 'DoseScaleCommand':
				return wasm.NotificationSource.DoseScaleCommand;
			case 'DoseScaleButton':
				return wasm.NotificationSource.DoseScaleButton;
			case 'De1BengleSample':
				return wasm.NotificationSource.De1BengleSample;
			case 'ThermometerNotify':
				return wasm.NotificationSource.ThermometerNotify;
			case 'ThermometerBattery':
				return wasm.NotificationSource.ThermometerBattery;
			case 'ScaleBattery':
				return wasm.NotificationSource.ScaleBattery;
			case 'DoseScaleBattery':
				return wasm.NotificationSource.DoseScaleBattery;
		}
	};

	/**
	 * Map a typeshare `MmrRegister` string onto the wasm numeric `MmrReg`
	 * enum. The two enums are kept name-for-name in sync — `MmrRegister` is
	 * generated from the core's register list, `MmrReg` is its wasm mirror.
	 */
	const toWasmMmrReg = (
		register: MmrRegister
	): (typeof wasm.MmrReg)[keyof typeof wasm.MmrReg] => wasm.MmrReg[register];

	/** Map a typeshare `CalTarget` string onto the wasm numeric `CalSensor`. */
	const toWasmCalSensor = (
		sensor: CalTarget
	): (typeof wasm.CalSensor)[keyof typeof wasm.CalSensor] => wasm.CalSensor[sensor];

	/** Parse a bridge JSON string into a typed `CoreOutput`. */
	const parseOutput = (raw: string): CoreOutput => JSON.parse(raw) as CoreOutput;

	// `lastNotificationAtMs` is mutated inside `onNotification` so it stays
	// in lockstep with whatever timestamp the core just stamped into its
	// rolling capture buffer. Held in a closure-captured `let` and read via
	// a getter so the facade's interface still presents it as a `readonly`
	// number from the outside.
	let lastNotificationAtMs: number | null = null;
	return {
		recipeCore: bridge,
		async onNotification(source, data, nowMs, handled) {
			lastNotificationAtMs = nowMs;
			try {
				return parseOutput(bridge.on_notification(toWasmSource(source), data, nowMs));
			} finally {
				handled?.();
			}
		},
		async onProfileWriteAck(source, data, nowMs, uploadId) {
			return parseOutput(
				bridge.on_profile_write_ack(toWasmSource(source), data, nowMs, uploadId)
			);
		},
		get lastNotificationAtMs(): number | null {
			return lastNotificationAtMs;
		},
		async onTick(nowMs) {
			return parseOutput(bridge.on_tick(nowMs));
		},
		async stopWritten(atMs) {
			return parseOutput(bridge.stop_written(atMs));
		},
		async onScaleWriteResult(ok) {
			return parseOutput(bridge.on_scale_write_result(ok));
		},
		takeStoredShot(ctx) {
			const json = bridge.take_stored_shot(JSON.stringify(ctx));
			return JSON.parse(json) as Record<string, unknown> | null;
		},
		setShotSelections(selections) {
			bridge.set_shot_selections(JSON.stringify(selections));
		},
		setScaleButtons(entries) {
			bridge.set_scale_buttons(JSON.stringify(entries));
		},
		setScaleTimerModes(modes) {
			bridge.set_scale_timer_modes(JSON.stringify(modes));
		},
		panicRecoveries() {
			return bridge.panic_recoveries();
		},
		onCoreStopped(listener) {
			stoppedListeners.push(listener);
		},
		pick(requestJson) {
			return bridge.pick_json(requestJson);
		},
		resolveBagSelection(inputJson) {
			return bridge.resolve_bag_selection_json(inputJson);
		},
		recipeReadyView(requestJson) {
			return bridge.recipe_ready_view_json(requestJson);
		},
		recipeShotPreview(requestJson) {
			return bridge.recipe_shot_preview_json(requestJson);
		},
		waterPourView() {
			return bridge.water_pour_view_json();
		},
		async reset() {
			return parseOutput(bridge.reset());
		},
		async de1LinkLost() {
			return parseOutput(bridge.de1_link_lost());
		},
		async firmwareFlashBlockers(conditions) {
			return JSON.parse(bridge.firmware_flash_blockers(JSON.stringify(conditions))) as FlashBlocker[];
		},
		async firmwareFlashStart(image, confirmedId, conditions, nowMs) {
			return parseStep(bridge.firmware_flash_start(image, confirmedId, JSON.stringify(conditions), nowMs));
		},
		async firmwareFlashOnWriteAck(nowMs) {
			return parseStep(bridge.firmware_flash_on_write_ack(nowMs));
		},
		async firmwareFlashOnWriteFailed(message, nowMs) {
			return parseStep(bridge.firmware_flash_on_write_failed(message, nowMs));
		},
		async firmwareFlashOnFwMap(data, nowMs) {
			return parseStep(bridge.firmware_flash_on_fw_map(data, nowMs));
		},
		async firmwareFlashOnReadFailed(nowMs) {
			return parseStep(bridge.firmware_flash_on_read_failed(nowMs));
		},
		async firmwareFlashTick(nowMs) {
			return parseStep(bridge.firmware_flash_tick(nowMs));
		},
		async firmwareFlashBindMachine(serial, linkId) {
			bridge.firmware_flash_bind_machine(serial, linkId);
		},
		async firmwareFlashLinkRestored(nowMs, machine) {
			return parseStep(bridge.firmware_flash_link_restored(nowMs, machine));
		},
		async firmwareFlashCancel(nowMs) {
			return parseStep(bridge.firmware_flash_cancel(nowMs));
		},
		async firmwareFlashDismiss() {
			return bridge.firmware_flash_dismiss();
		},
		async firmwareFlashExit() {
			return bridge.firmware_flash_exit();
		},
		async firmwareFlashRestoreAwaiting(build, unconfirmed, nowMs) {
			return parseStep(bridge.firmware_flash_restore_awaiting(build, unconfirmed, nowMs));
		},
		async firmwareFlashRestoreEraseHold(build, holdMsLeft, nowMs) {
			return parseStep(bridge.firmware_flash_restore_erase_hold(build, holdMsLeft, nowMs));
		},
		async firmwareFlashRestoreVerifying(build, holdMsLeft, nowMs) {
			return parseStep(bridge.firmware_flash_restore_verifying(build, holdMsLeft, nowMs));
		},
		async firmwareLocksWrites() {
			return bridge.firmware_locks_writes();
		},
		async firmwareFlashStatus(nowMs) {
			return parseStep(bridge.firmware_flash_status(nowMs));
		},
		async captureSliceJsonl(fromMs, toMs) {
			return bridge.capture_slice_jsonl(fromMs, toMs);
		},
		async captureClear() {
			bridge.capture_clear();
		},
		async beginReplay() {
			bridge.begin_replay();
		},
		async setFirstStepGuard(on) {
			bridge.set_first_step_guard(on);
		},
		async endReplay() {
			bridge.end_replay();
		},
		async inReplay() {
			return bridge.in_replay();
		},
		async connectScale(advertisedName, serviceUuids) {
			return bridge.connect_scale(advertisedName, [...serviceUuids]);
		},
		async disconnectScale() {
			bridge.disconnect_scale();
		},
		async scaleLinkLost() {
			bridge.scale_link_lost();
		},
		async scaleLinkReady() {
			bridge.scale_link_ready();
		},
		async doseScaleLinkLost() {
			bridge.dose_scale_link_lost();
		},
		async doseScaleLinkReady() {
			bridge.dose_scale_link_ready();
		},
		async disconnectNeedsConfirm() {
			return bridge.disconnect_needs_confirm();
		},
		async scaleCapabilities() {
			const raw = bridge.scale_capabilities();
			return raw === undefined ? undefined : (JSON.parse(raw) as ScaleCapabilities);
		},
		async scaleUuids() {
			const raw = bridge.scale_uuids();
			return raw === undefined ? undefined : (JSON.parse(raw) as ScaleUuids);
		},
		async connectDoseScale(advertisedName, serviceUuids) {
			return bridge.connect_dose_scale(advertisedName, [...serviceUuids]);
		},
		async disconnectDoseScale() {
			return parseOutput(bridge.disconnect_dose_scale());
		},
		async doseScaleUuids() {
			const raw = bridge.dose_scale_uuids();
			return raw === undefined ? undefined : (JSON.parse(raw) as ScaleUuids);
		},
		async doseScaleCapabilities() {
			const raw = bridge.dose_scale_capabilities();
			return raw === undefined ? undefined : (JSON.parse(raw) as ScaleCapabilities);
		},
		async tareDoseScale() {
			return parseOutput(bridge.tare_dose_scale());
		},
		async doseScaleBeep() {
			return parseOutput(bridge.dose_scale_beep());
		},
		async powerOffDoseScale() {
			return parseOutput(bridge.power_off_dose_scale());
		},
		async doseScaleHeartbeat() {
			return parseOutput(bridge.dose_scale_heartbeat());
		},
		async onDoseScaleWriteResult(ok) {
			return parseOutput(bridge.on_dose_scale_write_result(ok));
		},
		async setDoseFillEnabled(enabled) {
			return parseOutput(bridge.set_dose_fill_enabled(enabled));
		},
		async setDoseCupTareEnabled(enabled) {
			bridge.set_dose_cup_tare_enabled(enabled);
		},
		async setDoseAvoidAutoEnabled(enabled) {
			return parseOutput(bridge.set_dose_avoid_auto_enabled(enabled));
		},
		async setPickedRecipe(docJson, shotProfilesJson) {
			return parseOutput(bridge.set_picked_recipe(docJson ?? undefined, shotProfilesJson ?? undefined, performance.now()));
		},
		async setContainers(containers) {
			return parseOutput(bridge.set_containers(JSON.stringify(containers)));
		},
		async pickContainer(role, containerId) {
			return parseOutput(bridge.pick_container(role, containerId ?? undefined));
		},
		activeVessel(role) {
			return bridge.active_vessel(role) ?? null;
		},
		steadyWeightG(role) {
			return bridge.steady_weight_g(role) ?? null;
		},
		doseFollow() {
			return JSON.parse(bridge.dose_follow()) as DoseFollowView;
		},
		swapScaleRoles() {
			return bridge.swap_scale_roles();
		},
		async setDoseFollowPaused(paused) {
			return parseOutput(bridge.set_dose_follow_paused(paused));
		},
		async useCupWeightAsDose(nowMs, wallMs) {
			return parseOutput(bridge.use_cup_weight_as_dose(nowMs, wallMs));
		},
		weightChip(nowMs, recipeRun, asksTare) {
			return JSON.parse(bridge.weight_chip(nowMs, recipeRun, asksTare, undefined)) as WeightChipView;
		},
		setWallClock(nowMs, wallMs) {
			bridge.set_wall_clock(BigInt(Math.max(0, Math.round(nowMs))), BigInt(Math.max(0, Math.round(wallMs))));
		},
		async connectThermometer(deviceId, serviceUuids) {
			return bridge.connect_thermometer(deviceId, [...serviceUuids]);
		},
		async thermometerSubscribed(nowMs) {
			bridge.thermometer_subscribed(nowMs);
		},
		async disconnectThermometer() {
			return parseOutput(bridge.disconnect_thermometer());
		},
		async thermometerUuids() {
			const raw = bridge.thermometer_uuids();
			return raw === undefined ? undefined : (JSON.parse(raw) as ThermometerUuids);
		},
		async setMilkStopTarget(targetC) {
			return parseOutput(bridge.set_milk_stop_target(targetC ?? undefined));
		},
		async milkLeadJson() {
			return bridge.milk_lead_json();
		},
		async loadMilkLeadJson(json) {
			bridge.load_milk_lead_json(json ?? undefined);
		},
		async connectGrinder(advertisedName, serviceUuids) {
			return bridge.connect_grinder(advertisedName, [...serviceUuids]);
		},
		async grinderSubscribed(maxPacket, nowMs) {
			return parseOutput(bridge.grinder_subscribed(maxPacket, nowMs));
		},
		async disconnectGrinder() {
			return parseOutput(bridge.disconnect_grinder());
		},
		async grinderFrameWritten(nowMs) {
			bridge.grinder_frame_written(nowMs);
		},
		async grinderUuids() {
			const raw = bridge.grinder_uuids();
			return raw === undefined ? undefined : (JSON.parse(raw) as GrinderUuids);
		},
		async grinderCapabilities() {
			const raw = bridge.grinder_capabilities();
			return raw === undefined ? undefined : (JSON.parse(raw) as GrinderCapabilities);
		},
		async setGrinderLink(grinderId) {
			return parseOutput(bridge.set_grinder_link(grinderId ?? undefined));
		},
		async setGrinderFollowPaused(paused) {
			return parseOutput(bridge.set_grinder_follow_paused(paused));
		},
		async setGrinderApplyEnabled(enabled) {
			return parseOutput(bridge.set_grinder_apply_enabled(enabled));
		},
		async grinderApply(target) {
			return parseOutput(bridge.grinder_apply(JSON.stringify(target), performance.now()));
		},
		setBrewRecipe(recipeId, grinderModel) {
			bridge.set_brew_recipe(recipeId ?? undefined, grinderModel ?? undefined);
		},
		async grinderPickRecipe(pick) {
			return parseOutput(bridge.grinder_pick_recipe(JSON.stringify(pick), performance.now()));
		},
		async grinderApplyUndo() {
			return parseOutput(bridge.grinder_apply_undo(performance.now()));
		},
		async grinderWriteWithheld() {
			return parseOutput(bridge.grinder_write_withheld());
		},
		grinderLiveSettings() {
			const raw = bridge.grinder_live_settings();
			return raw === undefined ? null : (JSON.parse(raw) as GrinderSyncSettings);
		},
		followedGrinderId() {
			return bridge.followed_grinder_id() ?? null;
		},
		steamSteamingElapsedMs(nowMs) {
			return bridge.steam_steaming_elapsed_ms(nowMs) ?? null;
		},
		releaseShotGrind(shotId) {
			bridge.release_shot_grind(shotId);
		},
		claimShotGrind(shotId) {
			bridge.claim_shot_grind(shotId);
		},
		async setDesiredProfile(profile, nowMs) {
			const sync = JSON.parse(
				bridge.set_desired_profile(
					profile == null ? undefined : JSON.stringify(profile),
					nowMs
				)
			) as ProfileSyncOutput;
			return { output: sync.output, status: sync.status };
		},
		async startShot(profile, nowMs, tappedHere, picked) {
			return JSON.parse(bridge.start_shot(JSON.stringify(profile), nowMs, tappedHere, picked == null ? undefined : JSON.stringify(picked))) as StartShotResult;
		},
		async setCupValue(field, value, nowMs, wallMs) {
			return JSON.parse(
				bridge.set_cup_value(field, value ?? undefined, nowMs, wallMs)
			) as CoreOutput;
		},
		async setBrewDose(dose, nowMs, wallMs) {
			try {
				return JSON.parse(bridge.set_brew_dose(JSON.stringify(dose), nowMs, wallMs)) as CoreOutput;
			} catch (e) {
				// The core's refusal is its text; anything else is a failure.
				if (typeof e !== 'string') throw e;
				return { events: [], commands: [], refused: e };
			}
		},
		async setRecipeShot(set, nowMs, wallMs) {
			try {
				return JSON.parse(bridge.set_recipe_shot(JSON.stringify(set), nowMs, wallMs)) as CoreOutput;
			} catch (e) {
				if (typeof e !== 'string') throw e;
				return { events: [], commands: [], refused: e };
			}
		},
		cupChangeRefusal() {
			return bridge.cup_change_refusal() ?? null;
		},
		cupUndoRefusal(nowMs) {
			return JSON.parse(bridge.cup_undo_refusal_json(nowMs)) as CupUndoRefusal | null;
		},
		cupIsRecipes() {
			return bridge.cup_is_recipes();
		},
		async recipeEditorOpened(nowMs) {
			return JSON.parse(bridge.recipe_editor_opened(nowMs)) as CoreOutput;
		},
		async resetCup(nowMs) {
			return JSON.parse(bridge.reset_cup(nowMs)) as CoreOutput;
		},
		async setCupYieldMode(mode, defaults, nowMs, wallMs) {
			return JSON.parse(
				bridge.set_cup_yield_mode(mode, JSON.stringify(defaults), nowMs, wallMs)
			) as CoreOutput;
		},
		async undoCupEnd(nowMs) {
			return JSON.parse(bridge.undo_cup_end(nowMs)) as CoreOutput;
		},
		async cupSaved(saved, nowMs) {
			return JSON.parse(
				bridge.cup_saved(saved == null ? undefined : JSON.stringify(saved), nowMs)
			) as CoreOutput;
		},
		async cupJson() {
			return bridge.cup_json();
		},
		async loadCupJson(json, nowMs) {
			return JSON.parse(bridge.load_cup_json(json ?? undefined, nowMs)) as CoreOutput;
		},
		async resolvedCup(defaults) {
			return JSON.parse(bridge.resolved_cup_json(JSON.stringify(defaults))) as ResolvedCup;
		},
		async cupView(request) {
			return JSON.parse(bridge.cup_view(JSON.stringify(request))) as CupView;
		},
		async setStartSettings(preFlush, requireScale, steamPurge) {
			bridge.set_start_settings(preFlush, requireScale, steamPurge);
		},
		async profileSyncStatus() {
			return JSON.parse(bridge.profile_sync_status()) as ProfileSyncStatus;
		},
		async cancelProfileUpload() {
			return parseOutput(bridge.cancel_profile_upload());
		},
		async profileWriteFailed(nowMs, uploadId) {
			return parseOutput(bridge.profile_write_failed(nowMs, uploadId));
		},
		async profileUploadInProgress() {
			return bridge.profile_upload_in_progress();
		},
		async activeProfileName() {
			const t = bridge.active_profile_title();
			return t === undefined ? null : t;
		},
		async setLineFrequencyOverride(hz) {
			bridge.set_line_frequency_override(hz);
		},
		async lineFrequencyHz() {
			const hz = bridge.line_frequency_hz();
			return hz === undefined ? null : hz;
		},
		async importLegacyTclShot(content) {
			return JSON.parse(bridge.import_legacy_tcl_shot(content)) as RustStoredShot;
		},
		async importV2JsonShot(content) {
			return JSON.parse(bridge.import_v2_json_shot(content)) as RustStoredShot;
		},
		async queryScaleSettings() {
			return parseOutput(bridge.query_scale_settings());
		},
		async readMmr(register) {
			return parseOutput(bridge.read_mmr(toWasmMmrReg(register)));
		},
		async readCalibration(sensor, factory = false) {
			const wasmSensor = toWasmCalSensor(sensor);
			return parseOutput(
				factory
					? bridge.read_factory_calibration(wasmSensor)
					: bridge.read_calibration(wasmSensor)
			);
		},
		async writeCalibration(sensor, reported, measured) {
			return parseOutput(
				bridge.write_calibration(toWasmCalSensor(sensor), reported, measured)
			);
		},
		async resetCalibrationToFactory(sensor) {
			return parseOutput(bridge.reset_calibration_to_factory(toWasmCalSensor(sensor)));
		},
		async tareScale() {
			return parseOutput(bridge.tare_scale());
		},
		async startTimer() {
			return parseOutput(bridge.start_timer());
		},
		async stopTimer() {
			return parseOutput(bridge.stop_timer());
		},
		async resetTimer() {
			return parseOutput(bridge.reset_timer());
		},
		async enableScaleLcd(unit: ShellWeightUnit) {
			return parseOutput(bridge.enable_scale_lcd(weightUnitToWire(unit)));
		},
		async disableScaleLcd() {
			return parseOutput(bridge.disable_scale_lcd());
		},
		async scaleHeartbeat() {
			return parseOutput(bridge.scale_heartbeat());
		},
		async powerOffScale() {
			// The bridge throws a string on unsupported-hardware; surface it
			// as a JS Error so callers can `try/catch` it normally and pull
			// the user-facing reason out of `error.message`.
			return parseOutput(bridge.power_off_scale());
		},
		async setWeightUnitPref(unit: ShellWeightUnit) {
			bridge.set_weight_unit_pref(weightUnitToWire(unit));
		},
		async setWaterWarnMl(warnMl) {
			bridge.set_water_warn_ml(warnMl);
		},
		async applyCommonSettings(settingsJson) {
			bridge.applyCommonSettings(settingsJson);
		},
		async setActiveProfile(profileJson) {
			bridge.setActiveProfile(profileJson);
		},
		async setAutoTare(enabled) {
			bridge.set_auto_tare(enabled);
		},
		async setStopOnWeight(enabled) {
			bridge.set_stop_on_weight(enabled);
		},
		async setWeightTargetDisabled(disabled) {
			bridge.set_weight_target_disabled(disabled);
		},
		async stopTargetsProjection() {
			return JSON.parse(bridge.stop_targets_projection());
		},
		async setVolumeStopWithScale(enabled) {
			bridge.set_volume_stop_with_scale(enabled);
		},
		async setFlowEstimateStop(enabled) {
			bridge.set_flow_estimate_stop(enabled);
		},
		async setWaterFollow(on) {
			bridge.set_water_follow(on);
		},
		waterFollowSettingJson: () => bridge.water_follow_setting_json(),
		async sawModelJson() {
			return bridge.saw_model_json();
		},
		async loadSawModelJson(json) {
			return JSON.parse(bridge.load_saw_model_json(json)) as SawModelLoad;
		},
		async flowCalibrationJson() {
			return bridge.flow_calibration_json();
		},
		async loadFlowCalibrationJson(json) {
			return JSON.parse(bridge.load_flow_calibration_json(json)) as SawModelLoad;
		},
		async mergeFlowCalibrationJson(json) {
			return bridge.merge_flow_calibration_json(json);
		},
		async warmupModelJson() {
			return bridge.warmup_model_json();
		},
		async loadWarmupModelJson(json) {
			bridge.load_warmup_model_json(json);
		},
		async analyzeShotQuality(input) {
			// The bridge returns `Result<String, String>`; wasm-bindgen
			// surfaces the `Err` as a throw, which rejects this promise —
			// callers treat a rejection as "no report".
			return JSON.parse(
				bridge.analyze_shot_quality(JSON.stringify(input))
			) as ShotQualityReport;
		},
		async analyzeStoredShotQuality(shot) {
			// End-to-end: the CORE builds the analysis input from the
			// persisted shot (real per-sample frame markers) and runs the
			// cascade — the shell-side mapper is gone (review #39). The
			// bridge returns the string "null" for too-few-samples.
			const raw = bridge.analyzeStoredShotQuality(JSON.stringify(shot));
			return JSON.parse(raw) as ShotQualityReport | null;
		},
		async storedShotSteps(shot, units) {
			return JSON.parse(bridge.storedShotSteps(JSON.stringify(shot), JSON.stringify(units))) as ShotStep[];
		},
		runningShotSteps(units) {
			return JSON.parse(bridge.runningShotSteps(JSON.stringify(units))) as ShotStep[];
		},
		nextShotPair() {
			const pair = bridge.next_shot_pair();
			return pair === 'null' ? null : pair;
		},
		setShotsBehind(pair, shots) {
			bridge.set_shots_behind(pair, JSON.stringify(shots));
		},
		shotsBehindChanged(change) {
			return bridge.shots_behind_changed(change && JSON.stringify(change));
		},
		graphBehind(setting, shotShown) {
			return JSON.parse(bridge.graph_behind(setting, shotShown)) as BehindShot | null;
		},
		async resetScalePeaks() {
			bridge.reset_scale_peaks();
		},
		async enableSteamEcoMode(enabled) {
			return parseOutput(bridge.enable_steam_eco_mode(enabled, performance.now()));
		},
		async setMaxShotDuration(seconds) {
			bridge.set_max_shot_duration(seconds);
		},
		async scaleBeep() {
			return parseOutput(bridge.scale_beep());
		},
		async setScaleUnitGrams() {
			return parseOutput(bridge.set_scale_unit_grams());
		},
		async toggleScaleUnit() {
			return parseOutput(bridge.toggle_scale_unit());
		},
		async setScaleOffOnSleep(role, enabled) {
			bridge.set_scale_off_on_sleep(role, enabled);
		},
		async setScaleVolume(level, role = ScaleRole.Cup) {
			return parseOutput(bridge.set_scale_volume_for(role, level));
		},
		async setScaleStandby(minutes, role = ScaleRole.Cup) {
			return parseOutput(bridge.set_scale_standby_for(role, minutes));
		},
		async setScaleFlowSmoothing(enabled) {
			return parseOutput(bridge.set_scale_flow_smoothing(enabled));
		},
		async setScaleAntiMistouch(enabled, role = ScaleRole.Cup) {
			return parseOutput(bridge.set_scale_anti_mistouch_for(role, enabled));
		},
		async setScaleMode(modeId, role = ScaleRole.Cup) {
			return parseOutput(bridge.set_scale_mode_for(role, modeId));
		},
		async setScaleAutoStop(modeId) {
			return parseOutput(bridge.set_scale_auto_stop(modeId));
		},
		async setScaleAutoStopFor(targetId, modeId) {
			return parseOutput(bridge.set_scale_auto_stop_for(targetId, modeId));
		},
		async setScalePowerOn(id, role = ScaleRole.Cup) {
			return parseOutput(bridge.set_scale_power_on_for(role, id));
		},
		async setScaleModeOffered(id, offered, role = ScaleRole.Cup) {
			return parseOutput(bridge.set_scale_mode_offered_for(role, id, offered));
		},
		async setRefillThreshold(thresholdMm) {
			return parseOutput(bridge.set_refill_threshold(thresholdMm));
		},
		async writeMmr(register, value, byteLen) {
			return parseOutput(bridge.write_mmr(toWasmMmrReg(register), value, byteLen));
		},
		async setFanThreshold(celsius) {
			return parseOutput(bridge.set_fan_threshold(celsius));
		},
		async setTankThreshold(celsius) {
			return parseOutput(bridge.set_tank_threshold(celsius));
		},
		async setSteamHotwaterTargets(t) {
			return parseOutput(bridge.set_steam_hotwater_targets(JSON.stringify(t)));
		},
		async hotWaterTarget() {
			return JSON.parse(bridge.hot_water_target_json()) as HotWaterTarget | null;
		},
		async setSteamFlow(mlPerS) {
			return parseOutput(bridge.set_steam_flow(mlPerS));
		},
		async setSteamHighflowStart(seconds) {
			return parseOutput(bridge.set_steam_highflow_start(seconds));
		},
		async setHotWaterFlowRate(mlPerS) {
			return parseOutput(bridge.set_hot_water_flow_rate(mlPerS));
		},
		async setFlushFlowRate(mlPerS) {
			return parseOutput(bridge.set_flush_flow_rate(mlPerS));
		},
		async setFlushTemp(celsius) {
			return parseOutput(bridge.set_flush_temp(celsius));
		},
		async setFlushTimeout(ms) {
			return parseOutput(bridge.set_flush_timeout(ms));
		},
		async setUsbChargerOn(enabled) {
			return parseOutput(bridge.set_usb_charger_on(enabled));
		},
		async requestMachineState(state) {
			// The wasm bridge takes a narrower `MachineRequest` enum (only
			// the eight states the host can ask for) rather than the full
			// `MachineState`. Map by name; unknown / non-requestable values
			// fall through to NoRequest (a no-op the firmware accepts).
			const map: Partial<Record<string, (typeof wasm.MachineRequest)[keyof typeof wasm.MachineRequest]>> = {
				Sleep: wasm.MachineRequest.Sleep,
				Idle: wasm.MachineRequest.Idle,
				Espresso: wasm.MachineRequest.Espresso,
				Steam: wasm.MachineRequest.Steam,
				HotWater: wasm.MachineRequest.HotWater,
				// `Flush` in the wasm enum is the firmware's HotWaterRinse
				// state (group-flush mode). Callers pass the public
				// MachineState string `'HotWaterRinse'`; the bridge does the
				// rename. See core/de1-wasm/src/lib.rs:214.
				HotWaterRinse: wasm.MachineRequest.Flush,
				Descale: wasm.MachineRequest.Descale,
				Clean: wasm.MachineRequest.Clean,
				// Five additional state requests the wasm bridge already
				// supports but the facade didn't expose by name. Added to
				// match legacy de1app + reaprime's full requestable set.
				// ShortCal / SelfTest are diagnostic
				// states — gate them behind an explicit user action.
				SkipToNext: wasm.MachineRequest.SkipToNext,
				SteamRinse: wasm.MachineRequest.SteamRinse,
				AirPurge: wasm.MachineRequest.AirPurge,
				SchedIdle: wasm.MachineRequest.SchedIdle,
				ShortCal: wasm.MachineRequest.ShortCal,
				SelfTest: wasm.MachineRequest.SelfTest
			};
			const req = map[state];
			if (req === undefined) {
				throw new Error(`Machine state ${state} is not requestable from the host`);
			}
			return parseOutput(bridge.request_machine_state(req));
		},
		async requestWake() {
			return JSON.parse(bridge.request_wake()) as HeadlessAnswer;
		},
		acceptRequest(token, nowMs, latestState, behind) {
			return bridge.accept_request(token, nowMs, latestState ?? undefined, behind);
		},
		async headlessWake(nowMs, unattended) {
			return JSON.parse(bridge.headless_wake(nowMs, unattended)) as HeadlessAnswer;
		},
		async headlessSleep(nowMs) {
			return JSON.parse(bridge.headless_sleep(nowMs)) as HeadlessAnswer;
		},
		async cancelPower(intent) {
			bridge.cancel_power(intent);
		},
		async cancelMaintenance() {
			return parseOutput(bridge.cancel_maintenance());
		},
		async connectSweep(settings, nowMs) {
			return parseOutput(bridge.connect_sweep(JSON.stringify(settings), nowMs));
		},
		async usbChargerTick(mode, batteryPercent) {
			const pct =
				batteryPercent === null || !Number.isFinite(batteryPercent)
					? undefined
					: Math.max(0, Math.min(100, Math.round(batteryPercent)));
			return parseOutput(bridge.usb_charger_tick(mode, pct));
		},
		async idleSleep(input, nowMs) {
			return parseOutput(bridge.idle_sleep(JSON.stringify(input), nowMs));
		},
		async setDe1LinkId(id) {
			bridge.set_de1_link_id(id);
		},
		async setMachineSchedule(schedule, localMs) {
			return parseOutput(bridge.set_machine_schedule(JSON.stringify(schedule), localMs));
		},
		async presenceTick(localMs, utcMs, nowMs, idleNowMs) {
			return parseOutput(bridge.presence_tick(localMs, utcMs, nowMs, idleNowMs));
		},
		async onMmrWriteResult(data, ok) {
			return parseOutput(bridge.on_mmr_write_result(data, ok));
		},
		async shotSettingsWriteResult(token, delivered) {
			return parseOutput(bridge.shot_settings_write_result(token, delivered));
		},
		async shotSettingsWriteUnknown(token) {
			return parseOutput(bridge.shot_settings_write_unknown(token));
		},
		async setSteamTime(seconds) {
			return parseOutput(bridge.set_steam_time(seconds));
		},
		async setSteamFromMilk(enabled) {
			return parseOutput(bridge.set_steam_from_milk(enabled));
		},
		async setSteamLearnFromStops(enabled) {
			bridge.set_steam_learn_from_stops(enabled);
		},
		async steamFromMilkView() {
			return JSON.parse(bridge.steam_from_milk_view_json()) as SteamMilkView;
		},
		async steamStopSooner() {
			return parseOutput(bridge.steam_stop_sooner());
		},
		async steamTopUp() {
			return parseOutput(bridge.steam_top_up());
		},
		async setSteamCalibrating(open) {
			return parseOutput(bridge.set_steam_calibrating(open));
		},
		async steamCalibrationPreview(point, milkG) {
			return bridge.steam_calibration_preview(JSON.stringify(point), milkG) ?? null;
		},
		async steamStepPreview(stepJson) {
			const time = bridge.steam_step_preview(stepJson);
			return time ? (JSON.parse(time) as SteamStepTime) : null;
		},
		async steamCalibrationJson() {
			return bridge.steam_calibration_json();
		},
		async loadSteamCalibrationJson(json) {
			return parseOutput(bridge.load_steam_calibration_json(json));
		},
		async steamCalibrationPoints() {
			return JSON.parse(bridge.steam_calibration_points_json()) as SteamCalibration;
		},
		async steamCalibrationSummary(milkG) {
			return JSON.parse(bridge.steam_calibration_summary_json(milkG)) as SteamCalibrationSummary;
		},
		async addSteamCalibrationPoint(point) {
			return parseOutput(bridge.add_steam_calibration_point(JSON.stringify(point)));
		},
		async removeSteamCalibrationPoint(atMs) {
			return parseOutput(bridge.remove_steam_calibration_point(BigInt(atMs)));
		},
		async setUserPresent(present) {
			return parseOutput(bridge.set_user_present(present));
		},
		async setFeatureFlags(flags) {
			return parseOutput(bridge.set_feature_flags(flags));
		},
		async setRefillKitPresent(state) {
			return parseOutput(bridge.set_refill_kit_present(state));
		},
		async setHeaterVoltage(volts) {
			// wasm-bindgen surfaces `Result<String, String>::Err` as a thrown
			// `Error` whose `message` is the AppError display string. The
			// shell pre-validates via `MainsConfirmModal`; this throw is
			// the last-line guard and the caller should surface it as a
			// toast / banner.
			return parseOutput(bridge.set_heater_voltage(volts));
		},
		async resetMachineDefaults() {
			// Bridge returns `Result<String, String>`; today infallible but
			// shaped for forward symmetry with `setHeaterVoltage`.
			return parseOutput(bridge.reset_machine_defaults());
		},
		async setCupWarmerTemp(celsius) {
			return parseOutput(bridge.set_cup_warmer_temperature(celsius));
		},
		async setCalibrationFlowMultiplier(multiplier) {
			return parseOutput(bridge.set_calibration_flow_multiplier(multiplier));
		},
		async flowCalView() {
			return JSON.parse(bridge.flow_cal_view_json()) as FlowCalView;
		},
		async flowCalSetSwitch(on, nowMs) {
			return parseOutput(bridge.flow_cal_set_switch(on, nowMs));
		},
		async flowCalSetFixed(profileId, multiplier, nowMs) {
			return parseOutput(bridge.flow_cal_set_fixed(profileId, multiplier ?? undefined, nowMs));
		},
		async flowCalSetMachineDefault(multiplier, nowMs) {
			return parseOutput(bridge.flow_cal_set_machine_default(multiplier, nowMs));
		},
		async flowCalRelearn(profileId, nowMs) {
			return parseOutput(bridge.flow_cal_relearn(profileId, nowMs));
		},
		async flowCalUndo(profileId, nowMs) {
			return parseOutput(bridge.flow_cal_undo(profileId ?? undefined, nowMs));
		},
		async flowCalResolveAttention(keep, nowMs) {
			return parseOutput(bridge.flow_cal_resolve_attention(keep, nowMs));
		},
		async flowCalDismissSuggestion(profileId) {
			return parseOutput(bridge.flow_cal_dismiss_suggestion(profileId));
		},
		async flowCalTryAgain() {
			return parseOutput(bridge.flow_cal_try_again());
		},
		async flowCalShotLine(shotId, profileId) {
			const line = JSON.parse(bridge.flow_cal_shot_line_json(shotId, profileId ?? undefined)) as FlowCalShotLine;
			return line.suffix;
		},
		async retentionView() {
			return JSON.parse(bridge.retention_view_json()) as RetentionView;
		},
		async retentionUseDefaults() {
			return parseOutput(bridge.retention_use_defaults());
		},
		async retentionLearnAgain() {
			return parseOutput(bridge.retention_learn_again());
		},
		async retentionShotSuffix(estimateModelShots) {
			return bridge.retention_shot_suffix(estimateModelShots ?? undefined);
		},
		async setPhase1FlowRate(mlPerS) {
			return parseOutput(bridge.set_phase_1_flow_rate(mlPerS));
		},
		async setPhase2FlowRate(mlPerS) {
			return parseOutput(bridge.set_phase_2_flow_rate(mlPerS));
		},
		async setHotWaterIdleTemp(celsius) {
			return parseOutput(bridge.set_hot_water_idle_temp(celsius));
		},
		async setEspressoWarmupTimeout(seconds) {
			return parseOutput(bridge.set_espresso_warmup_timeout(seconds));
		},
		async setSteamTwoTapStop(value) {
			return parseOutput(bridge.set_steam_two_tap_stop(value));
		},
		async builtinProfiles() {
			return JSON.parse(bridge.builtin_profiles_json()) as Profile[];
		}
	};
}

export type { CoreOutput, ScaleCapabilities, ScaleUuids, FirmwareBuildReport } from './crema-core';
export type {
	GrinderCapabilities,
	GrinderInfo,
	GrinderReading,
	GrinderUuids,
	GrindSession
} from './crema-core';
export { FollowStatus, GrinderLinkDeadReason, GrinderState, ThermometerLinkDeadReason } from './crema-core';
export type { MilkProbeView, ThermometerUuids } from './crema-core';
export type { GrinderFollowView } from './crema-core';
export type { CupChanges, ProfileSyncStatus } from './crema-core';
export type {
	FirmwareArtifact,
	FirmwareImageCheck,
	FirmwareImageError,
	FlashAction,
	FlashBlocker,
	FlashFailure,
	FlashShellConditions,
	FlashStartError,
	FlashStatus,
	FlashStep
} from './crema-core';
export { FlashPhase, FirmwareChannel, FirmwareLabel } from './crema-core';
export type { Event, Command, ModeInfo, RangeCapability } from './crema-core';
export type { CalibrationRefusal } from './crema-core';
// Telemetry wire types — now typeshare-generated (review #01 F24); replaced the
// hand-written `RustShotSample` / `RustTimedSample`.
export type { TimedSample, ShotSample, WireShotBean } from './crema-core';
// Re-export the wire enums so consumers comparing snapshot fields don't have
// to deep-import from `./crema-core`. These are the discriminant strings
// produced by typeshare; values matter (consumers `===` them).
export { MachineState, SubState, ShotPhase } from './crema-core';
export { CoreStoppedError } from './stopped-guard';
export { CalCommand, CalTarget, MmrRegister } from './crema-core';
// Shot-quality analysis wire types — the argument / result shapes of the
// facade's `analyzeShotQuality` (see `de1_domain::shot_quality`).
export type {
	ShotQualityInput,
	ShotQualityReport,
	ShotStep,
	StepUnits,
	QualityLine,
	QualityBadges,
	PhaseMarker,
	SeriesPoint
} from './crema-core';
// History stat-strip + service-mode target wire types (review #41) — the
// argument / result shapes of the free wasm fns `historyStats` /
// `resolveModeTargets`.
export type { HistoryStats, ShotStatInput, ModeTargetInputs, ModeTargets } from './crema-core';
// Visualizer shot-PATCH input shape (review #42) — the argument of the free
// wasm fn `visualizerShotPatchJson`.
export type { ShotPatchInputs } from './crema-core';

/** Local wall-clock ms: Unix ms plus the zone's offset now (the schedule's clock). */
export function localNowMs(now: Date = new Date()): number {
	return now.getTime() - now.getTimezoneOffset() * 60_000;
}
