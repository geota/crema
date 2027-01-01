/**
 * `#lib/state/app` — the orchestrator: the web mirror of the Android shell's
 * `MainViewModel`. Ties the core, the BLE layer, and the runes state together
 * and exposes the actions the screen calls.
 *
 * It owns one {@link CremaCore}, one {@link De1Manager}, one {@link
 * ScaleManager}, and one {@link CremaUiState}. Every `CoreOutput` — from a DE1
 * notification, a scale notification, or a config action — funnels through
 * {@link applyCoreOutput}: events fold into the state, commands run. Scale
 * config actions are **optimistic** (the UI updates immediately) and the live
 * weight / `ff12` stream then confirms the scale's real value, exactly as the
 * Android shell does.
 *
 * Construct it once with {@link createCremaApp}; expose `app.state.current` to
 * the screen.
 */

import { untrack } from 'svelte';
import { askStoragePersist } from '#lib/history/storage-persist.svelte.js';
import { LostCommand } from '#lib/ble/lost-command.js';
import { StopLane } from '#lib/ble/stop-lane.js';
import { ScaleFlashPause } from '#lib/ble/scale-flash-pause.js';
import { refreshStopTargetsProjection, setHotWaterTarget } from './ui-state.svelte';
import {
	loadCore,
	localNowMs,
	type Command,
	type CoreOutput,
	type CremaCore
} from '#lib/core/index.js';
import { MilkProbeStatus, ScaleRole, type ScaleCapabilities } from '#lib/core/crema-core.js';
import type { GrinderApplyTarget, GrinderPreset, GrinderSyncSettings, PickOrigin, PickRequest, PickVerdict, QuickSaveRecipe, RecipeShotPreview, WaterFollowSetting, WaterPourView } from '#lib/core/crema-core.js';
import { ownedByBrew, setGrinderApplySink, type BrewPicks, type GrinderApplyOwner } from '#lib/grinder/apply.js';
import { RecipeApplyToast } from '#lib/grinder/recipe-apply-toast.js';
import { recipeGrinderPick } from '#lib/brew/recipe-doc.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import {
	DeviceRole,
	FollowStatus,
	ForgetKind,
	RunActionKind,
	RunPhase,
	StepGroup,
	MachineState,
	MmrRegister,
	ScaleRecovery,
	WeightChipShows,
	WriteTarget
} from '#lib/core/crema-core.js';
import type {
	BrewDefaults,
	BrewRecipe,
	ButtonMapEntry,
	ScaleTimerMode,
	CupChanges,
	CupUndoRefusal,
	CupField,
	CupGrindInput,
	CupView,
	ResolvedCup,
	RecipeRunView,
	RecipeFacts,
	RecipeStatus,
	HeadlessSource,
	RunAction,
	RunNow,
	YieldMode,
	GrindSession,
	MachineSchedule,
	MaintenanceFailure,
	ShotBean as CoreShotBean,
	ShotSelections,
	StartEnd,
	TimeToReadyView
} from '#lib/core/crema-core.js';
import { grindView } from '#lib/brew/grind-view.js';
import { getBrewGrind } from '#lib/brew/grind-session.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { playBrewCue, type BrewCueKind, type StepCueKind } from '#lib/brew/cues.js';
import {
	De1Manager,
	EMPTY_DE1_DIAGNOSTICS,
	ScaleManager,
	compactLine,
	reconnectTimelines,
	type ReconnectTrigger
} from '#lib/ble/index.js';
import { getBeanStore, getBeanLibraryStore } from '#lib/bean/index.js';
import { getBeanLibraryStoreForRecovery, runGrinderMigration } from '#lib/bean/store.svelte.js';
import { promptBagEmpty, setBagPromptMachine } from '#lib/bean/bag-empty-prompt.js';
import {
	getHistoryStore,
	snapshotFromBean,
	extractCremaExtras,
	type ShotBean as HistoryShotBean,
	type StoredShot
} from '#lib/history/index.js';
import { captureContext, commitShotCompletion, prepareOrdinaryShot, recipeShotPresenter, type ShotCompletedEvent, type ShotCompletionContext } from '#lib/history/shot-persistence.js';
import { RecipeCaptureCoordinator, type RecipeHandInput, type RecipeHandResult, type RecipeRefusal, type StartProfiles, type SteamSetTo } from '#lib/history/recipe-capture.js';
import { recipeChangesHeld, requireLocalRecipeWriterAdmission } from '#lib/history-db/recipe-capture.js';
import { withinHistoryWait } from './app-boot.svelte.js';
import { RecipesNotOpen } from './boot-admission.js';
import { runWeighsOn } from '#lib/brew/recipe-scale.js';
import { bootHistoryDb, stage2Of } from '#lib/history-db/start.js';
import type { HistoryBags } from '#lib/history/history-bags.js';
import { isCremaJsonl, shotsFromCremaJsonl } from '#lib/history/crema-jsonl.js';
import {
	getProfileStore,
	effectiveCremaProfile,
	preinfusionSeconds,
	toCoreProfile,
	type CremaProfile
} from '#lib/profiles/index.js';
import { readJson, writeJson } from '#lib/utils/storage.js';
import type { ProfileSyncStatus } from '#lib/core/index.js';
import { isSerialStolen } from '#lib/decent/stolen-serials.js';
import { reseedSawModelAfterReset, saveSawModel, seedSawModel } from './saw-model-store';
import { saveWarmupModel, seedWarmupModel } from './warmup-model-store';
import { saveMilkLead, seedMilkLead } from './milk-lead-store';
import { saveCup, seedCup } from './cup-store';
import { becameReady, playReadyChime, readyTitle } from '#lib/brew/time-to-ready.js';
import {
	reseedFlowCalibrationAfterReset,
	saveFlowCalibration,
	seedFlowCalibration
} from './flow-calibration-store';
import { getSettingsStore, settingsToCommon } from '#lib/settings/index.js';
import { accessoryShotHoldMaxMs, cupClearedLineJson, lostRequestName } from '#lib/wasm/de1_wasm.js';
import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
import { seedSteamCalibration } from '#lib/steam/calibration-store.js';
import { dismissToast, toast } from '#lib/components/shared/toast.svelte.js';
import { isAppStartedFlow } from './start-policy';
import { forgetDeviceText } from '#lib/ble/device-copy.js';
import { confirmText } from '#lib/components/shared/confirm-copy.js';
import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
import { CoreRecoveryWatch } from '#lib/core/recovery-watch.js';
import { BehindFeed } from '#lib/history/behind.svelte.js';
import { runArmedOrLive, runLive, shotProfiles } from '#lib/brew/recipe-run.svelte.js';
import { CoreResetNotice } from '#lib/core/reset-notice.js';
import { canReloadNow, reloadDeferredLine, reloadInputsOf } from '#lib/pwa/update-gate.js';
import { getMaintenanceStore } from '#lib/maintenance/index.js';
import { parseCaptureFile } from '#lib/replay/index.js';
import { describeError } from '#lib/utils/error.js';
import { goto } from '$app/navigation';
import { devicesHref } from '#lib/components/grinders/devices-link.js';
import { getScaleButtonFeedback, type ButtonActionEvent } from '#lib/scale/button-feedback.svelte.js';
import { Effect, Fiber } from 'effect';
import type { AppRuntime } from '#lib/effect/runtime.js';
import { runtimePromise } from '#lib/effect/bridge.js';
import { UploadQueue } from '#lib/services/upload-queue.js';
import { Webhooks } from '#lib/services/webhooks.js';
import { getMqttRuntime } from '#lib/mqtt/runtime.svelte.js';
import { mqttLink } from '#lib/mqtt/link-constants.js';
import { profileWriteAck } from '#lib/services/profile-sync.js';
import { CalibrationRefusedError, calibrationRefusalIn } from '#lib/calibration/refusal.js';
import { replayCaptureProgram } from '#lib/services/replay.js';
import {
	CremaUiState,
	DEFAULT_SCALE_STANDBY,
	DEFAULT_SCALE_VOLUME,
	EMPTY_DE1_CALIBRATION,
	getCremaUiState,
	defaultRefillPointMm,
	isMaintenanceTerminal,
	maintenanceFailedMessage,
	waterTankPercent,
	type UiSnapshot
} from './ui-state.svelte';
import { holdAccessories, releaseAccessories } from '#lib/ble/connect-gate.js';
import { getActiveShotStore, type ActiveShotData } from './active-shot.svelte';
import { ConnectSweepRunner, readBatteryPercent } from './connect-sweep';
import { IdleSleepRunner } from './idle-sleep';
import { CoreTicker } from './core-ticker';
import { stepCapRefusal } from '#lib/profiles/step-cap.js';
import { WakeTimer } from './wake-timer';
import {
	REQUEST_HELD_TEXT,
	machineRequestDropText,
	machineRequestRefusalText
} from './machine-requests';
import {
	ProfileWriteGenerations,
	UNNAMED_PROFILE_BATCH_LOG,
	isProfileWriteTarget,
	startedUploadId,
	type ProfileWriteBatch,
	type ProfileWriteOutcome
} from '#lib/services/profile-write-generations.js';
import { FirmwareUpdateController } from '#lib/firmware/firmware-update.svelte.js';
import { readPowerOk } from '#lib/firmware/power.js';
import {
	getMachineBusy,
	machineInEspresso,
	shotAbandoned,
	shotFinished,
	shotLinkDown,
	shotStarted
} from '#lib/restore/tab-safety.js';
import { setFirmwareUnloadGuard } from '#lib/shell/wake-lock.js';
import { getScreensaver } from '#lib/saver/saver.svelte.js';
import type { FlashShellConditions } from '#lib/core/index.js';
import {
	DEVICE_KINDS,
	LaunchReconnect,
	SCALE_LAUNCH_RETRY_MS,
	forgetDevice,
	hasRememberedDevice,
	readLastDevices,
	rememberDevice,
	supportsLaunchReconnect,
	type DeviceKind
} from '#lib/ble/launch-reconnect.js';
import { scaleRequiredNotice } from '#lib/ble/device-copy.js';
import { installIosBridge, isBridgedBluetooth } from '#lib/ble/ios-bridge.js';
import { watchBluetoothAvailability } from '#lib/ble/availability.js';
import { connectBlocker } from '#lib/ble/connect-blocker.js';
import { readImportText } from '#lib/utils/import-limits.js';
import { GrinderManager } from '#lib/ble/grinder.js';
import { ThermometerManager } from '#lib/ble/thermometer.js';
import { getGrinderFollow } from '#lib/grinder/follow.svelte.js';
import { formatGrind, isLiveGrinder } from '#lib/bean/grinder.js';
import { selectGrinder } from '#lib/bean/activate.js';
import { getGrinderLinkStore, resolveGrinderLink } from '#lib/grinder/connected-link.svelte.js';
import {
	NO_DOSE_SCALE,
	NO_DOSE_SCALE_SETTINGS,
	type DoseScaleSettings,
	NO_VESSEL,
	NO_GRINDER,
	type ConnectedGrinderView,
	type ThermometerView,
	type DoseScaleView
} from './ui-state.svelte';

/** `navigator.bluetooth` as it is now (the iOS bridge may install it late). */
function currentBluetooth(): Bluetooth | undefined {
	return typeof navigator !== 'undefined' ? navigator.bluetooth : undefined;
}

/**
 * Toast and return true when a Connect can't open the chooser here (no Web
 * Bluetooth, the iOS Home Screen app, Bluetooth off) — otherwise the chooser
 * would just fail. Synchronous: it runs inside the click's user activation.
 */
function refuseConnect(): boolean {
	const blocked = connectBlocker();
	if (blocked === null) return false;
	const href = blocked.openInSafari;
	if (href !== undefined) {
		toast.action(blocked.message, 'Open in Safari', () => {
			window.location.href = href;
		});
	} else {
		toast.error(blocked.message);
	}
	return true;
}

/**
 * Thrown by {@link CremaApp.startShot} when the user taps Coffee without an
 * active profile selected. The brew dashboard catches it and surfaces a
 * transient "Select a profile first" status card (`BrewStatusCard`); the DE1 is left untouched —
 * without an active profile there are no bytes to load and no shot to start.
 */
export class NoActiveProfileError extends Error {
	constructor(
		message: string = 'Select a profile first — Crema needs an active profile to upload and start a shot.'
	) {
		super(message);
		this.name = 'NoActiveProfileError';
	}
}

/**
 * Thrown by {@link CremaApp.startShot} when the lazy profile-sync upload
 * fails (or times out) before the Espresso state request goes out, or when
 * the profile has more steps than the DE1 runs. What the DE1 holds after a
 * failed upload is unknown (the core re-uploads at Idle), so the shot is
 * refused — the caller can offer "try again" via a banner.
 */
export class ProfileSyncFailedError extends Error {
	constructor(message: string) {
		super(message);
		this.name = 'ProfileSyncFailedError';
	}
}

/**
 * localStorage key for "Fill Brew's dose" (#666): device-local, beside the
 * remembered dose scale, so not in settings or backups.
 */
export const DOSE_FILL_KEY = 'crema.ble.doseScaleFill.v1';

/** localStorage key for "Tare a dosing cup" (#1526): device-local, as {@link DOSE_FILL_KEY}. */
export const DOSE_CUP_TARE_KEY = 'crema.ble.doseCupTare.v1';

/** localStorage key for "Avoid Auto when dosing": device-local, as {@link DOSE_FILL_KEY}. */
export const DOSE_AVOID_AUTO_KEY = 'crema.ble.doseAvoidAuto.v1';

/** "the scale’s volume", or the dose scale's, for a refusal's words. */
function scaleSettingName(role: ScaleRole, what: string): string {
	return role === ScaleRole.Dose ? `the dose scale’s ${what}` : `the scale’s ${what}`;
}

/** Whether a link state means the device is wanted: up, or on its way (back) up. */
function linkWanted(state: string): boolean {
	return (
		state === 'connecting' || state === 'subscribing' || state === 'ready' || state === 'reconnecting'
	);
}

/**
 * Thrown by {@link CremaApp.startShot} when the "Require scale to start"
 * setting is on, this shot resolves a weight target, and no scale is
 * connected (issue #29 — the de1app
 * `start_espresso_only_if_scale_connected` / reaprime `blockOnNoScale`
 * pattern). The DE1 is left untouched; the dashboard surfaces the message
 * as a banner and the accompanying toast offers a one-tap Connect.
 */
export class ScaleRequiredError extends Error {
	constructor(
		message: string = 'Shot not started — no scale connected, and "Require scale to start" is on.'
	) {
		super(message);
		this.name = 'ScaleRequiredError';
	}
}

/**
 * The "cleared DE1 readout" snapshot patch — every DE1-derived field returned
 * to its pre-connect blank. Applied on connect, on disconnect and at the start
 * of a capture replay, so a stale machine readout never bleeds across a
 * reconnect or into a replay. One constant, so the three call sites cannot
 * drift apart (and so a field added to the read-paths is cleared everywhere
 * the moment it is added here).
 */
const CLEARED_DE1_READOUT = {
	machineState: null,
	shotPhase: null,
	telemetry: null,
	latestTelemetry: null,
	shotTelemetry: [],
	shotInProgress: false,
	shotElapsed: 0,
	completedShot: null,
	de1Diagnostics: EMPTY_DE1_DIAGNOSTICS,
	// Read-paths added on the wire-read-paths branch — also reset, so a
	// reconnect does not show the previous machine's firmware / registers /
	// calibration / error, or a stale idle / last-shot timer.
	de1Firmware: null,
	de1MachineInfo: {},
	de1Calibration: EMPTY_DE1_CALIBRATION,
	machineError: null,
	idleSince: null
} as const satisfies Partial<UiSnapshot>;

/**
 * Battery percentage at or below which the one-per-connection "charge your
 * scale" warning fires (issue #29) — early enough to charge before a session,
 * late enough not to nag.
 */
const SCALE_LOW_BATTERY_PCT = 25;

/** The RequestedState byte for Sleep (`de1_protocol::requested_state`). */
const REQUESTED_SLEEP = 0;

/** StateInfo bytes a hub's wake goes out to: Sleep, GoingToSleep (`de1_protocol::MachineState`). */
const HUB_WAKE_FROM: ReadonlySet<number> = new Set([0, 1]);
/** StateInfo bytes a hub's sleep goes out from: Idle, SchedIdle (the MQTT parse's "idle"). */
const HUB_SLEEP_FROM: ReadonlySet<number> = new Set([2, 21]);

/**
 * A hub's power write (#828) on its way to the GATT queue: checked again at
 * the queue's head against the latest state the link reported and the
 * hub's authority, and its result handed back.
 */
interface HubWrite {
	readonly wake: boolean;
	/** Commands still on, the broker link still up, the same DE1. */
	readonly authorized: () => boolean;
	readonly settle: (written: boolean) => void;
}

/**
 * States a Sleep goes out from: resting (as the core's power fence admits
 * it) or already asleep.
 */
const SLEEP_FROM: ReadonlySet<string> = new Set([
	'Idle',
	'SchedIdle',
	'Refill',
	'Sleep',
	'GoingToSleep'
]);

/** The five Quick Sheet values a shot records as they were at its start. */
interface ShotStartBrewParams {
	yieldTarget: number;
	brewTemp: number;
	preinfuseTarget: number;
	stopOnWeight: boolean;
	autoTare: boolean;
}

/** A shot's bag snapshot in the core's shape (absent, not `null`, for a blank field). */
function toCoreShotBean(snap: HistoryShotBean): CoreShotBean {
	return {
		beanId: snap.beanId ?? undefined,
		name: snap.name,
		roasterName: snap.roasterName ?? undefined,
		roastedOn: snap.roastedOn ?? undefined,
		roastLevel: snap.roastLevel ?? undefined,
		tags: snap.tags,
		notes: snap.notes
	};
}


/**
 * The replay-specific helpers — `composeReplayStartMessage`,
 * `replayMetaToActiveShot`, `guessScaleAdvertisedName` — moved to
 * `#lib/services/replay` alongside the `replayCaptureProgram` they serve (T-28).
 */

/** Options for {@link CremaApp.replayCapture}. */
export interface ReplayCaptureOptions {
	/** Playback speed multiplier — `1` is real time. Defaults to `1`. */
	readonly speed?: number;
}

type OrderedCompletion = { event: ShotCompletedEvent; context: ShotCompletionContext; active: ActiveShotData | null };

/**
 * The orchestrator. One instance per app. The screen reads {@link state} and
 * calls the action methods; it never touches the core or the BLE layer.
 */
export class CremaApp {
	/** The reactive UI state — the screen renders `app.state.current`. */
	readonly state = getCremaUiState();

	/** The core's `Command::Stop` and `CancelStop` (issue #15 follow-up). */
	readonly #stopLane = new StopLane(
		(guard, outcomes) => this.de1.writeStop(guard, outcomes),
		(line) => this.state.log(line),
		(text) => toast.error(text, 15_000)
	);
	/** What the person asked for with an output, to be told if it is lost;
	 *  `null` for the machine state it requests. */
	readonly #asked = new WeakMap<CoreOutput, string | null>();
	/** Which profile writes may still go out and be acked (#2 N2). */
	readonly #profileWrites = new ProfileWriteGenerations();
	/** Bumped by each `Command::Stop`: a requested-state write queued before
	 * it never leaves the queue after it, so a Steam waiting behind an upload
	 * can't overtake the person's Stop on the urgent lane and start (X60). */
	#stopGeneration = 0;
	/** Bumped when the DE1 link goes: an idle-only packet queued on the old
	 * link never reaches the next one (#847). */
	#de1Link = 0;
	/** The 1 s core clock while the DE1 link is up or recovering (#2 N1). */
	private readonly ticker: CoreTicker;
	private readonly de1: De1Manager;
	private readonly scale: ScaleManager;
	/** The dose scale beside the grinder (#666): fills Brew's dose, never the shot. */
	private readonly doseScale: ScaleManager;
	/** The connected grinder (Devices → Grinder). */
	private readonly grinder: GrinderManager;
	/** The BLE milk thermometer (alpha, #854). */
	private readonly thermometer: ThermometerManager;
	/** Reconnect the last DE1 / scale on launch; a user action cancels its wait. */
	readonly #launch = new LaunchReconnect();
	/** The scale a firmware flash dropped, to bring back when it ends. */
	#scaleBeforeFlash: BluetoothDevice | null = null;
	#scaleFlashTeardown: Promise<void> = Promise.resolve();
	/** Scale Bluetooth stands down while a DE1 firmware flash runs (Decenza 270b89df). */
	readonly #scaleFlashPause = new ScaleFlashPause({
		scaleWanted: () => {
			const s = this.state.current.scaleState;
			return (
				s === 'connecting' ||
				s === 'subscribing' ||
				s === 'ready' ||
				s === 'reconnecting' ||
				this.#launch.isPending('scale')
			);
		},
		standDown: () => {
			this.#launch.cancel('scale');
			this.scale.heldForFirmwareFlash = true;
			const live = this.scale.bluetoothDevice();
			if (live === null) return;
			this.#scaleBeforeFlash = this.#isRememberedScale('scale', live.id) ? live : null;
			// Not a user disconnect: the scale stays remembered for the next launch.
			this.clearScaleHeartbeat();
			this.#clearScaleReadout();
			this.#scaleFlashTeardown = this.scale.disconnect().catch((e: unknown) => {
				this.state.log(`Scale: disconnect for the firmware update failed: ${describeError(e)}`);
			});
		},
		bringBack: () => {
			const device = this.#scaleBeforeFlash;
			this.#scaleBeforeFlash = null;
			const reconnect = this.#scaleFlashTeardown.then(() => this.#resumeScaleAfterFlash('scale', device));
			void reconnect.catch((e: unknown) => {
				this.state.log(`Scale: reconnect after the firmware update failed: ${describeError(e)}`);
			});
		},
		log: (line) => this.state.log(line)
	});
	/** The dose scale a firmware flash dropped, to bring back when it ends. */
	#doseScaleBeforeFlash: BluetoothDevice | null = null;
	#doseScaleFlashTeardown: Promise<void> = Promise.resolve();
	/** The dose scale stands down during a DE1 firmware flash too (as Android's). */
	readonly #doseScaleFlashPause = new ScaleFlashPause(
		{
			scaleWanted: () =>
				linkWanted(this.state.current.doseScale.state) || this.#launch.isPending('dose-scale'),
			standDown: () => {
				this.#launch.cancel('dose-scale');
				this.doseScale.heldForFirmwareFlash = true;
				const live = this.doseScale.bluetoothDevice();
				if (live === null) return;
				this.#doseScaleBeforeFlash = this.#isRememberedScale('dose-scale', live.id) ? live : null;
				// Not a user disconnect: the dose scale stays remembered.
				this.#clearDoseScaleHeartbeat();
				this.#doseScaleFlashTeardown = this.doseScale.disconnect().catch((e: unknown) => {
					this.state.log(`Dose scale: disconnect for the firmware update failed: ${describeError(e)}`);
				});
			},
			bringBack: () => {
				const device = this.#doseScaleBeforeFlash;
				this.#doseScaleBeforeFlash = null;
				const reconnect = this.#doseScaleFlashTeardown.then(() => this.#resumeScaleAfterFlash('dose-scale', device));
				void reconnect.catch((e: unknown) => {
					this.state.log(`Dose scale: reconnect after the firmware update failed: ${describeError(e)}`);
				});
			},
			log: (line) => this.state.log(line)
		},
		'Dose scale',
		true
	);
	/** The grinder a firmware flash dropped, to bring back when it ends. */
	#grinderBeforeFlash: BluetoothDevice | null = null;
	/** The grinder stands down during a DE1 firmware flash too (spec §2.6.8). */
	readonly #grinderFlashPause = new ScaleFlashPause(
		{
			scaleWanted: () => {
				const s = this.state.current.grinder.state;
				return (
					s === 'connecting' ||
					s === 'subscribing' ||
					s === 'ready' ||
					s === 'reconnecting' ||
					this.#launch.isPending('grinder')
				);
			},
			standDown: () => {
				this.#launch.cancel('grinder');
				this.grinder.heldForFirmwareFlash = true;
				const live = this.grinder.bluetoothDevice();
				if (live === null) return;
				this.#grinderBeforeFlash = live;
				// Not a user disconnect: the grinder stays remembered.
				void this.grinder.disconnect().catch((e: unknown) => {
					this.state.log(`Grinder: disconnect for the firmware update failed: ${describeError(e)}`);
				});
			},
			bringBack: () => {
				const device = this.#grinderBeforeFlash;
				this.#grinderBeforeFlash = null;
				const reconnect =
					device !== null
						? this.grinder.connectKnown(device)
						: this.reconnectLastOnLaunch(currentBluetooth(), 'grinder');
				void reconnect.catch((e: unknown) => {
					this.state.log(`Grinder: reconnect after the firmware update failed: ${describeError(e)}`);
				});
			},
			log: (line) => this.state.log(line)
		},
		'Grinder',
		true
	);
	/** The thermometer a firmware flash dropped, to bring back when it ends. */
	#thermometerBeforeFlash: BluetoothDevice | null = null;
	/** The milk thermometer stands down during a DE1 firmware flash too. */
	readonly #thermometerFlashPause = new ScaleFlashPause(
		{
			scaleWanted: () =>
				linkWanted(this.state.current.thermometer.state) || this.#launch.isPending('thermometer'),
			standDown: () => {
				this.#launch.cancel('thermometer');
				this.thermometer.heldForFirmwareFlash = true;
				const live = this.thermometer.bluetoothDevice();
				if (live === null) return;
				this.#thermometerBeforeFlash = live;
				// Not a user disconnect: it stays remembered.
				this.thermometer.disconnect();
			},
			bringBack: () => {
				const device = this.#thermometerBeforeFlash;
				this.#thermometerBeforeFlash = null;
				if (this.#disposed) return;
				const reconnect =
					device !== null
						? this.thermometer.connectKnown(device)
						: this.reconnectLastOnLaunch(currentBluetooth(), 'thermometer');
				void reconnect.catch((e: unknown) => {
					this.state.log(`Thermometer: reconnect after the firmware update failed: ${describeError(e)}`);
				});
			},
			log: (line) => this.state.log(line)
		},
		'Thermometer',
		true
	);
	/**
	 * Notices a core reset after a panic (batch 03's bridge recovery) and
	 * offers a reload: a fresh core has lost the shell's behaviour settings
	 * (stop on weight, auto-tare, targets) until the app reloads.
	 */
	readonly #coreRecovery: CoreRecoveryWatch;
	/** The earlier shot behind the graph. */
	readonly behind: BehindFeed;
	/** The engine-reset reload offer; the shell feeds it state changes. */
	readonly coreResetNotice: CoreResetNotice;

	/**
	 * Devices the app must not reconnect on its own this session: the user
	 * took one over with a Connect tap that has not reached ready yet
	 * (chooser dismissed, a non-DE1 picked, a failed connect), or with a
	 * Disconnect, or the grinder gave up (no data) or was refused (firmware
	 * too old). Tab-return / Bluetooth-on kicks must not silently reconnect
	 * the remembered device behind that; a connect that reaches ready clears
	 * it, and the next app launch starts fresh: a remembered device
	 * reconnects at launch even after a Disconnect (decision X11, as
	 * Android's in-memory `userInitiated`).
	 */
	readonly #userTookOver: Record<DeviceKind, boolean> = {
		de1: false,
		scale: false,
		'dose-scale': false,
		grinder: false,
		thermometer: false
	};

	/**
	 * The fiber running an in-progress capture replay, or `null` when none is
	 * running. {@link cancelReplay} interrupts it (T-28 — the old
	 * `AbortController`; `Effect.sleep` pacing is interrupted for free).
	 */
	private replayFiber: Fiber.Fiber<void> | null = null;

	/**
	 * Whether the low-battery toast has fired for the current scale
	 * connection (issue #29) — reset on disconnect so the next session
	 * warns again, but a single connection never nags twice.
	 */
	private scaleLowBatteryWarned = false;

	/**
	 * Whether the connected DE1's serial is on Decent's stolen-machine list
	 * (`#lib/decent/stolen-serials.js`) — drives a non-blocking one-line notice
	 * in Settings → Machine. Checked when the serial is read; cleared on
	 * disconnect. Never blocks anything.
	 */
	stolenSerial = $state(false);

	/**
	 * `performance.now()` of the most recent `ShotStarted` event, or `null`
	 * before the first / between shots. Used by `ShotCompleted` to slice the
	 * rolling BLE-capture buffer for the IndexedDB capture store.
	 */
	private shotStartedAtMs: number | null = null;

	// The core owns the profile sync (when to upload, what the DE1 holds) and
	// the shot start (sync → guard → pre-flush → Espresso, F16): `startShot`
	// waits for its `ShotStartEnded`.

	/**
	 * Active `setInterval` id for the scale-heartbeat loop, or `null` when
	 * no heartbeat-needing scale is connected. The Decent Scale's on-scale
	 * LCD sleeps after a few seconds of silence; the host fires
	 * `scaleHeartbeat` every ~2 s to keep it awake. The core is sans-IO
	 * — the clock lives here. Capability-gated via
	 * `ScaleCapabilities.heartbeat_interval_ms` (non-null = arm a clock
	 * at that cadence; the core owns both the device gate and the cadence).
	 */
	private scaleHeartbeatId: ReturnType<typeof setInterval> | null = null;

	/** The dose scale's keep-alive clock (its own cadence), or `null`. */
	#doseScaleHeartbeatId: ReturnType<typeof setInterval> | null = null;

	/** A single explicit scale operation across both roles. Auto reconnect stays independent. */
	scalePairing = $state<{ role: 'scale' | 'dose-scale'; stage: 'choosing' | 'connecting' | 'forgetting' } | null>(null);
	scaleAssignmentsVersion = $state(0);
	#selectionBaseline: { role: 'scale' | 'dose-scale'; id: string | null } | null = null;
	/** Bumped by each scale connect from the role controls and by its Cancel:
	 * a connect whose lookup answers after Cancel starts nothing and leaves a
	 * newer pairing alone. */
	#scalePairingToken = 0;

	get scaleAssignmentLocked(): boolean {
		const ui = this.state.current;
		return ui.shotStarting || isAppStartedFlow(ui.machineStateName) ||
			ui.shotPhase === 'Preinfusion' || ui.shotPhase === 'Pouring';
	}

	#selectionStarted = () => {
		if (this.scalePairing) this.scalePairing = { ...this.scalePairing, stage: 'connecting' };
	};

	/** The DE1 connect sweep + USB-charger minute check (`connect-sweep.ts`). */
	private readonly sweep: ConnectSweepRunner;

	/** The idle-sleep timer's feed ("Sleep after", `idle-sleep.ts`). */
	readonly idleSleep: IdleSleepRunner;

	/**
	 * Settings → Machine → "Update firmware…" (alpha): the flow's state and
	 * the driver that performs the core's firmware-flash actions over the
	 * DE1 link. See `#lib/firmware/firmware-update.svelte.js`.
	 */
	readonly firmware: FirmwareUpdateController;

	/**
	 * The Quick Sheet's `BrewParams` at shot start, stashed by the brew
	 * dashboard via {@link setBrewParamsSnapshot} just before
	 * {@link startShot} fires. Read by the `ShotCompleted` handler so the
	 * five user-facing fields the v2 schema doesn't carry — `yieldTarget`,
	 * `brewTemp`, `preinfuseTarget`, `stopOnWeight`, `autoTare` — freeze
	 * onto the persisted `StoredShot` instead of being read live (which
	 * would let a post-shot dial change retroactively rewrite history,
	 * the snapshot-vs-live failure mode).
	 *
	 * `null` between shots and on a path that does not pass through the
	 * Quick Sheet: a start at the group head records the dial the DE1 was
	 * given instead ({@link pushedBrewParams}); a replay sets its own.
	 * Cleared at `ShotCompleted` so a never-completed shot does not leak its
	 * snapshot into the next one.
	 */
	private brewParamsAtShotStart: ShotStartBrewParams | null = null;
	#recipeInput = Promise.resolve();
	#disposeEffects: (() => void) | null = null;
	#recipeFailed = false;
	/** Settles once {@link dispose} has run and this page's recipe input,
	 * in flight or queued, has stopped (1c: the app owner goes then). */
	readonly recipeStopped: Promise<void>;
	#recipeStoppedNow!: () => void;
	/** Bumped after every recipe input, so screens re-read `localRecipeView`. */
	#recipeRev = $state(0);
	/** Bumped when the hot water after a shot shows differently (#864). */
	#waterFollowRev = $state(0);
	/**
	 * The recipe run the last shot began in, so whose curve `shotTelemetry`
	 * holds; `null` for a shot outside a recipe. Kept here, not on Brew: a
	 * shot can begin at the machine while another page is open.
	 */
	shotRecipeRun = $state<string | null>(null);
	/**
	 * The recipe run's latest cue, for its step card to flash on: a new object
	 * each time, so the same kind twice is two cues. Set by {@link #cueRecipe}
	 * whatever the sound and vibration settings.
	 */
	stepCue = $state.raw<{ readonly kind: StepCueKind } | null>(null);
	/** The core's approach or boundary cue in the recipe input being answered. */
	#coreCue: 'approach' | 'boundary' | null = null;
	/** The live run and its step as last seen, an input or not; null when none is live. */
	#cuedRun: { runId: string; step: string | undefined } | null = null;
	#recipeOutputs = new WeakSet<CoreOutput>();
	/** The outputs carrying a hub's power write, and how to check and settle it. */
	#hubWrites = new WeakMap<CoreOutput, HubWrite>();
	#lastRecipeSelections: string | null = null;

	constructor(
		private readonly core: CremaCore,
		/**
		 * The app-wide Effect runtime (Option 3, T-16). `null` only on
		 * unsupported browsers where the shell never mounts it; every Visualizer
		 * side effect this orchestrator owns (`UploadQueue.armLifecycle`, the
		 * shot-completion upload) routes through it and is a no-op when absent.
		 */
		private readonly runtime: AppRuntime | null = null,
		private readonly localRecipe: RecipeCaptureCoordinator | null = null
	) {
		this.recipeStopped = new Promise<void>((resolve) => { this.#recipeStoppedNow = resolve; });
		// Only the separate, dormant local-recipe boot constructs this app with
		// a recovered coordinator. Its actual device managers and ticker get
		// the ordered ingress, rather than a second core or a test-only runner.
		const raw = core;
		if (localRecipe) {
			core = this.core = this.#recipeIngress(core);
			localRecipe.onLog = (line) => this.state.log(line);
			for (const line of localRecipe.early.splice(0)) this.state.log(line);
			localRecipe.adopt = (ids) => getHistoryStore().adoptRecipeCaptureRows(ids);
			localRecipe.afterRound = () => {
				this.#recipeShotStored();
				if (this.#disposed) return;
				this.#syncLocalRecipeTick();
				this.coreResetNotice.onStateChange(); // its Reload may have waited for this save
			};
		}
		// The Reload goes through the update offer's idle gate (final review
		// 03 P3-2): never mid-shot, mid-steam, mid-brew or mid-flash.
		this.coreResetNotice = new CoreResetNotice({
			canReload: () =>
				canReloadNow(
					// No recipe run goes on after the reset it tells of.
					reloadInputsOf(this.state.current, false, this.firmware?.running ?? false, recipeChangesHeld())
				),
			show: (apply, closed) => {
				const id = toast.action(
					'Crema hit an internal error and restarted its engine. Stop-at-weight and other ' +
						'shot settings are off until you reload.',
					'Reload',
					apply,
					0,
					// Assertive (`role="alert"`, 07 P2 #7): stop-at-weight is off.
					'error',
					// Closed with ×: a later reset offers it again (V3 #3).
					{ onDismiss: closed }
				);
				return () => dismissToast(id);
			},
			// Past the bridge's reset cap every core call fails until a reload
			// (final cohort review 2026-10-28, 01 P3-1). Nothing works on a
			// stopped core, so this notice replaces the reset notice and its
			// Reload is not gated: there is no recording or live control left to
			// protect (V3 #7). Assertive, like the reset notice (V2 P3-1).
			showStopped: (reload) => {
				toast.action(
					'Crema hit repeated internal errors and stopped its engine. Reload to start it again.',
					'Reload',
					reload,
					0,
					'error'
				);
			},
			onDeferred: () =>
				toast.info(reloadDeferredLine('reload', recipeChangesHeld()), 6000),
			reload: () => location.reload()
		});
		this.behind = new BehindFeed({ core, busy: () => this.#replaying || this.state.current.shotInProgress });
		this.#coreRecovery = new CoreRecoveryWatch(core.panicRecoveries?.bind(core), (count) => {
			if (this.localRecipe) {
				this.#stopRecipeInput();
				// Its shots are still stored before anything lets go of them (#1361).
				this.localRecipe.noticeRestart();
			}
			this.#reseedShotFacts(raw);
			this.state.log(`Core reset after an internal error (reset #${count})`);
			// The fresh core runs no upload and numbers uploads from 1 again:
			// no old batch may write, ack or report into it (C2 P3-1).
			this.#profileWrites.supersede();
			// A fresh core has no shot to complete.
			shotAbandoned();
			// Its flow-calibration ledger is empty: seed the stored one back
			// before any save can write the empty one over it (#673). The SAW
			// model the same way (#697).
			void reseedFlowCalibrationAfterReset(core).catch(() => undefined);
			void reseedSawModelAfterReset(core).catch(() => undefined);
			// The thermometer's driver and the learned leads went with it.
			void seedMilkLead(core).catch(() => undefined);
			// And the learned warm-ups: the next one learned would be saved over them.
			void seedWarmupModel(core).catch(() => undefined);
			// So did the steam calibration and its stops (#848).
			void this.startSteamMilk().catch(() => undefined);
			this.startMilkProbe();
			this.thermometer.onCoreReset();
			// No vessel on either scale, and no library to recognise one with.
			this.#syncVessel(ScaleRole.Cup);
			this.#syncVessel(ScaleRole.Dose);
			this.#pushContainers();
			// Nor Brew's recipe: its effect runs only when the pick changes (#1216).
			this.#pushPickedRecipe(this.#pickedRecipeDoc(), this.#pickedShotProfiles());
			this.behind.coreRestarted();
			this.coreResetNotice.onReset();
		});
		// Logged once with the bridge's own message as context; the per-call
		// failures that follow are not logged (V2 P3-2), so this line and the
		// panic before it stay in the diagnostics export.
		core.onCoreStopped?.((reason) => {
			if (this.localRecipe) this.#stopRecipeInput();
			this.state.log(
				`Core stopped after repeated internal errors; reload required${reason ? ` (${reason})` : ''}`
			);
			shotAbandoned();
			this.coreResetNotice.onCoreStopped();
		});
		this.sweep = new ConnectSweepRunner({
			core,
			settings: () => getSettingsStore().current,
			tankTempC: async () => {
				const profiles = getProfileStore();
				await profiles.ensureLoaded();
				const id = profiles.activeId;
				return (id !== null ? profiles.get(id)?.tankTemperatureC : undefined) ?? 0;
			},
			battery: readBatteryPercent,
			apply: (out) => this.applyCoreOutput(out),
			// The core's clock is the notification clock (performance.now());
			// a wall-clock stamp here pushed it decades ahead and every
			// watchdog then compared against the wrong epoch.
			now: () => performance.now()
		});
		this.ticker = new CoreTicker({
			core,
			apply: (out) => this.applyTick(out),
			now: () => performance.now(),
			// A dose capture's time is wall time (#664): the core learns the
			// offset with each tick.
			wallNow: () => Date.now()
		});
		this.idleSleep = new IdleSleepRunner({
			core,
			apply: (out) => this.applyCoreOutput(out),
			// Its tick runs the scheduled wake / sleep too: only while this
			// tab is open.
			minutes: () => getSettingsStore().current.idleSleepMin
		});
		this.de1 = new De1Manager(core, {
			onCoreOutput: (output) => this.applyCoreOutput(output),
			// A DE1 status line is both the live status and an event-log entry,
			// so the connect's step-by-step diagnostics land in the log.
			onStatus: (line) => {
				this.state.patch({ status: line });
				this.state.log(line);
			},
			idleAndReady: () =>
				this.state.current.de1State === 'ready' && this.state.current.machineStateName === 'Idle',
			onState: (de1State) => {
				const wasReady = this.state.current.de1State === 'ready';
				this.state.patch({ de1State });
				// Leaving `ready` for anything but `subscribing` means the link is
				// gone (or being re-seeded after a reconnect): the last state the
				// DE1 reported is history. Clear it so nothing reads "Idle" from
				// before the drop until the next StateInfo seed read lands —
				// mirrors Android's `onDe1Dropped`.
				// A shot's hold outlives the drop for a while: a reconnect may finish it.
				shotLinkDown(de1State !== 'ready' && de1State !== 'subscribing');
				// The accessories needn't wait for a shot this link can't show (as Android).
				if (de1State !== 'ready') releaseAccessories();
				if (de1State !== 'ready' && de1State !== 'subscribing') {
					this.state.patch({ machineState: null, machineStateName: null, machineSubstate: null });
					// A steam-timeout packet still queued was for this link (#847).
					this.#de1Link += 1;
					// The wake stays armed: the core still waits on deadlines a
					// drop doesn't end (a silent scale's dead timeout, #706), and
					// a stray wake is one extra tick.
					// A pending start ends in the core on the drop (Decenza
					// cancels its deferred start on disconnect too).
				}
				// The active profile goes to the DE1 on every connect: the
				// core's profile sync uploads it after the connect sweep
				// below (legacy de1app `save_settings_to_de1` →
				// `de1_send_shot_frames`, reaprime `WorkflowDeviceSync`).
				if (de1State === 'ready' && !wasReady) {
					// Every connect path (fresh, launch, reload, auto-reconnect)
					// tells a firmware flash the link is up, so a power-cycle wait
					// reads the build (audit r2 M-A).
					void this.firmware?.onLinkUp(this.state.current.de1Diagnostics.deviceId ?? null);
					this.#rememberConnected('de1');
					// Fire a `de1Connected` webhook on the first transition
					// into `ready`. The firmware string lands a moment later
					// via `Event::Firmware`, so it may be `null` here on the
					// very first connect — payload tolerates `null`.
					const diag = this.state.current.de1Diagnostics;
					this.fireWebhook('de1Connected', {
						firmwareVersion: this.state.current.de1Firmware,
						model: this.state.current.de1MachineInfo[MmrRegister.MachineModel] ?? null,
						deviceId: diag.deviceId,
						deviceName: diag.deviceName
					});
				}
				// While a firmware flash holds the link (a transfer, an interrupted
				// erase, or the power-cycle wait), a reconnect must not touch the
				// DE1: no profile auto-upload, user-present poke or settings
				// sweep (audit H2). They run once the flash lets go.
				const held = this.firmware?.holdsLink ?? false;
				if (de1State === 'ready' && !held) {
					// The post-connect steps are queued; the reconnect's timeline
					// ends here (a no-op with no open episode).
					reconnectTimelines.postConnectDone('DE1');
				}
				// The DE1 this link is to: a wake kept across a drop goes out
				// only to the same one (#1029). Before the link is ready.
				if (de1State === 'ready' && !wasReady) {
					void this.core.setDe1LinkId(this.state.current.de1Diagnostics.deviceId ?? '');
				}
				// Another DE1, or a Disconnect, reset the core, and its milk stop with it.
				if (de1State === 'ready' && !wasReady) getMilkProbeStore().push();
				if ((de1State === 'ready') !== wasReady) void getSteamMilkStore().linkChanged(!wasReady).catch(() => undefined);
				// The idle-sleep timer learns the link state (a reconnect is not
				// presence: no poke here — the core pokes on real activity only).
				this.idleSleep.onDe1State(de1State);
				// The core's watchdogs (upload acks, machine-model wait, re-upload
				// repeat, lost scale, steam eco) run on this clock.
				this.ticker.onDe1State(de1State);
				if (de1State === 'ready') void this.de1.subscribeForModel();
				// The connect sweep: every machine setting Crema owns a
				// preference for, re-asserted because the DE1 forgets them
				// across a power cycle. The list is core-owned
				// (`CremaCore::connect_sweep` — de1app
				// `later_new_de1_connection_setup` + `set_heater_tweaks`,
				// Decenza `sendInitialSettings`): USB charger, the
				// user-presence feature flag, fan threshold, heater tweaks,
				// refill point, tank threshold, steam / hot water, steam
				// flow, flush, eco. Also runs the once-a-minute
				// USB-charger check while ready.
				this.sweep.onDe1State(held ? 'held-by-firmware' : de1State);
			},
			// The connection-diagnostics snapshot — fold it straight in.
			onDiagnostics: (de1Diagnostics) => this.state.patch({ de1Diagnostics })
		}, runtime);
		this.de1.addLinkListener({ lost: () => this.#stopLane.linkLost() });
		this.scale = new ScaleManager(core, {
			onCoreOutput: (output) => this.applyCoreOutput(output),
			// Like DE1 onStatus: the scale's connect/disconnect/reconnect
			// diagnostics are both the live status and an event-log entry,
			// so the Scale page's Activity panel sees the connection
			// timeline alongside the wire-level config events.
			onStatus: (line) => {
				this.state.patch({ status: line });
				this.state.log(line);
			},
			onState: (scaleState) => {
				const wasReady = this.state.current.scaleState === 'ready';
				this.state.patch({ scaleState });
				this.#syncVessel(ScaleRole.Cup);
				// The lost-scale watchdog runs on the core clock, so a scale
				// alone keeps it ticking (a scale-only session).
				this.ticker.onScaleState(scaleState);
				// A terminal drop (auto-reconnect exhausted, or a failure)
				// must stop the heartbeat clock — it otherwise kept writing
				// to a dead device every ~2 s forever (review #34). The
				// user-disconnect path already clears it in disconnectScale.
				if (scaleState === 'disconnected' || scaleState === 'failed') {
					this.clearScaleHeartbeat();
				}
				// A scale arriving or leaving moves the hot-water target (the
				// backstop and the weight stop); with no DE1 no output says so.
				if (scaleState === 'ready' || scaleState === 'disconnected' || scaleState === 'failed') {
					void this.refreshHotWaterTarget();
				}
				// Fire `scaleConnected` on the first transition into ready.
				// The advertised name and capabilities arrive a beat later
				// via `onScaleIdentified` / `refreshScaleCapabilities`, so
				// `scaleName` may still be `null` here; payload tolerates it.
				if (scaleState === 'ready' && !wasReady) {
					this.#rememberConnected('scale');
					this.fireWebhook('scaleConnected', {
						deviceName: this.state.current.scaleName,
						deviceId: null
					});
				}
			},
			onScaleIdentified: (advertisedName, label) => {
				void this.refreshScaleCapabilities(advertisedName, label);
			},
			onWriteFailed: () => {
				// Re-query the scale's settings so the response stream
				// overwrites whatever a rejected write optimistically
				// patched (review #34). The manager fires this only while the
				// scale is ready, once per run of rejected writes.
				void this.core
					.queryScaleSettings()
					.then((out) => this.applyCoreOutput(out));
			},
			// After the auto-reconnect loop recovers the scale link, re-fire the
			// settings query so the config read-back refreshes from the device.
			onReconnected: () => {
				void this.core.queryScaleSettings().then((output) => this.applyCoreOutput(output));
			}
		}, runtime, {
			role: 'cup',
			// One scale, one role: never the dose scale's device.
			otherRoleDeviceId: () =>
				this.doseScale.identity()?.id ?? null,
			rememberedOtherRoleDeviceId: () => readLastDevices()['dose-scale']?.id ?? null,
			canSelect: (expectedId) => this.#canSelectScale('scale', expectedId),
			canReconnectKnown: (id) => this.#isRememberedScale('scale', id),
			onSelected: this.#selectionStarted,
			onRefused: (message) => toast.error(message)
		});
		this.doseScale = new ScaleManager(core, {
			onCoreOutput: (output) => this.applyCoreOutput(output),
			// The event log only: the status line stays the DE1's and the cup
			// scale's.
			onStatus: (line) => this.state.log(line),
			onState: (state) => {
				const was = this.state.current.doseScale.state;
				const gone = state === 'idle' || state === 'disconnected' || state === 'failed';
				this.#patchDoseScale(
					gone
						? { state, deviceId: null, name: null, model: null, battery: null, weight: null, flow: null, capabilities: null }
						: { state, deviceId: this.doseScale.identity()?.id ?? null }
				);
				// The next link asks for its settings again.
				if (gone || state === 'reconnecting') this.#patchDoseScale({ settings: NO_DOSE_SCALE_SETTINGS });
				this.ticker.onDoseScaleState(state);
				// A link that's gone ends its keep-alive; a recovering one keeps
				// the clock, which skips writes until it is ready again.
				if (gone) this.#clearDoseScaleHeartbeat();
				this.#syncVessel(ScaleRole.Dose);
				if (state === 'ready' && was !== 'ready') this.#rememberConnected('dose-scale');
			},
			onScaleIdentified: (advertisedName, label) => {
				this.#patchDoseScale({ name: advertisedName, model: label, settings: NO_DOSE_SCALE_SETTINGS });
				void this.#refreshDoseScaleCapabilities();
			},
			// The core asks for its settings again by itself on the new link.
			onReconnected: () => undefined
		}, runtime, {
			role: 'dose',
			// One scale, one role: never the cup scale's device.
			otherRoleDeviceId: () =>
				this.scale.identity()?.id ?? null,
			rememberedOtherRoleDeviceId: () => readLastDevices().scale?.id ?? null,
			canSelect: (expectedId) => this.#canSelectScale('dose-scale', expectedId),
			canReconnectKnown: (id) => this.#isRememberedScale('dose-scale', id),
			onSelected: this.#selectionStarted,
			onRefused: (message) => toast.error(message)
		});
		// "Fill Brew's dose" is device-local: the core learns it at each launch.
		const fillBrew = readJson<boolean>(DOSE_FILL_KEY, true, {
			valid: (v): v is boolean => typeof v === 'boolean'
		});
		const tareCup = readJson<boolean>(DOSE_CUP_TARE_KEY, false, {
			valid: (v): v is boolean => typeof v === 'boolean'
		});
		const avoidAuto = readJson<boolean>(DOSE_AVOID_AUTO_KEY, false, {
			valid: (v): v is boolean => typeof v === 'boolean'
		});
		this.state.patch({
			doseScale: { ...NO_DOSE_SCALE, remembered: hasRememberedDevice('dose-scale'), fillBrew, tareCup, avoidAuto }
		});
		void this.core
			.setDoseAvoidAutoEnabled(avoidAuto)
			.then((out) => this.applyCoreOutput(out))
			.catch(() => undefined);
		void this.core.setDoseCupTareEnabled(tareCup).catch(() => undefined);
		void this.core
			.setDoseFillEnabled(fillBrew)
			.then((out) => this.applyCoreOutput(out))
			.catch(() => undefined);
		this.grinder = new GrinderManager(core, {
			onCoreOutput: (output) => this.applyCoreOutput(output),
			// Connect / reconnect diagnostics: the event log only. The status
			// line stays the DE1's and the scale's (the grinder shouldn't talk
			// over them).
			onStatus: (line) => this.state.log(line),
			onState: (state) => {
				const was = this.state.current.grinder.state;
				// A link that's gone takes its readings with it; a recovering one
				// keeps the last reading (shown as not live).
				const gone = state === 'idle' || state === 'disconnected' || state === 'failed';
				this.#patchGrinder(
					gone ? { state, reading: null, info: null, lastRun: null, presets: null } : { state }
				);
				this.ticker.onGrinderState(state);
				if (state === 'ready' && was !== 'ready') {
					this.#rememberConnected('grinder');
					// The core trusts a link only on the connection it was set
					// on (grinder settings go to this grinder only): set it
					// again for every connection, the same grinder included.
					if (!this.#replaying) {
						const deviceId = this.grinder.identity()?.id ?? null;
						this.#pushGrinderLink(this.#linkedGrinderId(deviceId));
					}
				}
			},
			onProblem: (problem) => {
				// Auto-reconnect gave up: tab-return kicks leave it alone too
				// this session, until the user reconnects.
				if (problem?.kind === 'no-data') this.#userTookOver.grinder = true;
				this.#patchGrinder({ problem });
			},
			onIdentified: (model, name) => {
				this.#patchGrinder({ model, name, deviceId: this.grinder.identity()?.id ?? null });
				void this.core
					.grinderCapabilities()
					.then((capabilities) => this.#patchGrinder({ capabilities: capabilities ?? null }))
					.catch(() => undefined);
			}
		}, runtime);
		this.thermometer = new ThermometerManager(
			core,
			{
				onCoreOutput: (output) => this.applyCoreOutput(output),
				// The event log only, as the grinder's.
				onStatus: (line) => this.state.log(line),
				onState: (state) => {
					const was = this.state.current.thermometer.state;
					this.#patchThermometer({ state });
					this.ticker.onThermometerState(state);
					if (state === 'ready' && was !== 'ready') this.#rememberConnected('thermometer');
				},
				onProblem: (problem) => {
					// Auto-reconnect gave up: tab-return kicks leave it alone
					// too this session, until the user reconnects.
					if (problem?.kind === 'no-data') this.#userTookOver.thermometer = true;
					this.#patchThermometer({ problem });
				},
				onIdentified: (model) => this.#patchThermometer({ model })
			},
			runtime
		);
		this.firmware = new FirmwareUpdateController({
			core,
			io: {
				write: (target, data) => this.de1.firmwareWrite(target, data),
				readFwMap: () => this.de1.firmwareReadFwMap(),
				subscribeFwMap: () => this.de1.firmwareSubscribeFwMap(),
				setExclusive: (on) => this.de1.setFirmwareExclusive(on),
				setFwMapListener: (listener) => this.de1.setFwMapListener(listener),
				addLinkListener: (listener) => this.de1.addLinkListener(listener)
			},
			conditions: () => this.firmwareConditions(),
			installedBuild: () =>
				this.state.current.de1MachineInfo[MmrRegister.FirmwareVersion] ?? null,
			log: (line) => this.state.log(line),
			keepAlive: {
				set: (active) => {
					setFirmwareUnloadGuard(active);
					// The scale manager's hold lifts first, so the reconnect can run.
					if (!active) this.scale.heldForFirmwareFlash = false;
					this.#scaleFlashPause.onFlashActive(active);
					if (!active) this.doseScale.heldForFirmwareFlash = false;
					this.#doseScaleFlashPause.onFlashActive(active);
					if (!active) this.grinder.heldForFirmwareFlash = false;
					this.#grinderFlashPause.onFlashActive(active);
					if (!active) this.thermometer.heldForFirmwareFlash = false;
					this.#thermometerFlashPause.onFlashActive(active);
				}
			},
			onRelease: () => this.afterFirmwareRelease(),
			machineId: () => this.state.current.de1Diagnostics.deviceId ?? null,
			linkUp: () => this.state.current.de1State === 'ready',
			machineBusy: getMachineBusy(),
			unavailableReason: () =>
				isBridgedBluetooth()
					? "Firmware updates aren't available on iPhone or iPad: Bluetooth runs through the Beacio Safari extension, and a dropped link mid-flash is too risky. Use Chrome or Edge on a computer, or the Android app."
					: null,
			transportLabel: () => {
				const d = this.state.current.de1Diagnostics;
				const ua = typeof navigator === 'undefined' ? 'unknown browser' : navigator.userAgent;
				const api = isBridgedBluetooth() ? 'Web Bluetooth via Beacio' : 'Web Bluetooth';
				return `${api} (${ua}), DE1 ${d.deviceName ?? '?'} id ${d.deviceId ?? '?'}`;
			}
		});
		// A flash that was waiting for the DE1's power-cycle before a reload
		// comes back with its lock (audit M3).
		void this.firmware.restore();
		// Best-effort: ask the browser for persistent storage (so IndexedDB
		// captures aren't evicted under disk pressure). Fire and forget — it
		// isn't on the critical path of app readiness.
		// The answer is kept and shown in Settings (#310): refused, the browser
		// may drop the whole site, so the backup's age matters more.
		void askStoragePersist();
		// Wire the Visualizer upload-queue lifecycle (drain once on app start +
		// every 5 min foreground tick). The `online` / `visibilitychange` DOM
		// listeners are wired at the shell (`+layout.svelte`), which owns the
		// runtime's lifetime. No-op when there's no runtime (unsupported browser).
		void this.runtime?.runPromise(Effect.flatMap(UploadQueue, (q) => q.armLifecycle));
		// Each finished reconnect episode → one compact line in the event log.
		reconnectTimelines.onFinished = (t) => this.state.log(compactLine(t));
		// The start settings live in the core (it runs the start, the purge
		// and the group-head banner): keep them current as they change.
		setGrinderApplySink({
			bag: (target) => void this.grinderApply(target),
			recipe: (id, origin) => void this.grinderPickRecipe(id, origin)
		});
		this.#disposeEffects = $effect.root(() => {
			$effect(() => {
				const s = getSettingsStore().current;
				void this.core.setStartSettings(s.groupFlushBeforeShot, s.requireScale, s.autoPurgeAfterSteam);
			});
			// The scale-button map, on every edit (`scale-buttons.md`).
			$effect(() => {
				this.pushScaleButtons(getSettingsStore().current.scaleButtons);
			});
			// What Brew has selected (REVIEW-CORE H3): the core freezes it at
			// its own shot start, so a group-head start records it too. Not
			// during a replay: its shadow core holds the capture's selections,
			// and the live core gets Brew's again when the replay ends.
			$effect(() => {
				const selections = this.shotSelections();
				if (this.#replaying) return;
				this.core.setShotSelections(selections);
				untrack(() => this.behind.check());
			});
			// The shots behind the graph, again once the history has other ones
			// (`onBehindMoved`) and once a shot is over: it keeps the ones it
			// started with.
			getHistoryStore().onBehindMoved = (change) => this.behind.changed(change);
			const shotRuns = $derived(this.state.current.shotInProgress);
			$effect(() => {
				if (!shotRuns) untrack(() => void this.behind.refresh());
			});
			// The connected grinder's record link (spec grinder-ble §5.1): follow
			// mode and the shot's grinder observation need it, so the core has
			// it while the link names a live record.
			$effect(() => {
				const linked = this.#linkedGrinderId();
				if (this.#replaying || linked === this.#pushedGrinderLink) return;
				this.#pushGrinderLink(linked);
			});
			// Brew's recipe and the active grinder's model (#861): a recipe's
			// grinder settings go out only while both are the pick's.
			$effect(() => {
				const { recipeId } = this.brewPicks;
				const model = getBeanStore().activeGrinder?.presetId ?? null;
				if (!this.#replaying) this.core.setBrewRecipe(recipeId, model);
			});
			// Brew's recipe itself (#1216): its hand brew sets how much the dose
			// scale takes. One that can't be read says nothing.
			const pickedDoc = $derived.by(() => this.#pickedRecipeDoc());
			// What its Shot steps would run now: a run that hasn't started follows (#1488).
			const pickedProfiles = $derived.by(() => this.#pickedShotProfiles());
			$effect(() => {
				const doc = pickedDoc;
				const profiles = pickedProfiles;
				if (!this.#replaying) untrack(() => this.#pushPickedRecipe(doc, profiles));
			});
			// A recipe pick's grinder message, at the bottom of Brew (#861).
			const recipeApply = $derived.by(() => {
				const owner = this.#grinderApplyFor;
				if (owner?.recipeId == null || !ownedByBrew(owner, this.brewPicks)) return null;
				return this.state.current.grinderApply;
			});
			const recipeApplyToast = new RecipeApplyToast();
			$effect(() => {
				const view = recipeApply;
				untrack(() => recipeApplyToast.update(view, () => void this.undoGrinderApply()));
			});
			// The stored containers (#670): the core recognises a vessel by them.
			$effect(() => {
				this.#pushContainers();
			});
			// "Steam from milk weight", on every edit, restore and reset (#848).
			$effect(() => {
				void this.applySteamFromMilk(getSettingsStore().current.steamFromMilk).catch(() => undefined);
			});
			// "Learn from my stops", the same (#848).
			$effect(() => {
				void this.core.setSteamLearnFromStops(getSettingsStore().current.steamLearnFromStops).catch(() => undefined);
			});
			// Devices › Grinder's "Apply bag and recipe settings to the grinder" (A16):
			// the core starts with it off, so it writes nothing until this
			// passes the stored setting (on by default).
			$effect(() => {
				const enabled = getSettingsStore().current.grinderApplySettings !== false;
				void this.core
					.setGrinderApplyEnabled(enabled)
					.then((out) => this.applyCoreOutput(out))
					.catch((e: unknown) => this.state.log(`Grinder: apply switch failed: ${describeError(e)}`));
			});
		});
		if (this.localRecipe) this.#syncLocalRecipeTick();
	}

	/** One input at a time, in order: each reaches the core, and what it
	 * answers reaches the app, before the next. Nothing in here waits for a
	 * save (X66). `device`: goes on after recipe input has stopped. */
	#queueRecipe<T>(work: () => T | Promise<T>, device = false): Promise<T> {
		// Torn down: no new input. What was queued before still runs, and
		// `recipeStopped` waits for it.
		const next = this.#disposed ? Promise.reject(new Error('Crema is closing')) : this.#recipeInput.then(async () => {
			if (this.#recipeFailed && !device) throw new Error('Local recipe input stopped; reload to recover');
			try { return await work(); }
			finally {
				this.localRecipe!.wake();
				this.#cueRecipe();
				this.#syncLocalRecipeTick();
			}
		});
		if (!this.#disposed) this.#recipeInput = next.then(() => {}, () => {});
		// Live inputs have callers that don't look.
		if (device) next.catch(() => {});
		return next;
	}

	/**
	 * The one cue of the recipe input just answered, heard, felt and shown
	 * from here, whatever page is open. As v0.13.0's guided brew: `done` when
	 * the run completes, `step` when it moves to a later step, else the
	 * core's approach or boundary (a boundary is a step that holds). A run
	 * ended early, one just armed and one restored on load cue nothing.
	 */
	#cueRecipe(): void {
		const was = this.#cuedRun;
		let kind: BrewCueKind | null = this.#coreCue;
		this.#coreCue = null;
		if (this.#recipeFailed || !was) return;
		const view = untrack(() => this.localRecipeView);
		if (view?.done?.runId === was.runId) kind = 'done';
		else if (!runLive(view) || view?.runId !== was.runId) return;
		else if (view.current !== was.step && view.current !== view.steps[0]?.id) kind = 'step';
		if (!kind) return;
		playBrewCue(kind);
		if (kind !== 'done') this.stepCue = { kind };
	}

	/** The core was reset, or failed on an input: its run is lost, and no
	 * recipe input goes on until a reload. */
	#stopRecipeInput(): void {
		this.#recipeFailed = true;
		this.#recipeRev++;
		this.stopBrewTick();
	}

	#recipeNow(monoMs = performance.now(), wallMs = Date.now()): RunNow {
		return { monoMs: Math.floor(monoMs), wallMs: Math.floor(wallMs) };
	}

	/** Wrap only concrete recipe-relevant live inputs at their existing core
	 * facade entry points. All regular command dispatch remains in applyCoreOutput. */
	#recipeIngress(raw: CremaCore): CremaCore {
		const noOutput = (): CoreOutput => ({ events: [], commands: [] });
		const cup = (perform: () => Promise<CoreOutput>, at: RunNow, discrete = false) =>
			this.#orderedRecipeInput(perform, (output) => output, at, { discrete });
		/** What the DE1 and the scales say reaches the core even once recipe
		 * input has stopped (#1187), as does the chosen profile: stop at
		 * weight runs on them. */
		const device = (perform: () => Promise<CoreOutput>, at: RunNow, opts: { tick?: boolean; discrete?: boolean } = {}) =>
			this.#orderedRecipeInput(perform, (output) => output, at, { ...opts, device: true });
		const now = () => this.#recipeNow();
		return Object.assign(Object.create(raw) as CremaCore, {
			onNotification: (source: Parameters<CremaCore['onNotification']>[0], data: Uint8Array, monoMs: number, handled?: () => void) => {
				// The BLE sink can reuse the original buffer while this input waits.
				const bytes = data.slice();
				return device(() => raw.onNotification(source, bytes, monoMs, handled), this.#recipeNow(monoMs));
			},
			onTick: (monoMs: number) => device(() => raw.onTick(monoMs), this.#recipeNow(monoMs), { tick: true }),
			de1LinkLost: () => device(() => raw.de1LinkLost(), now(), { discrete: true }),
			reset: () => device(() => raw.reset(), now(), { discrete: true }),
			onProfileWriteAck: (...args: Parameters<CremaCore['onProfileWriteAck']>) => device(() => raw.onProfileWriteAck(...args), this.#recipeNow(args[2])),
			stopWritten: (atMs: number) => device(() => raw.stopWritten(atMs), this.#recipeNow(atMs)),
			onScaleWriteResult: (ok: boolean) => device(() => raw.onScaleWriteResult(ok), now()),
			setCupValue: (...args: Parameters<CremaCore['setCupValue']>) => cup(() => raw.setCupValue(...args), this.#recipeNow(args[2], args[3])),
			setCupYieldMode: (...args: Parameters<CremaCore['setCupYieldMode']>) => cup(() => raw.setCupYieldMode(...args), this.#recipeNow(args[2], args[3])),
			setBrewDose: (...args: Parameters<CremaCore['setBrewDose']>) => cup(() => raw.setBrewDose(...args), this.#recipeNow(args[1], args[2])),
			setRecipeShot: (...args: Parameters<CremaCore['setRecipeShot']>) => cup(() => raw.setRecipeShot(...args), this.#recipeNow(args[1], args[2])),
			recipeEditorOpened: (monoMs: number) => cup(() => raw.recipeEditorOpened(monoMs), this.#recipeNow(monoMs)),
			resetCup: (monoMs: number) => cup(() => raw.resetCup(monoMs), this.#recipeNow(monoMs)),
			undoCupEnd: (monoMs: number) => cup(() => raw.undoCupEnd(monoMs), this.#recipeNow(monoMs)),
			cupSaved: (...args: Parameters<CremaCore['cupSaved']>) => cup(() => raw.cupSaved(...args), this.#recipeNow(args[1])),
			// The loader can replace the cup without a CupChanged/CupEnded:
			// always a discrete checkpoint, so a reopen restores what it loaded.
			loadCupJson: (...args: Parameters<CremaCore['loadCupJson']>) => cup(() => raw.loadCupJson(...args), this.#recipeNow(args[1]), true),
			// Dose-follow inputs that set or drop this cup's dose reading.
			useCupWeightAsDose: (...args: Parameters<CremaCore['useCupWeightAsDose']>) => cup(() => raw.useCupWeightAsDose(...args), this.#recipeNow(args[0], args[1])),
			setDoseFillEnabled: (enabled: boolean) => cup(() => raw.setDoseFillEnabled(enabled), now()),
			setPickedRecipe: (docJson: string | null, shotProfilesJson?: string | null) => cup(() => raw.setPickedRecipe(docJson, shotProfilesJson), now()),
			setDesiredProfile: (...args: Parameters<CremaCore['setDesiredProfile']>) => this.#orderedRecipeInput(() => raw.setDesiredProfile(...args), (result) => result.output, this.#recipeNow(args[1]), { device: true }),
			// Scale lifecycle shares the weight notifications' FIFO: a reading
			// queued behind another input runs against the scale state it
			// arrived with, never after a later disconnect. A
			// teardown clears the slot's readings: a discrete checkpoint.
			connectScale: (...args: Parameters<CremaCore['connectScale']>) => this.#orderedRecipeInput(() => raw.connectScale(...args), noOutput, now(), { device: true }),
			disconnectScale: () => this.#orderedRecipeInput(() => raw.disconnectScale(), noOutput, now(), { discrete: true, device: true }),
			// A lost link and its return too: no reading runs on the wrong side.
			scaleLinkLost: () => this.#orderedRecipeInput(() => raw.scaleLinkLost(), noOutput, now(), { device: true }),
			scaleLinkReady: () => this.#orderedRecipeInput(() => raw.scaleLinkReady(), noOutput, now(), { device: true }),
			doseScaleLinkLost: () => this.#orderedRecipeInput(() => raw.doseScaleLinkLost(), noOutput, now(), { device: true }),
			doseScaleLinkReady: () => this.#orderedRecipeInput(() => raw.doseScaleLinkReady(), noOutput, now(), { device: true }),
			connectDoseScale: (...args: Parameters<CremaCore['connectDoseScale']>) => this.#orderedRecipeInput(() => raw.connectDoseScale(...args), noOutput, now(), { device: true }),
			disconnectDoseScale: () => device(() => raw.disconnectDoseScale(), now(), { discrete: true }),
			// No app path swaps roles (#991); a direct swap would skip the ordered lane.
			swapScaleRoles: (): boolean => { throw new Error('A scale role swap bypasses the ordered local recipe input'); },
			setShotSelections: (selections: ShotSelections) => {
				const json = JSON.stringify(selections);
				if (json === this.#lastRecipeSelections) return;
				this.#lastRecipeSelections = json;
				void this.#queueRecipe(() => {
					raw.setShotSelections(JSON.parse(json));
					this.behind.check();
					this.#checkpointRecipe(now());
				}, true).catch(() => {});
			}
		});
	}

	/** The run and the cup as they are now, saved with the run: a restart
	 * resumes both. One the core has none for is only logged. */
	#checkpointRecipe(at: RunNow): void {
		if (this.#recipeFailed || !this.localRecipe!.attributed) return;
		try { this.localRecipe!.checkpoint(at); }
		catch (e) { this.state.log(`Recipe checkpoint failed: ${describeError(e)}`); }
	}

	#orderedRecipeInput<T>(perform: () => Promise<T>, outputOf: (result: T) => CoreOutput, at: RunNow, { tick = false, discrete = false, device = false } = {}): Promise<T> {
		return this.#queueRecipe(async () => {
			let result: T;
			try {
				// Before the input: it may start or end a shot on a core that restarted.
				this.localRecipe!.noticeRestart();
				this.#coreRecovery.check();
				result = await perform();
			} catch (e) {
				if (!this.#recipeFailed) this.state.log(`Local recipe input stopped: ${describeError(e)}`);
				this.#stopRecipeInput();
				throw e;
			}
			const output = outputOf(result);
			const completions: OrderedCompletion[] = [];
			this.applyCoreOutput(output, completions);
			this.#recipeOutputs.add(output); // the existing caller may fold it again
			for (const completion of completions) this.#recipeShotFinished(completion);
			const own = completions.some((c) => c.event.content.recipe_capture != null);
			if (discrete || output.events.some((e) => e.type === 'ShotStarted') || (!own && output.events.some((e) => e.type === 'CupChanged' || e.type === 'CupEnded'))) {
				this.#checkpointRecipe(at);
			}
			// The core disables the legacy brew runner in attributed mode. Feed
			// its actual smoothed scale reading or tick into the ordered hand ABI
			// only when its view names a hand step, never a machine-flow action.
			const reading = this.#runReading(output);
			if ((reading || tick) && !this.#recipeFailed && this.#hasHandRecipeStep() && !this.state.current.shotInProgress &&
				!isAppStartedFlow(this.state.current.machineStateName)) {
				// Refused, it is nothing: the next one goes.
				this.#recipeAnswer(this.localRecipe!.hand(at, reading ?? { kind: 'tick' }));
			}
			if (completions.length && !this.state.current.shotInProgress) {
				this.#recipeShotUnsaved = true;
				void this.localRecipe!.take().then(() => this.#recipeShotStored());
			}
			return result;
		}, device);
	}

	/**
	 * What a shot is recorded with, to a core that restarted (#1361): Brew's
	 * selections (the bag it takes from, profile, grinder and grind), whether
	 * the profile is a cleaning run, which is no shot, and the pinned mains
	 * frequency its volume is counted with. At once, not in recipe input's
	 * queue, where a shot's start may wait already. None of it sends a
	 * command. What would is left for the reload the notice asks for: the
	 * shot settings, the desired profile (it uploads), and the active
	 * profile's steps, whose weight exits have the core skip a step.
	 */
	#reseedShotFacts(raw: CremaCore): void {
		this.#lastRecipeSelections = null;
		// A replay hands Brew's over when it ends.
		if (!this.#replaying) {
			const selections = this.shotSelections();
			this.#lastRecipeSelections = JSON.stringify(selections);
			raw.setShotSelections(selections);
		}
		const { lineFrequencyHz: hz } = getSettingsStore().current;
		void raw.setLineFrequencyOverride(hz === 50 || hz === 60 ? hz : 0).catch(() => undefined);
		const profiles = getProfileStore();
		const profile = profiles.activeId ? profiles.get(profiles.activeId) : undefined;
		if (profile) void raw.setActiveProfile(JSON.stringify({ ...toCoreProfile(profile), steps: [] })).catch(() => undefined);
	}

	/** A finished shot not yet known to be stored: its hold stays. */
	#recipeShotUnsaved = false;
	/** One of them couldn't be stored, so far: only this page has it. */
	recipeShotNotStored = $state(false);
	/** Let a finished shot's hold go once nothing is only in this page's
	 * memory: a restore or a reload waits for that. Asked again after each
	 * of the write-behind's rounds. */
	#recipeShotStored(): void {
		if (!this.#recipeShotUnsaved) return;
		this.recipeShotNotStored = this.localRecipe!.cannotStore;
		if (this.localRecipe!.holdsChanges || this.state.current.shotInProgress) return;
		this.#recipeShotUnsaved = false;
		shotFinished();
	}

	/** A finished shot: the write-behind writes it with the facts of its own
	 * completion, then shows it. One with no native identity (a cleaning
	 * run) is an ordinary shot. */
	#recipeShotFinished({ event, context, active }: OrderedCompletion): void {
		const recipe = this.localRecipe!;
		const capture = event.content.recipe_capture ?? null;
		if (capture === null) {
			const prepared = prepareOrdinaryShot(context, active);
			try { commitShotCompletion(event, context, prepared); }
			catch (e) { this.state.log(`Recipe shot not stored: ${describeError(e)}`); }
			return;
		}
		recipe.completed(
			{ ctx: captureContext(active), capture, content: event.content, fallbackDoseG: active?.dose ?? null },
			recipeShotPresenter(event, context, recipe, (out) => this.applyCoreOutput(out), active, (work) => this.#queueRecipe(work))
		);
	}

	get localRecipeView(): RecipeRunView | null {
		void this.#recipeRev;
		void this.#waterFollowRev;
		return this.localRecipe?.view ?? null;
	}
	/** The row of "Hot water after the shot" in Settings (#864); `null` when the core can't say. */
	get waterFollowSetting(): WaterFollowSetting | null {
		void this.#waterFollowRev;
		try {
			const out = this.core.waterFollowSettingJson?.();
			return out ? (JSON.parse(out) as WaterFollowSetting) : null;
		} catch {
			return null;
		}
	}
	/** Set "Hot water after the shot" in the core. Off, any water to come is off at once. */
	async applyWaterFollow(on: boolean): Promise<void> {
		await this.core.setWaterFollow(on);
		this.#waterFollowRev++;
	}
	/**
	 * The pick gate (§3.4) on the core's own lock and run. Reactive to recipe
	 * input; `null` when the core can't answer (callers refuse then).
	 */
	pickVerdict(request: PickRequest): PickVerdict | null {
		void this.#recipeRev;
		try {
			const out = this.core.pick?.(JSON.stringify(request));
			return out ? (JSON.parse(out) as PickVerdict) : null;
		} catch {
			return null;
		}
	}
	/**
	 * What selecting a bag changes (`resolveBagSelection`), decided by the
	 * core with its own run: an armed recipe that names its own profile keeps
	 * it (#1307). `null` when this core can't be asked.
	 */
	resolveBagSelection(inputJson: string): string | null {
		return this.core.resolveBagSelection?.(inputJson) ?? null;
	}
	/**
	 * Make the pick `request` (X69): the core's gate decides it and ends the
	 * run it leaves, then `make` changes the selection in the same turn. Not
	 * in recipe input's queue, so nothing can start between the two. What the
	 * core queued is saved after `make`, which may write the bean library:
	 * the save fences that. Refused, nothing changed and `make` isn't called;
	 * `null` when the core can't answer, which refuses too.
	 */
	commitPick(request: PickRequest, make: () => void): PickVerdict | RecipeRefusal | null {
		const recipe = this.localRecipe;
		if (!recipe || this.#disposed) return null;
		let answer: ReturnType<RecipeCaptureCoordinator['commitPick']>;
		try {
			answer = recipe.commitPick(this.#recipeNow(), request);
		} catch (e) {
			this.state.log(`Pick not made: ${describeError(e)}`);
			return null;
		}
		if ('refused' in answer) return answer;
		try {
			this.applyCoreOutput(answer.output);
			if (answer.verdict.kind === 'allowed') make();
		} finally {
			void getSteamMilkStore().runChanged();
			recipe.wake();
			this.#syncLocalRecipeTick();
		}
		return answer.verdict;
	}
	/**
	 * Recipe document `docJson` before Start arms it, with the dose this cup
	 * would give it. Read again when the cup, or what its Steam step's time
	 * comes from, changes; `null` when the core can't answer.
	 */
	recipeReadyView(docJson: string): RecipeRunView | null {
		void this.resolvedCup;
		void this.#waterFollowRev;
		void [this.cupView, getSteamMilkStore().view, getSteamMilkStore().points];
		const s = getSettingsStore().current;
		try {
			const request = { doc: JSON.parse(docJson), shotProfiles: shotProfiles(docJson), units: { weight: s.weightUnit, temp: s.tempUnit } };
			const out = this.core.recipeReadyView?.(JSON.stringify(request));
			return out ? (JSON.parse(out) as RecipeRunView) : null;
		} catch {
			return null;
		}
	}
	/** What of the run says which shot comes next and what it is, not its clocks and weights: the preview's part of it. */
	readonly #shotLeft = $derived.by(() => {
		const v = this.localRecipeView;
		const shots = v?.steps.filter((s) => s.detail?.type === 'shot').map((s) => [s.id, s.status, s.primary, s.secondary]);
		return JSON.stringify([v?.runId, v?.recipeId, v?.phase, v?.current, shots]);
	});
	/**
	 * The shot recipe `docJson` would pull next, on the profile and with the
	 * numbers its Start would use: Brew's ready card. `null` with no Shot step
	 * left, a profile that isn't in the library, or a core that can't answer.
	 */
	recipeShotPreview(docJson: string, shotProfiles: Record<string, unknown>): RecipeShotPreview | null {
		void this.resolvedCup;
		void this.#shotLeft;
		try {
			const request = { doc: JSON.parse(docJson), shotProfiles, defaults: this.brewDefaults() };
			const out = this.core.recipeShotPreview?.(JSON.stringify(request));
			return out ? (JSON.parse(out) as RecipeShotPreview | null) : null;
		} catch {
			return null;
		}
	}
	/** The hot water running now, read afresh each time: the caller asks again as the machine and the scale report. */
	waterPour(): WaterPourView | null {
		try {
			const out = this.core.waterPourView?.();
			return out ? (JSON.parse(out) as WaterPourView | null) : null;
		} catch {
			return null;
		}
	}
	/** Whether this app runs recipes on the core (the stage-2 boot). */
	get localRecipesEnabled(): boolean { return this.localRecipe != null; }
	/** Whether local recipe input stopped and needs a reload to recover. */
	get localRecipeStopped(): boolean { void this.#recipeRev; return this.#recipeFailed; }
	/**
	 * `output`'s reading of the scale the run weighs on, for the runner; the
	 * other scale's is none of its business. On the dose scale only Start
	 * starts a run (#877), so an armed one takes none.
	 */
	#runReading(output: CoreOutput): RecipeHandInput | null {
		const view = this.localRecipeView;
		const role = runWeighsOn(view);
		const dose = role === DeviceRole.DoseScale;
		if (dose && view?.phase === RunPhase.Armed) return null;
		const e = output.events.find((e) => e.type === (dose ? 'DoseScaleReading' : 'ScaleReading'));
		if (e?.type !== 'DoseScaleReading' && e?.type !== 'ScaleReading') return null;
		return { kind: 'reading', role, weightG: e.content.weight, flowGS: e.content.flow };
	}

	#hasHandRecipeStep(): boolean {
		const view = this.localRecipeView;
		const step = view?.current ? view.steps.find((s) => s.id === view.current) : view?.steps[0];
		return !!view && [RunPhase.Armed, RunPhase.Running, RunPhase.Paused].includes(view.phase) && step?.group === StepGroup.Hand;
	}

	/** Apply an answer of the core's; its typed refusal (it changed nothing) comes back as its message. */
	#recipeAnswer(result: RecipeHandResult | RecipeRefusal): string | null {
		if ('refused' in result) return result.refused;
		if (result.note) this.state.log(result.note);
		this.applyCoreOutput(result.output);
		for (const event of result.events) {
			const cue = event as { kind?: string; cue?: 'approach' | 'boundary' };
			if (cue.kind === 'cue' && cue.cue) this.#coreCue = cue.cue;
		}
		return null;
	}

	/** A tap on the recipe runner: the core answers it at once. */
	#recipeTap(tap: (recipe: RecipeCaptureCoordinator) => string | null): Promise<string | null> {
		if (!this.localRecipe) return Promise.reject(new Error('Local attributed recipes are disabled'));
		return this.#queueRecipe(() => {
			const refused = tap(this.localRecipe!);
			// The Steam card's step is the run's, and a tap sends no event for it.
			void getSteamMilkStore().runChanged();
			return refused;
		});
	}

	/** Explicit local recipe actions, the runner's (`RecipeRun`). Arm a recipe;
	 * the core's refusal (it changed nothing) is returned as its message.
	 * `headless`: nobody at the app arms it (#865). `refusal` is asked, and
	 * `armed` told, in the turn of the arm. */
	armLocalRecipe(
		recipeJson: string,
		arm: unknown,
		validation: RecipeFacts,
		shotProfiles: Record<string, unknown> = {},
		headless?: { source: HeadlessSource; refusal: () => string | null; armed: () => void }
	): Promise<string | null> {
		return this.#recipeTap((recipe) => {
			const off = headless?.refusal();
			if (off) return off;
			const refused = recipe.arm(this.#recipeNow(), recipeJson, arm, validation, shotProfiles, headless?.source)?.refused ?? null;
			if (refused === null) headless?.armed();
			return refused;
		});
	}

	/** The recipe armed or in progress and the last one that closed, for MQTT; `null` when this tab runs none. */
	recipeStatus(): RecipeStatus | null {
		try {
			return this.localRecipe?.status ?? null;
		} catch (e) {
			this.state.log(`Recipe status failed: ${describeError(e)}`);
			return null;
		}
	}

	/** A run or hand-step action; the core's refusal (it changed nothing) is returned as its message. */
	localRecipeHandAction(action: RunAction): Promise<string | null> {
		return this.#recipeTap((recipe) => this.#recipeAnswer(recipe.hand(this.#recipeNow(), { kind: 'action', action }, this.#startProfiles(action))));
	}

	/**
	 * Pause, Resume, Skip or End on a machine step: the runner's there
	 * (§3.10). The core's refusal (a flow running, an already paused run)
	 * changed nothing and is returned as its message.
	 */
	localRecipeMachineStepAction(action: RunAction): Promise<string | null> {
		return this.localRecipeRunnerAction(action);
	}

	/**
	 * Start the run's machine step (`startMachine`, §3.7, #808): the core
	 * starts its flow, a Shot on the step's frozen profile. Returns the
	 * core's refusal, which changes nothing, or `null` when it started. It
	 * goes behind the input already queued (an End, a machine notification),
	 * and is refused while saves keep failing.
	 */
	localRecipeStartMachine(action: RunAction): Promise<string | null> {
		return this.localRecipeRunnerAction(action);
	}

	/** Back, Redo or Mark done; the core's refusal (it changed nothing) is returned as its message. */
	localRecipeRunnerAction(action: RunAction): Promise<string | null> {
		return this.#recipeTap((recipe) => this.#recipeAnswer(recipe.action(this.#recipeNow(), action, this.#startProfiles(action))));
	}

	/**
	 * Set Steam step `stepId` to other milk, or another time, for this cup;
	 * `null` goes back to the recipe's (#1207). Never the person's own steam
	 * time. An empty `runId` is the picked recipe's before Start: it waits for
	 * the arm. The core's refusal changed nothing and is returned as its message.
	 */
	async setSteamStep(runId: string, stepId: string, set: SteamSetTo | null): Promise<string | null> {
		const refused = await this.#recipeTap((recipe) => this.#recipeAnswer(recipe.setSteamStep(this.#recipeNow(), runId, stepId, set)));
		// The "This cup" chip lists it (#1494).
		await this.refreshCup();
		return refused;
	}

	/**
	 * Stored recipe `doc` with this cup's values in it, for Brew's Save
	 * (#1390); null when it isn't the armed one, or none of them is its steps'.
	 */
	recipeToSave(doc: unknown): QuickSaveRecipe | null {
		// What it reads in the core: the run, this cup, and the Steam step.
		void [this.localRecipeView, this.resolvedCup, getSteamMilkStore().view];
		try {
			return this.localRecipe?.toSave(doc) ?? null;
		} catch {
			return null;
		}
	}

	/** As {@link recipeToSave}, with what the cup that is Done was made with (#1494): the Done line's Save. Null for nothing to save. */
	recipeDoneSave(doc: unknown): QuickSaveRecipe | null {
		try {
			return this.localRecipe?.toSaveDone(doc) ?? null;
		} catch {
			return null;
		}
	}

	/**
	 * Brew's Save stored `doc`, or its Undo put it back: this cup keeps its
	 * values and the next one is `doc`. The core's refusal changed nothing
	 * and is returned as its message.
	 */
	async recipeSaved(doc: unknown, shotProfiles: Record<string, unknown>, cup: unknown, undo = false): Promise<string | null> {
		const refused = await this.#recipeTap((recipe) => this.#recipeAnswer(recipe.saved(this.#recipeNow(), doc, shotProfiles, cup, undo)));
		await this.refreshCup();
		await this.refreshStopTargets();
		return refused;
	}

	/** Take a shot out of the run; the core's refusal (it changed nothing) is returned as its message. */
	async detachLocalRecipeShot(action: RunAction, shotId: string): Promise<string | null> {
		const refused = await this.#recipeTap((recipe) => recipe.detach(this.#recipeNow(), action, shotId)?.refused ?? null);
		// Its curve is no longer this run's.
		if (refused === null && this.shotRecipeRun === action.runId) this.shotRecipeRun = null;
		return refused;
	}

	// ---- CoreOutput plumbing ----------------------------------------------

	/**
	 * Fold a `CoreOutput` into the state, then run its commands — the single
	 * funnel every notification and action passes through. Mirrors the Android
	 * shell's `onCoreOutputJson` (minus the JSON parse, which the core facade
	 * already does): events first, then commands, both in order.
	 *
	 * On a `ShotCompleted` event it also snapshots the just-finished shot into
	 * the persistent `lib/history` store — the core itself does not keep shot
	 * history, so the shell records its own. The `ShotCompleted` fold keeps the
	 * buffered `shotTelemetry` series intact, so reading `state.current` right
	 * after the fold yields the complete series to persist.
	 */
	/**
	 * Bind flow calibration's store to this core (#674), once the ledger is
	 * seeded: it reads the core's view, runs its actions through
	 * {@link applyCoreOutput}, and names profiles from the library.
	 */
	startFlowCalibration(): void {
		getFlowCalStore().bind({
			core: this.core,
			apply: (out) => this.applyCoreOutput(out),
			nameOf: (id) => getProfileStore().get(id)?.name ?? 'a profile',
			replaying: () => this.replayFiber !== null,
			scaleConnected: () => this.state.current.scaleState === 'ready'
		});
	}

	/** Bind the milk probe's answer to this core (#857): at boot, and after a panic reset. */
	startMilkProbe(): void {
		getMilkProbeStore().bind({
			ui: () => this.state.current,
			setTarget: (targetC) =>
				void this.core
					.setMilkStopTarget(targetC)
					.then((out) => this.applyCoreOutput(out))
					.catch((e: unknown) => this.state.log(`Milk probe: its stop wasn't set: ${describeError(e)}`))
		});
	}

	/**
	 * Seed the steam calibration and bind its store to this core (#848): at
	 * boot, and after a panic reset.
	 */
	async startSteamMilk(): Promise<void> {
		await seedSteamCalibration(this.core);
		// A fresh core starts with the feature on and learning off.
		await this.applySteamFromMilk(getSettingsStore().current.steamFromMilk);
		await this.core.setSteamLearnFromStops(getSettingsStore().current.steamLearnFromStops);
		await getSteamMilkStore().bind({
			core: this.core,
			apply: (out) => this.applyCoreOutput(out),
			replaying: () => this.replayFiber !== null
		});
	}

	/** Fold a core tick's output. During a replay the replay's core ticks, and
	 *  its writes aren't for the live devices (a replayed press on a sleeping
	 *  DE1 turns the scale's display off a second later). */
	private applyTick(output: CoreOutput): void {
		this.applyCoreOutput(this.#replaying ? { ...output, commands: [] } : output);
		// A recipe's step moves on with no pick of its own.
		this.behind.check();
	}

	/** `replayed`: the output of a replayed notification. It fills the screen
	 *  but writes nothing, and a scale press in it gives no feedback of its own. */
	private applyCoreOutput(output: CoreOutput, ordered?: OrderedCompletion[], replayed = false): void {
		if (this.#recipeOutputs.has(output)) return;
		if (this.localRecipe && !ordered && output.events.some((e) => e.type === 'ShotCompleted')) {
			this.#recipeFailed = true;
			throw new Error('Unordered local recipe completion');
		}
		this.#coreRecovery.check();
		for (const event of output.events) {
			// Stash the prior error text so we can detect a `null → text`
			// transition into an `Error*` substate after the fold below.
			const priorMachineError = this.state.current.machineError;
			// The state on screen until now, for the screensaver (null after connect).
			const priorMachineState = this.state.current.machineStateName;
			const priorProbe = this.state.current.milkProbe?.status;
			this.state.applyEvent(event);
			if (event.type === 'ShotFrameChanged') {
				const { weightUnit: weight, pressureUnit: pressure } = getSettingsStore().current;
				this.state.patch({ shotSteps: this.core.runningShotSteps({ weight, pressure }) });
			}
			// "Stop now", where Crema can't stop the steam itself (X57): the
			// hand brews' "stop pouring" cue, if their sounds are on.
			if (
				event.type === 'MilkProbe' &&
				event.content.view.status === MilkProbeStatus.StopNow &&
				priorProbe !== MilkProbeStatus.StopNow &&
				this.replayFiber === null
			) {
				playBrewCue('boundary');
			}
			this.#saverEvent(event, priorMachineState);
			// Flow calibration (#674): refresh its view, save the ledger.
			getFlowCalStore().onEvent(event);
			// Steam from milk weight (#848): its view, and the calibration's saves.
			getSteamMilkStore().onEvent(event);
			if (event.type === 'ShotStartProgress') this.state.patch({ shotStarting: true });
			if (event.type === 'ShotStartEnded') this.onShotStartEnded(event.content.end, event.content.message ?? null);
			if (event.type === 'StartNotice') {
				// No scale for a shot that stops on weight: non-blocking — the
				// stop-at-weight arms mid-shot if the scale connects.
				toast.action(event.content.notice.message, 'Connect', () => void this.connectScale());
			}
			if (event.type === 'WaterFollowChanged') this.#waterFollowRev++;
			if (event.type === 'GroupHeadStartUnchecked') {
				// A shot started on the machine skipped the app-only steps that
				// applied: one non-blocking banner, until the shot ends or a tap.
				this.showGroupHeadBanner(event.content.notices.map((n) => n.message));
			}
			if (event.type === 'WakeAt') {
				// The core waits for a time (the profile-download guard, …):
				// tick it then.
				this.wake.arm(event.content.at_ms);
			}
			if (event.type === 'MachineRequestRefused') {
				this.#setFlowAsked(false);
				toast.error(machineRequestRefusalText(event.content.state, event.content.reason));
			}
			if (event.type === 'StartHint') {
				// #808, #811: the machine may be waiting for its group-head
				// press: a quiet hint, nothing to retry.
				toast.info(event.content.message, 6000);
			}
			if (event.type === 'FlowNotEntered') {
				this.#setFlowAsked(false);
				// #653: the app's steam / water / flush never began. A recipe's
				// Start offers no Try again: the runner's Start is its retry,
				// through the core's admission (#1057).
				if (event.content.retry) this.#offerFlowRetry(event.content.state, event.content.message);
				else {
					this.#dropFlowRetry();
					toast.info(event.content.message, 8000);
				}
			}
			if (event.type === 'MachineStateChanged' && event.content.state === 'Idle' && !this.#replaying) {
				void this.de1.subscribeForModel();
			}
			if (event.type === 'MachineStateChanged' && isAppStartedFlow(event.content.state)) {
				// #653: a flow began (a late entry, or one at the group head):
				// a Try again now would bounce it through Idle — take it down.
				this.#setFlowAsked(false);
				this.#dropFlowRetry();
			}
			if (event.type === 'StopNotHonoured') {
				// The machine ignores Crema's stop: the user must press it.
				toast.error(event.content.message, 15_000);
			}
			if (event.type === 'CancelledWaterStopped') toast.info(event.content.message, 8000);
			if (event.type === 'WakeExpired') toast.info(event.content.message, 6000);
			if (event.type === 'MachineRequestHeld') {
				// The user's request waits for the profile to load (up to 3 s).
				toast.info(REQUEST_HELD_TEXT, 2500);
			}
			if (event.type === 'MachineRequestDropped') {
				toast.info(machineRequestDropText(event.content.state, event.content.reason), 6000);
			}
			if (event.type === 'GrinderReady') {
				this.grinder.onReady();
				this.#linkConnectedGrinder(event.content.info.model);
			}
			if (event.type === 'GrinderLinkDead') this.grinder.presumeDead(event.content.reason);
			if (event.type === 'ThermometerReady') this.thermometer.onReady();
			if (event.type === 'ThermometerLinkDead') {
				this.thermometer.presumeDead(event.content.device_id, event.content.reason);
			}
			if (event.type === 'MilkLeadChanged' && !this.#replaying) {
				void this.core
					.milkLeadJson()
					.then(saveMilkLead)
					.catch(() => undefined);
			}
			if (
				event.type === 'MmrValue' &&
				event.content.register === MmrRegister.MachineModel &&
				!this.#replaying
			) {
				// A Bengle's own sample, for its wired milk probe (#854).
				this.de1.onMachineModel(event.content.value);
			}
			// The firmware is confirmed: what it accepts replaces what was read
			// at identify, before the firmware was known (#687).
			if (event.type === 'GrinderCapabilitiesChanged') {
				this.#patchGrinder({ capabilities: event.content.capabilities });
			}
			if (event.type === 'ScaleConfig' && event.content.firmware != null) {
				// Some capabilities (a Bookoo's auto-stop, power-off and
				// keep-awake) depend on the firmware the scale has just
				// reported: read them again.
				if (event.content.role === ScaleRole.Dose) void this.#refreshDoseScaleCapabilities();
				else void this.#reloadScaleCapabilities();
			}
			if (event.type === 'GrinderFollowChanged') {
				getGrinderFollow().update(event.content.follow, this.core.followedGrinderId());
			}
			if (event.type === 'FollowGrind') this.#followGrind(event.content.grind, event.content.announce);
			if (event.type === 'GrindCompleted') this.#suggestAfterGrind(event.content.session);
			if (event.type === 'GrinderUnsupported') {
				// No retry this session, until the user connects again.
				this.#userTookOver.grinder = true;
				this.grinder.unsupported(event.content.firmware, event.content.minimum);
			}
			if (event.type === 'DoseScaleLinkDead') {
				// As the cup scale's: drop it at the transport so its reconnect
				// loop recovers it.
				this.doseScale.presumeDead(event.content.reason);
			}
			if (event.type === 'ScaleLinkDead') {
				// The core presumed the scale link dead (silent past the grace,
				// or writes failing): drop it so the reconnect loop recovers it.
				this.scale.presumeDead(event.content.reason);
			}
			if (event.type === 'MachineErrorChanged') {
				const nextMachineError = this.state.current.machineError;
				if (nextMachineError !== null && nextMachineError !== priorMachineError) {
					// Edge-triggered: only the entry into an error fires — the
					// core emits one event per change, and holds the spurious
					// ErrorNoAc blip back entirely, so a heating machine never
					// pages anyone. A persistent error does not re-fire.
					this.fireWebhook('machineError', {
						errorText: nextMachineError,
						machineState: event.content.state,
						subState: event.content.substate
					});
				}
			}
			if (event.type === 'Telemetry') {
				// Water accumulation (E1): the core counts the water — espresso
				// and hot water only, gap-capped (`counted_ml`); the shell keeps
				// the persisted total. Replayed telemetry must never advance the
				// REAL water-filter / descale counters (review #35).
				const counted = event.content.counted_ml;
				if (counted != null && counted > 0 && this.replayFiber === null) {
					getMaintenanceStore().addCountedMl(counted);
				}
			}
			if (event.type === 'ShotCompleted') {
				// Persist the learned SAW drip model — a weight-stopped shot
				// just added a training sample in the core. Never a replay's
				// (#697): its model isn't this device's.
				void saveSawModel(this.core, { replaying: this.replayFiber !== null }).catch(() => undefined);
			}
			if (
				(event.type === 'CupChanged' || event.type === 'CupEnded') &&
				this.replayFiber === null
			) {
				// This cup changed (#662): save it, and read the next cup again.
				// The core's Undo is of this end now, not the one offered.
				if (event.type === 'CupEnded' && event.content.reason !== 'reset') this.#dropCupUndo();
				if (event.type === 'CupChanged' && !this.localRecipe?.attributed) {
					void this.core
						.cupJson()
						.then(saveCup)
						.catch(() => undefined);
				}
				void this.refreshCup();
				void this.refreshStopTargets();
			}
			if (event.type === 'StoreSelection' && this.replayFiber === null) {
				// A recipe's prepared Shot step (§3.6): store its profile key and
				// the run's recipe key; the core already holds the profile.
				getBrewSelectionStore().adoptStored(event.content.stored);
				// The core's desired profile is now that one: a later pick's
				// Undo goes back to it, never to the one before the recipe.
				const profileId = event.content.stored.activeProfileId;
				if (profileId) this.#desiredProfileId = profileId;
				void this.refreshCup();
				void this.refreshStopTargets();
			}
			if (event.type === 'WarmupModelChanged' && this.replayFiber === null) {
				// A warm-up was learned (#671): save the blob, device-local.
				void this.core
					.warmupModelJson()
					.then(saveWarmupModel)
					.catch(() => undefined);
			}
			if (event.type === 'TimeToReady') {
				this.onTimeToReady(event.content.view);
			}
			if (event.type === 'ScaleReading') {
				// Low-battery warning (issue #29): one toast per connection
				// the first time the scale's battery reads at or below the
				// threshold, so it can be charged before it dies mid-shot.
				const batt = this.state.current.scaleBattery;
				if (batt !== null && batt <= SCALE_LOW_BATTERY_PCT && !this.scaleLowBatteryWarned) {
					this.scaleLowBatteryWarned = true;
					toast.info(`Scale battery low (${batt}%) — charge it soon`);
				}
			}
			if (event.type === 'WaterLow') {
				// The core's low-water monitor (#33 follow-up): once per dip
				// below the user's threshold, re-armed on a refill, a threshold
				// change or a new link. Shown in the user's tank unit.
				const left =
					getSettingsStore().current.waterLevelUnit === 'percent'
						? `${waterTankPercent(event.content.level)}%`
						: `${Math.round(event.content.ml)} ml`;
				toast.info(`Water low — ${left} left, refill soon`);
			}
			if (event.type === 'MmrValue' && event.content.register === MmrRegister.SerialNumber) {
				// Decent's stolen-machine list: fetched at most daily, cached,
				// failures silent — a missing list just means no notice.
				const serial = event.content.value;
				void isSerialStolen(serial).then((stolen) => {
					if (this.state.current.de1MachineInfo[MmrRegister.SerialNumber] === serial) {
						this.stolenSerial = stolen;
					}
				});
			}
			if (event.type === 'SawAutoZeroed') {
				// The guard trusted the settled cup and re-tared in software —
				// SAW keeps working on the net weight.
				toast.info(
					`Scale re-zeroed on the fly — ${Math.round(event.content.offset_g)} g was on it`
				);
			}
			if (event.type === 'SawSuppressedUntaredCup') {
				// Untared-cup guard (Decenza weightprocessor.cpp:242-253) —
				// tell the user WHY stop-at-weight went quiet this shot.
				toast.info(
					`Stop-at-weight off for this shot — the scale wasn't tared (${Math.round(event.content.weight_g)} g on it)`
				);
			}
			if (event.type === 'ScaleButtonPressed' && !replayed) {
				getScaleButtonFeedback().pressed(event.content.button);
				// A Decent Scale reports its buttons only after its first
				// press: read the capabilities again until they say so.
				if (this.state.current.scaleCapabilities?.buttons == null) void this.#reloadScaleCapabilities();
			}
			if (event.type === 'DoseScaleButtonPressed' && !replayed) {
				getScaleButtonFeedback().pressed(event.content.button, ScaleRole.Dose);
				// As the brew scale's: a Decent says so only now.
				if (this.state.current.doseScale.capabilities?.buttons == null) void this.#refreshDoseScaleCapabilities();
			}
			if (event.type === 'ScaleButtonAction') this.#onScaleButtonAction(event.content, replayed);
			if (event.type === 'TareRefusedMidShot') {
				// The core dropped a tare that landed mid-pour rather than
				// obeying it (geota/crema#50) — otherwise the Tare control just
				// looks broken.
				this.sayTareRefused();
			}
			if (event.type === 'TareRefusedHotWater') {
				// The same, while hot water pours (#1120).
				toast.info(
					'Tare ignored — hot water is pouring. Taring now would lose the weight poured so far.'
				);
			}
			if (event.type === 'MachineStateChanged' && event.content.state === 'Espresso') {
				// A shot the link-down grace let go, still pulling after the reconnect.
				machineInEspresso();
			}
			if (event.type === 'ShotStarted') {
				this.replayOnGraph = replayed;
				const run = this.localRecipeView;
				this.shotRecipeRun = runArmedOrLive(run) ? (run?.runId ?? null) : null;
				// Until its completion is committed, a reload would lose it.
				shotStarted();
				// The dose scale, grinder and thermometer wait to connect while it runs.
				if (!this.#replaying) holdAccessories(accessoryShotHoldMaxMs());
				// The last shot's scale-button stop mark goes with it.
				getScaleButtonFeedback().shotStarted();
				// A machine-button shot can start under the empty-bag prompt: it
				// hides at once, still pending, and shows when the machine is free.
				setBagPromptMachine(true, this.state.current.machineStateName);
				// Mark the shot's start so ShotCompleted can slice the raw BLE
				// capture (with a lead-in) for the IndexedDB capture store.
				// Use the core's most-recent notification timestamp rather
				// than `performance.now()`: the rolling capture buffer is
				// keyed in whatever timebase the caller hands the core, and
				// during replay that's the replay file's original
				// timestamps. Falling back to wall clock here would put the
				// slice bounds in a different timebase than the buffer's
				// entries, missing every byte. The `?? performance.now()`
				// guard covers the rare path where ShotStarted somehow folds
				// before any notification has reached the core.
				this.shotStartedAtMs =
					this.core.lastNotificationAtMs ?? performance.now();
				// Populate the ActiveShot store with the live shell's view
				// of the user's intent. Replay populates it itself before
				// the events fire, so when a replay's `ShotStarted` event
				// arrives the store is already set — we leave it alone.
				// See docs/49-replay-architecture-activeshot.md §3.
				if (!getActiveShotStore().isActive) {
					getActiveShotStore().set(this.buildLiveActiveShot());
				}
			}
			if (event.type === 'MaintenanceProgress' && event.content.cold_workaround) {
				this.onColdMaintenanceProgress(
					event.content.phase,
					event.content.state,
					event.content.failure
				);
			}
			if (event.type === 'ProfileUploadCompleted') {
				// Fire `profileUploaded` webhook — the core gives us the
				// title; the dose / yield come from the active profile in
				// the library (the same profile we just uploaded). `null`
				// for fields the library cannot resolve.
				{
					const profiles = getProfileStore();
					const activeProfile = profiles.activeId
						? profiles.get(profiles.activeId)
						: undefined;
					this.fireWebhook('profileUploaded', {
						profileName: event.content.title,
						profileId: activeProfile?.id ?? null,
						doseG: activeProfile?.dose ?? null,
						yieldG: activeProfile?.yieldOut ?? null
					});
				}
			}
			if (event.type === 'ProfileSyncWarning') {
				// The core's one non-blocking warning per streak of failed
				// profile uploads (it keeps retrying: 3 s, 10 s, then 30 s).
				if (event.content.active) {
					toast.info('Could not load the profile on the DE1 — retrying.', 6000);
					this.state.log('Profile upload to the DE1 failed — the core is retrying.');
				} else {
					this.state.log('Profile upload to the DE1 recovered.');
				}
			}
			if (event.type === 'ShotCompleted' && this.#groupHeadBanner !== null) {
				// The group-head banner lasts until the shot ends.
				dismissToast(this.#groupHeadBanner);
			}
			if (event.type === 'ShotCompleted') {
				if (!this.#replaying) releaseAccessories();
				// Persist the shot's history row, run live-only side effects
				// (bean burn-down, webhook), enqueue the Visualizer push,
				// and persist the capture slice with both META preludes.
				// See `#lib/history/shot-persistence.js` for the whole pipeline.
				try {
					const context: ShotCompletionContext = {
						snapshot: this.state.current,
						shotStartedAtMs: this.shotStartedAtMs,
						lastNotificationAtMs: this.core.lastNotificationAtMs,
						sliceJsonl: (from, to) => this.core.captureSliceJsonl(from, to),
						takeStoredShot: (shotCtx) => this.core.takeStoredShot(shotCtx),
						shotGrind: {
							release: (id) => this.core.releaseShotGrind(id),
							claim: (id) => this.core.claimShotGrind(id)
						},
						fireWebhook: (eventType, payload) => this.fireWebhook(eventType, payload),
						mqttShot: (shot) => getMqttRuntime().noteShot(shot),
						runtime: this.runtime
					};
					if (ordered) {
						ordered.push({ event, context, active: getActiveShotStore().current });
						getActiveShotStore().clear();
					} else commitShotCompletion(event, context);
				} finally {
					if (!ordered) shotFinished();
				}
				// Persist the flow-calibration ledger (#673): the commit's
				// `takeStoredShot` just appended the shot's row. Never a
				// replay's: its rows are not this device's.
				void saveFlowCalibration(this.core, { replaying: this.replayFiber !== null }).catch(
					() => undefined
				);
				// Orchestrator-owned timers / snapshot caches still clear
				// here — they're our state, not the persistence module's.
				// `brewParamsAtShotStart` cleared AFTER the commit call so
				// the at-shot-start META build inside the commit (which
				// reads from the ActiveShot store, not from this snapshot
				// directly) can't race a clear.
				this.shotStartedAtMs = null;
				this.brewParamsAtShotStart = null;
			}
		}
		// The profile writes of this output form one batch: a header write
		// supersedes every earlier upload's queued writes (#2 N2).
		const batch = this.#profileWrites.begin(output.commands, startedUploadId(output.events));
		if (this.#profileWrites.unnamed(batch)) this.state.log(UNNAMED_PROFILE_BATCH_LOG);
		// An apply's grinder frames (one message per output) share one gate.
		const applyGate = output.commands.some((c) => c.type === 'WriteGrinder' && c.content.apply)
			? this.#grinderApplyGate()
			: null;
		const hub = this.#hubWrites.get(output) ?? null;
		this.#hubWrites.delete(output);
		let hubWrite = false;
		const lost = this.#lostCommands(output);
		const stops = this.#stopGeneration;
		const writes: Promise<void>[] = [];
		for (const command of output.commands) {
			const forHub: boolean =
				hub !== null &&
				!hubWrite &&
				command.type === 'WriteCharacteristic' &&
				command.content.target === WriteTarget.De1RequestedState;
			hubWrite ||= forHub;
			writes.push(this.executeCommand(command, batch, applyGate, forHub ? hub : null, lost.of(command)));
		}
		if (writes.length > 0) {
			void Promise.allSettled(writes).then((ends) => {
				lost.settle(stops !== this.#stopGeneration);
				// A command's own failure still surfaces as before.
				for (const end of ends) if (end.status === 'rejected') throw end.reason;
			});
		}
		// Nothing to write after all: the hub hears it wasn't sent.
		if (hub !== null && !hubWrite) hub.settle(false);
	}

	/** Apply the output of a command the person asked for, called `what` in the
	 *  message that says it was lost ({@link LostCommand}); the core names a
	 *  machine-state request. */
	#applyAsked(output: CoreOutput, what: string | null = null): void {
		this.#asked.set(output, what);
		this.applyCoreOutput(output);
	}

	/** Who hears what became of `output`'s writes: one result per device, for
	 *  what the person asked for, or for a start the core sends on its own. */
	#lostCommands(output: CoreOutput): { of(c: Command): LostCommand | undefined; settle(stopped: boolean): void } {
		const asked = this.#asked.get(output);
		const requested = output.commands.find(
			(c) => c.type === 'WriteCharacteristic' && c.content.target === WriteTarget.De1RequestedState
		);
		const byDevice = new Map<string, LostCommand>();
		return {
			of: (c) => {
				const device = c.type === 'WriteScale' ? 'scale' : c.type === 'WriteDoseScale' ? 'dose scale' : c.type === 'WriteCharacteristic' ? 'DE1' : null;
				if (device === null) return undefined;
				// Not of the settings that go with a start: the core sends them again.
				const what =
					asked ??
					(c === requested && c.type === 'WriteCharacteristic'
						? lostRequestName(c.content.data[0], asked !== undefined)
						: undefined);
				if (what === undefined) return undefined;
				const lost = byDevice.get(device) ?? new LostCommand(what, device, (text) => toast.info(text, 6000));
				byDevice.set(device, lost);
				return lost;
			},
			settle: (stopped) => {
				for (const [device, lost] of byDevice) {
					// The Stop that came after a start took its place.
					if (!(device === 'DE1' && requested !== undefined && stopped)) lost.settle();
				}
			}
		};
	}

	/**
	 * The gate for one apply message's grinder frames (#1099 review): when
	 * its first frame reaches the head of the grinder's queue, Devices ›
	 * Grinder's switch must still be on and Brew must still have the pick's
	 * bag, or its recipe and grinder (#861). It decides once for the whole message; held back, nothing of it
	 * goes and the core frees the grinder's request slot.
	 */
	#grinderApplyGate(): () => boolean {
		let decided: boolean | null = null;
		return () => {
			if (decided !== null) return decided;
			const owner = this.#grinderApplyFor;
			decided =
				getSettingsStore().current.grinderApplySettings !== false &&
				owner !== null &&
				(owner.recipeId == null
					? this.shotSelections().bean?.beanId === owner.beanId
					: ownedByBrew(owner, this.brewPicks));
			if (!decided) {
				this.state.log('Grinder: setting write held back (the switch is off or the pick changed)');
				void this.core
					.grinderWriteWithheld()
					.then((out) => this.applyCoreOutput(out))
					.catch((e: unknown) => this.state.log(`Grinder: withheld write: ${describeError(e)}`));
			}
			return decided;
		};
	}

	/**
	 * Build an `ActiveShotData` from current shell state — the active
	 * library bean, the active profile (for dose + name) and the pre-tap
	 * Quick Sheet snapshot. Called at `ShotStarted` to populate the
	 * in-flight context the Brew screen shows.
	 *
	 * The replay path populates `ActiveShot` directly from `parsed.meta`
	 * and never invokes this helper — so live-store reads are scoped
	 * exclusively to live shots.
	 */
	private buildLiveActiveShot(): ActiveShotData {
		const library = getBeanStore();
		const activeBean = library.activeBean;
		const activeRoaster = activeBean?.roasterId
			? library.getRoaster(activeBean.roasterId)
			: null;
		const beanSnapshot = snapshotFromBean(activeBean, activeRoaster);

		const profiles = getProfileStore();
		const activeProfile = profiles.activeId
			? profiles.get(profiles.activeId)
			: undefined;

		const snapshot = this.state.current;
		const profileName = snapshot.activeProfileName ?? activeProfile?.name ?? null;
		const dose = activeProfile?.dose ?? null;
		// A start at the group head has no Quick Sheet snapshot: record the
		// dial the DE1 was given instead.
		const brewParams =
			this.brewParamsAtShotStart ?? (activeProfile ? this.pushedBrewParams(activeProfile) : null);

		// The bag, profile, grinder and grind the shot records are the core's,
		// frozen at its own shot start from `setShotSelections` (REVIEW-CORE
		// H3); this snapshot is for the Brew screen and the capture's META.
		return {
			bean: beanSnapshot,
			profileName,
			dose,
			brewParams: brewParams ? { ...brewParams } : null,
			source: 'live'
		};
	}

	/** What Brew has selected now, for the core to freeze at shot start (reactive). */
	private shotSelections(): ShotSelections {
		const library = getBeanStore();
		const bag = library.activeBean;
		const snap = snapshotFromBean(bag, bag?.roasterId ? library.getRoaster(bag.roasterId) : null);
		const profiles = getProfileStore();
		const profile = profiles.activeId ? profiles.get(profiles.activeId) : undefined;
		const grinder = library.activeGrinder;
		return {
			bean: snap ? toCoreShotBean(snap) : undefined,
			profileId: profile?.id,
			profileName: profile?.name,
			grinderId: grinder?.id,
			grinderName: grinder?.name.trim() || undefined,
			grind: grindView({ bag, grinder, brewGrind: getBrewGrind().value }).recorded ?? undefined
		};
	}

	/**
	 * The shot-start snapshot for a shot the app did not start (the group
	 * head): the next cup as the core resolves it (#662) — what the DE1 was
	 * given — or, before the first read, `profile` bare.
	 */
	private pushedBrewParams(profile: CremaProfile): ShotStartBrewParams {
		const cup = this.resolvedCup;
		const run = cup ? null : effectiveCremaProfile(profile, {});
		const settings = getSettingsStore().current;
		return {
			yieldTarget: cup ? cup.yieldG.value : (run?.yieldOut ?? profile.yieldOut),
			brewTemp: cup ? cup.brewTemp.value : (run?.brewTemp ?? profile.brewTemp),
			preinfuseTarget: cup ? cup.preinf.value : preinfusionSeconds(run ?? profile),
			stopOnWeight: settings.stopOnWeight,
			autoTare: settings.autoTareOnShotStart
		};
	}

	/**
	 * Fire a webhook for `eventType` with `payload`, gated on the user's
	 * settings (`webhookEnabled`, a non-empty `webhookUrl`, and the
	 * matching `webhookEvents.<eventType>` toggle).
	 *
	 * Fire-and-forget — the caller does not await, the response is
	 * discarded, and any error (network, abort) lands as a log line in
	 * the BLE debug panel instead of surfacing to the user. No retries;
	 * if the user's endpoint is down, that's their problem.
	 *
	 * Sent with `mode: 'no-cors'` so it reaches endpoints that don't
	 * return CORS headers (most webhook receivers). Two consequences,
	 * both intentional: (1) no-cors only permits a "safelisted"
	 * Content-Type, so we send `text/plain` — the body is still a JSON
	 * string the receiver can `JSON.parse`, just not labelled
	 * `application/json`; endpoints that *require* that header AND lack
	 * CORS (e.g. Discord) are unreachable from any browser regardless.
	 * (2) The response is opaque, so status is unreadable — fine here
	 * since we discard it.
	 *
	 * The "Send test" button in Advanced → Webhooks uses
	 * {@link sendTestWebhook} instead, which surfaces the outcome.
	 */
	private fireWebhook(eventType: string, payload: object): void {
		// Delegated to the `Webhooks` service (T-23): it owns the same gating
		// (enabled + non-empty URL + per-event toggle), the no-cors `text/plain`
		// delivery, and the never-fail posture. `runFork` is detached fire-and-
		// forget — same as the old `void fetch()`. No-op when there's no runtime.
		// (Observability change per plan T-15: a delivery failure is now an
		// `Effect.logError` rather than a BLE-debug-panel line.)
		this.runtime?.runFork(Effect.flatMap(Webhooks, (w) => w.fire(eventType, payload)));
	}

	/**
	 * Send a one-shot test webhook to the configured URL and return a
	 * human-readable outcome the `AdvancedSection` test button surfaces
	 * inline.
	 *
	 * Tries a normal (CORS) request first so it can report a real HTTP
	 * status when the endpoint supports CORS. If that's blocked — the
	 * common case, since most receivers send no CORS headers — it retries
	 * with `mode: 'no-cors'`, exactly how {@link fireWebhook} delivers
	 * live events. The opaque retry can't be inspected, so success there
	 * means "dispatched without a network/CSP error"; delivery itself
	 * can't be confirmed from the browser, which the message says plainly.
	 */
	async sendTestWebhook(): Promise<{ ok: boolean; message: string }> {
		// Delegated to `Webhooks.sendTest` (T-23): same CORS-first → opaque-
		// fallback ladder + readable outcome. `runPromise` is safe (the service's
		// error channel is `never`).
		if (this.runtime === null) return { ok: false, message: 'App runtime unavailable.' };
		const url = getSettingsStore().current.webhookUrl;
		return this.runtime.runPromise(Effect.flatMap(Webhooks, (w) => w.sendTest(url)));
	}

	/**
	 * Run one core `Command`.
	 *
	 * `WriteScale` → write the bytes to the scale (manual tare, auto-tare, and
	 * every config write all surface here). `WriteCharacteristic` → route to
	 * the DE1 manager, which maps the `WriteTarget` to its GATT UUID and
	 * dispatches the bytes. The write-side wiring per target lives in
	 * `web/src/lib/ble/de1.ts:uuidForWriteTarget`; targets with no UUID
	 * mapping are dropped with a status log.
	 */
	/**
	 * The flash let go of the link: run what a reconnect skipped while it held
	 * it (the identity reads, the settings sweep, after which the core's
	 * profile sync uploads). The identity reads go first, like Android's
	 * `afterFirmwareRelease`: the core refused them during the hold, and the
	 * flash changed the build.
	 */
	private afterFirmwareRelease(): void {
		if (this.state.current.de1State !== 'ready') return;
		void this.de1.readMachineInfo();
		this.sweep.onDe1State('ready');
		// No presence poke here: the idle-sleep timer (#139) pokes on real
		// activity only, and the core pinned its countdown while the flash
		// held the DE1, so it starts over from this release.
	}

	/** What the shell knows for the firmware-flash preconditions. */
	private async firmwareConditions(): Promise<FlashShellConditions> {
		const de1State = this.state.current.de1State;
		return {
			connected: de1State === 'ready' || de1State === 'subscribing',
			ready: de1State === 'ready',
			// The core tracks guided brews itself (its recipe run).
			guidedBrewActive: false,
			powerOk: await readPowerOk()
		};
	}

	private async executeCommand(
		command: Command,
		batch: ProfileWriteBatch | null = null,
		applyGate: (() => boolean) | null = null,
		hub: HubWrite | null = null,
		lost?: LostCommand
	): Promise<void> {
		switch (command.type) {
			case 'WriteScale': {
				const data = new Uint8Array(command.content.data);
				// Log the outgoing write so the on-screen event log shows the
				// whole ff12 round-trip — the write, then the scale's response.
				const hex = [...data].map((b) => b.toString(16).padStart(2, '0')).join('');
				this.state.log(`→ scale write ${hex}`);
				await this.scale.writeScale(data, lost);
				break;
			}
			case 'WriteDoseScale': {
				const data = new Uint8Array(command.content.data);
				const hex = [...data].map((b) => b.toString(16).padStart(2, '0')).join('');
				this.state.log(`→ dose scale write ${hex}`);
				await this.doseScale.writeScale(data, lost);
				break;
			}
			case 'WriteGrinder':
				// The connect program writes the handshake itself; anything else
				// the core sends goes to the grinder in order.
				await this.grinder.writeGrinder(
					new Uint8Array(command.content.data),
					command.content.apply ? applyGate : null
				);
				break;
			case 'Stop':
				// The core says this is a stop: the urgent lane, ahead of the
				// queue, one at a time. Every machine-state write queued before
				// it is dropped as it reaches the head of the queue.
				this.#stopGeneration++;
				await this.#stopLane.stop();
				break;
			case 'CancelStop':
				this.#stopLane.cancel();
				break;
			case 'ReadState':
				// A stop not honoured: read the state back in case its report
				// was lost.
				await this.de1.readState();
				break;
			case 'WriteCharacteristic': {
				// A profile write goes out only while its upload is the live one
				// and none of its earlier writes failed — checked when it reaches
				// the head of the GATT queue, since every command of an output is
				// queued at once (#2 N2).
				const profileBatch = isProfileWriteTarget(command.content.target) ? batch : null;
				let skipped = false;
				// A packet that changes the steam timeout (#847) goes out only
				// while the DE1 is still Idle on this connection when it reaches
				// the head of the queue; the core hears the outcome below.
				const idleOnly = command.content.target === WriteTarget.De1ShotSettingsWhenIdle;
				const idleLink = this.#de1Link;
				// A Sleep queued while the DE1 rested or slept (the idle timer,
				// the schedule, the button) goes out only if it still does on
				// this connection when the Sleep reaches the head of the queue:
				// a shot started at the group head while it waited behind
				// another write is never slept (#1104 review 1). One asked
				// while the machine works is the user's own, and goes as asked.
				const sleep =
					command.content.target === WriteTarget.De1RequestedState &&
					command.content.data.length === 1 &&
					command.content.data[0] === REQUESTED_SLEEP &&
					SLEEP_FROM.has(this.state.current.machineStateName ?? '');
				// The guard held it: surely not written (else the outcome is
				// unknown, #1095).
				let held = false;
				const stateGuard =
					profileBatch !== null
						? () => {
								skipped = !this.#profileWrites.mayWrite(profileBatch);
								return !skipped;
							}
						: idleOnly
							? () => {
									held =
										this.state.current.machineStateName !== 'Idle' || idleLink !== this.#de1Link;
									return !held;
								}
							: sleep
								? () => {
										const ok =
											SLEEP_FROM.has(this.state.current.machineStateName ?? '') &&
											idleLink === this.#de1Link;
										if (!ok) this.state.log('Sleep not sent: the DE1 is busy now');
										return ok;
									}
								: undefined;
				// A machine-state write queued before a Stop is dropped (X60).
				const requested = command.content.target === WriteTarget.De1RequestedState;
				const stopGeneration = this.#stopGeneration;
				// A hub's power write (#828): still authorized, and the DE1 still
				// where it was, by the latest report this link delivered, which
				// can be ahead of the core's (a shot started at the machine).
				const hubGuard =
					hub === null
						? null
						: () => {
								if (!hub.authorized()) {
									this.state.log('Hub power write dropped: commands went off or the broker link went');
									return false;
								}
								const latest = this.de1.latestMachineStateByte();
								const ok = latest !== null && (hub.wake ? HUB_WAKE_FROM : HUB_SLEEP_FROM).has(latest);
								if (!ok) this.state.log(`Hub power write dropped: the DE1 reports state ${latest ?? 'none'} now`);
								return ok && idleLink === this.#de1Link;
							};
				// A request the core prepared (a wake, a sleep, the water after a
				// shot): the core admits this write as it leaves the queue, once.
				const admission = requested ? (command.content.token ?? null) : null;
				const guard = requested
					? () => {
							if (stopGeneration !== this.#stopGeneration) {
								this.state.log(`Machine-state write ${command.content.data[0]} dropped: a Stop came after it`);
								return false;
							}
							if (hubGuard !== null && !hubGuard()) return false;
							if (stateGuard && !stateGuard()) return false;
							// Last: the core counts what it admits as written.
							if (
								admission !== null &&
								!this.core.acceptRequest(
									admission,
									performance.now(),
									this.de1.latestMachineStateByte(),
									this.de1.stateBehind || this.scale.inputBehind
								)
							) {
								this.state.log(`Machine-state write ${command.content.data[0]} dropped: the DE1 moved on`);
								return false;
							}
							return true;
						}
					: stateGuard;
				// The result is recorded inside the queued step (`settled`), so a
				// failure stops this batch before its next write checks the guard.
				let outcome: ProfileWriteOutcome | null = null;
				const settled =
					profileBatch === null
						? undefined
						: (written: boolean) => {
								outcome = this.#profileWrites.settle(profileBatch, written);
							};
				const data = new Uint8Array(command.content.data);
				const hex = [...data].map((b) => b.toString(16).padStart(2, '0')).join('');
				if (profileBatch === null || this.#profileWrites.mayWrite(profileBatch)) {
					this.state.log(`→ DE1 write ${command.content.target} ${hex}`);
				}
				const delivered = await this.de1.writeCharacteristic(
					command.content.target,
					data,
					guard,
					settled,
					lost
				);
				hub?.settle(delivered);
				// A Bengle's wake-schedule push lands once all its writes did.
				if (command.content.target === WriteTarget.De1MmrWrite) {
					this.applyCoreOutput(await this.core.onMmrWriteResult(data, delivered));
				}
				if (idleOnly && command.content.token !== undefined) {
					this.applyCoreOutput(
						delivered || held
							? await this.core.shotSettingsWriteResult(command.content.token, delivered)
							: await this.core.shotSettingsWriteUnknown(command.content.token)
					);
				}
				if (profileBatch !== null) {
					if (skipped) break;
					// A skip before the queue (no link, firmware lock) never reached
					// the step: settle it here.
					outcome ??= this.#profileWrites.settle(profileBatch, delivered);
					if (outcome === 'failed') {
						// Stop the rest of this upload and fail it now, so the
						// re-upload does not wait for the ack watchdog.
						this.state.log('Profile write failed — stopping this upload');
						// Named by its upload, so a report that lands after a
						// newer upload started leaves that one alone (V3 #1);
						// not sent once superseded (a newer header, or a core
						// rebuilt after a panic, C2 P3-1).
						if (
							profileBatch.uploadId !== null &&
							this.#profileWrites.isCurrent(profileBatch)
						) {
							this.applyCoreOutput(
								await this.core.profileWriteFailed(performance.now(), profileBatch.uploadId)
							);
						}
						break;
					}
					// Superseded between the write and now: its ack must not reach
					// the newer upload.
					if (outcome === 'drop' || !this.#profileWrites.mayWrite(profileBatch)) break;
				}
				// The DE1 does *not* emit Handle Value Notifications on
				// FrameWrite (cuuid_10) — confirmed by the 2026-05-21
				// HCI snoop of a legacy-app session: every write gets only
				// an empty ATT Write Response. The legacy's "frame ack"
				// is its BLE wrapper echoing the written value into a
				// callback for debug logs, not real device traffic.
				//
				// To keep the core's per-frame upload state machine the
				// canonical source of truth without a phantom notification
				// stream, synthesize a De1HeaderAck / De1FrameAck from the
				// data we just wrote — but ONLY when the write succeeded.
				// A failed header or frame write gets no ack, so the core
				// fails the upload rather than report a half-written
				// profile as loaded (cohort review 02 P0-2).
				const ack = profileWriteAck(command.content.target, delivered);
				// Named by its upload, so the core drops it if a newer upload
				// started meanwhile (round-2 V1 P3-1).
				if (ack !== null && profileBatch?.uploadId != null) {
					const ackOut = await this.core.onProfileWriteAck(
						ack,
						new Uint8Array(command.content.data),
						performance.now(),
						profileBatch.uploadId
					);
					this.applyCoreOutput(ackOut);
				}
				break;
			}
			default: {
				// Every command the core can send has a case: a new one fails
				// the build here instead of being dropped, a stop above all.
				const unhandled: never = command;
				this.state.log(`Unknown core command dropped: ${JSON.stringify(unhandled)}`);
			}
		}
	}

	// ---- DE1 actions ------------------------------------------------------

	/**
	 * Connect a DE1 — call from a button handler (Web Bluetooth gesture).
	 *
	 * The shared `eventLog` is deliberately *not* cleared here: it is shared
	 * between DE1 and scale events, so wiping it on a DE1 connect would discard
	 * in-progress scale entries. None of `connectDe1` / `disconnectDe1` /
	 * `connectScale` / `disconnectScale` touches the log — a single device's
	 * lifecycle never erases the other device's history.
	 */
	async connectDe1(): Promise<void> {
		if (refuseConnect()) return;
		this.#launch.cancel('de1');
		this.#userTookOver.de1 = true;
		this.state.patch({ ...CLEARED_DE1_READOUT });
		await this.de1.connect();
	}

	/**
	 * Cancel the maintenance cycle the core is following (Settings → Water's
	 * Cancel) — drops a request held for preheat on old firmware, or asks a
	 * running cycle to stop.
	 */
	async cancelMaintenance(): Promise<void> {
		this.applyCoreOutput(await this.core.cancelMaintenance());
	}

	/**
	 * The core loaded its 1 °C cold-maintenance profile (old firmware, cold
	 * machine). The core's profile sync puts the active profile back once the
	 * cycle is over (Decenza re-uploads it on leaving its descale page); the
	 * shell only reports a failed run.
	 */
	private onColdMaintenanceProgress(
		phase: string,
		state: string,
		failure: MaintenanceFailure | null | undefined
	): void {
		// The cold profile never loaded (or was replaced), so the core did not
		// send the request.
		if (phase === 'Failed') toast.error(maintenanceFailedMessage(state, failure));
	}

	/**
	 * Disconnect the DE1 and clear its readout fields. Every caller is a user
	 * action (rail menu, Settings), so the next launch won't reconnect it.
	 *
	 * While the machine is pouring, asks first: the core says when Crema's
	 * stops need the link (#320). Resolves `false` when the user keeps it.
	 */
	async disconnectDe1(): Promise<boolean> {
		// A core that can't answer (stopped after repeated panics) runs no
		// stops: never let it block the teardown (REVIEW-399 M1).
		const pouring = (await this.core.disconnectNeedsConfirm().catch(() => false)) === true;
		if (pouring && !(await confirmAction({ type: 'disconnectWhilePouring' }, confirmText({ type: 'disconnectWhilePouring' })))) return false;
		this.#launch.cancel('de1');
		// No reconnect on its own this session; the next launch reconnects it (X11).
		this.#userTookOver.de1 = true;
		// Leave the DE1's USB port charging (Decenza
		// `BatteryManager::ensureChargerOn`): smart charging may have
		// switched it off, and nothing would switch it back on once Crema is
		// gone.
		// Not while a firmware flash holds the DE1 (the core refuses it too).
		if (this.state.current.de1State === 'ready' && !(this.firmware?.holdsLink ?? false)) {
			try {
				this.applyCoreOutput(await this.core.setUsbChargerOn(true));
			} catch {
				// Best-effort: the DE1 re-enables its port within ~10 minutes.
			}
		}
		this.sweep.stop();
		await this.de1.disconnect();
		// The user ended the session: the shot can't complete now.
		shotAbandoned();
		// Nor can its context bill the next shot's bag (#320). A shot the
		// reset completed has already taken it.
		if (this.replayFiber === null) getActiveShotStore().clear();
		this.stolenSerial = false;
		this.state.patch(CLEARED_DE1_READOUT);
		return true;
	}

	// ---- Time to ready (#671) ---------------------------------------------

	/** The time to ready last seen, for the Ready transition. */
	#lastTimeToReady: TimeToReadyView | null = null;
	/** The visibility listener that takes the "Ready ·" title prefix off. */
	#readyTitleListener: (() => void) | null = null;

	/**
	 * The firmware left Heating for Ready after a wake: an in-page chime, and
	 * the document title starts "Ready ·" while the tab is hidden, until it
	 * shows again. No system notification on web.
	 */
	onTimeToReady(view: TimeToReadyView): void {
		const ready = becameReady(this.#lastTimeToReady, view);
		this.#lastTimeToReady = view;
		if (!ready || this.replayFiber !== null) return;
		playReadyChime();
		if (typeof document === 'undefined' || !document.hidden) return;
		document.title = readyTitle(document.title, true);
		if (this.#readyTitleListener) return;
		const clear = (): void => {
			if (document.hidden) return;
			document.title = readyTitle(document.title, false);
			document.removeEventListener('visibilitychange', clear);
			this.#readyTitleListener = null;
		};
		this.#readyTitleListener = clear;
		document.addEventListener('visibilitychange', clear);
	}

	// ---- Reconnect on launch ----------------------------------------------

	/** A device reached ready: remember it for the next launch. */
	#rememberConnected(kind: DeviceKind): void {
		this.#userTookOver[kind] = false;
		const id =
			kind === 'de1'
				? this.de1.identity()
				: kind === 'scale'
					? this.scale.identity()
					: kind === 'dose-scale'
						? this.doseScale.identity()
						: kind === 'grinder'
							? this.grinder.identity()
							: this.thermometer.identity();
		if (id === null) return;
		rememberDevice(kind, id);
		if (kind === 'scale' || kind === 'dose-scale') this.scaleAssignmentsVersion++;
		if (kind === 'dose-scale') this.#patchDoseScale({ remembered: true });
	}

	/** A device is connected, being paired or on its way back, at launch too: a reload would drop it. */
	get anyDeviceWanted(): boolean {
		const s = this.state.current;
		const links = [s.de1State, s.scaleState, s.doseScale.state, s.grinder.state, s.thermometer.state];
		return this.scalePairing !== null || links.some(linkWanted) || DEVICE_KINDS.some((kind) => this.#launch.isPending(kind));
	}

	/**
	 * Reconnect the DE1 / scale the user last connected, where the browser
	 * exposes `navigator.bluetooth.getDevices()` (see `#lib/ble/launch-reconnect.js`).
	 * A silent no-op elsewhere. A user Connect / Disconnect meanwhile cancels
	 * the wait for that device.
	 */
	async reconnectLastOnLaunch(
		bluetooth: Bluetooth | undefined = currentBluetooth(),
		/** Only this device (the scale, after a firmware flash). */
		only?: DeviceKind
	): Promise<void> {
		if (this.#disposed) return;
		await this.#launch.run({
			bluetooth,
			isIdle: (kind) => {
				if (only !== undefined && kind !== only) return false;
				if (this.#userTookOver[kind]) return false;
				if (this.scalePairing && (kind === 'scale' || kind === 'dose-scale')) return false;
				// A firmware flash holds scale and grinder connects: they reconnect when it ends.
				if (kind === 'scale' && this.#scaleFlashPause.holdConnect()) return false;
				if (kind === 'dose-scale' && this.#doseScaleFlashPause.holdConnect()) return false;
				if (kind === 'grinder' && this.#grinderFlashPause.holdConnect()) return false;
				if (kind === 'thermometer' && this.#thermometerFlashPause.holdConnect()) return false;
				const s =
					kind === 'de1'
						? this.state.current.de1State
						: kind === 'scale'
							? this.state.current.scaleState
							: kind === 'dose-scale'
								? this.state.current.doseScale.state
								: kind === 'grinder'
									? this.state.current.grinder.state
									: this.state.current.thermometer.state;
				return s === 'idle' || s === 'disconnected' || s === 'failed';
			},
			connect: async (kind, device) => {
				if (kind === 'de1') {
					this.state.patch({ ...CLEARED_DE1_READOUT });
					await this.de1.connectKnown(device);
				} else if (kind === 'scale') {
					await this.scale.connectKnown(device);
				} else if (kind === 'dose-scale') {
					await this.doseScale.connectKnown(device);
				} else if (kind === 'grinder') {
					await this.grinder.connectKnown(device);
				} else {
					await this.thermometer.connectKnown(device);
				}
			},
			onSettled: (kind, outcome) => {
				if (kind !== 'scale' && kind !== 'dose-scale') return;
				if (only !== undefined && only !== kind) return;
				const state = kind === 'scale' ? this.state.current.scaleState : this.state.current.doseScale.state;
				// Still remembered, still down, and the user hasn't taken it over:
				// not found, its connect failed, or the pass was held for now (a
				// chooser open for the other role, a firmware flash).
				const down = state === 'idle' || state === 'disconnected' || state === 'failed';
				const missed = down && !this.#userTookOver[kind] && readLastDevices()[kind] != null;
				if (missed && outcome !== 'unsupported') this.#retryScaleLater(kind, bluetooth);
			}
		});
	}

	/** The next pass for a remembered scale the last one couldn't reach. */
	readonly #scaleRetry: Record<'scale' | 'dose-scale', ReturnType<typeof setTimeout> | null> = {
		scale: null,
		'dose-scale': null
	};

	/**
	 * A remembered scale that was off or out of reach at launch, or whose
	 * first connect failed, is tried again every {@link SCALE_LAUNCH_RETRY_MS}
	 * (Android's 60 s lurk tier), each pass waiting for it to advertise. It
	 * used to get one try per launch (owner report 2026-12-11). The pass
	 * itself skips a scale the user connected, disconnected or forgot since.
	 */
	#retryScaleLater(kind: 'scale' | 'dose-scale', bluetooth: Bluetooth | undefined): void {
		this.#clearScaleRetry(kind);
		if (this.#disposed) return;
		this.#scaleRetry[kind] = setTimeout(() => {
			this.#scaleRetry[kind] = null;
			void this.reconnectLastOnLaunch(bluetooth, kind).catch((e: unknown) => {
				this.state.log(`${kind === 'scale' ? 'Scale' : 'Dose scale'} reconnect failed: ${describeError(e)}`);
			});
		}, SCALE_LAUNCH_RETRY_MS);
	}

	#clearScaleRetry(kind: 'scale' | 'dose-scale'): void {
		const timer = this.#scaleRetry[kind];
		if (timer !== null) clearTimeout(timer);
		this.#scaleRetry[kind] = null;
	}

	// ---- Reconnect kicks --------------------------------------------------

	/**
	 * Reconnect NOW — the tab came back into view (`visibilitychange` /
	 * `pageshow`). For each device whose auto-reconnect loop is waiting out a
	 * backoff or the 60 s lurk (which Chrome throttles in a hidden tab), the
	 * wait is cut short and the ladder resets to the fast burst. A no-op for a
	 * connected device, one the user disconnected, or no device at all;
	 * debounced per device.
	 */
	kickReconnect(trigger: ReconnectTrigger): void {
		const de1 = this.de1.kick(trigger);
		const scale = this.scale.kick(trigger);
		const doseScale = this.doseScale.kick(trigger);
		const grinder = this.grinder.kick(trigger);
		const thermometer = this.thermometer.kick(trigger);
		if (de1 === 'kicked') this.state.log(`DE1: reconnecting now (${trigger})`);
		if (scale === 'kicked') this.state.log(`Scale: reconnecting now (${trigger})`);
		if (doseScale === 'kicked') this.state.log(`Dose scale: reconnecting now (${trigger})`);
		if (grinder === 'kicked') this.state.log(`Grinder: reconnecting now (${trigger})`);
		if (thermometer === 'kicked') this.state.log(`Thermometer: reconnecting now (${trigger})`);
		// A launch reconnect that gave up (or whose advertisement watch the
		// browser stopped while the page was hidden) gets another pass. It
		// skips devices that are connected, connecting, or user-disconnected.
		void this.reconnectLastOnLaunch().catch((e: unknown) => {
			this.state.log(`Reconnect (${trigger}) failed: ${describeError(e)}`);
		});
	}

	/**
	 * Forget the DE1: disconnect, drop it from launch memory, and revoke this
	 * site's Bluetooth permission for it where the browser can.
	 */
	async forgetDe1(): Promise<void> {
		const live = this.de1.bluetoothDevice();
		if (!(await this.disconnectDe1())) return;
		const revoked = await forgetDevice('de1', live, currentBluetooth());
		this.state.log(revoked ? 'DE1 forgotten and its Bluetooth permission revoked' : 'DE1 forgotten');
	}

	/** Forget only the chosen role, and only while idle. */
	async forgetScale(): Promise<void> { await this.#forgetScaleRole('scale'); }
	async forgetDoseScale(): Promise<void> { await this.#forgetScaleRole('dose-scale'); }

	async #forgetScaleRole(role: 'scale' | 'dose-scale'): Promise<void> {
		if (this.scalePairing || this.scaleAssignmentLocked) return;
		const rememberedId = readLastDevices()[role]?.id;
		const text = forgetDeviceText(ForgetKind.Scale);
		const ok = await confirmAction({ type: 'forgetDevice' }, {
			title: text.title,
			message: `${text.body} Where the browser allows, this site's Bluetooth permission for it is removed too.`,
			confirmLabel: text.confirmLabel
		});
		if (!ok || this.scalePairing || this.scaleAssignmentLocked || readLastDevices()[role]?.id !== rememberedId) return;
		this.scalePairing = { role, stage: 'forgetting' };
		try {
			const manager = role === 'scale' ? this.scale : this.doseScale;
			const live = manager.bluetoothDevice();
			await this.#disconnectScaleRole(role);
			await forgetDevice(role, live, currentBluetooth());
			this.scaleAssignmentsVersion++;
			if (role === 'dose-scale') this.#patchDoseScale({ remembered: false });
			this.state.log(`${role === 'scale' ? 'Brew' : 'Dose'} scale forgotten`);
		} finally {
			this.scalePairing = null;
		}
	}

	/** "Retry now" on a reconnecting device. */
	retryReconnect(device: DeviceKind): void {
		const manager =
			device === 'de1'
				? this.de1
				: device === 'scale'
					? this.scale
					: device === 'dose-scale'
						? this.doseScale
						: device === 'grinder'
							? this.grinder
							: this.thermometer;
		if (manager.kick('user-retry') === 'kicked') {
			const label =
				device === 'de1'
					? 'DE1'
					: device === 'scale'
						? 'Scale'
						: device === 'dose-scale'
							? 'Dose scale'
							: device === 'grinder'
								? 'Grinder'
								: 'Thermometer';
			this.state.log(`${label}: reconnecting now (user-retry)`);
		}
	}

	// ---- Milk thermometer (alpha, #854) --------------------------------------
	//
	// Whether it may stop steam is the person's answer (`#lib/steam/probe`,
	// #857): until a yes it is read and recorded only.

	#patchThermometer(patch: Partial<ThermometerView>): void {
		this.state.patch({ thermometer: { ...this.state.current.thermometer, ...patch } });
	}

	/** Connect a milk thermometer — call from a button handler. */
	async connectThermometer(): Promise<void> {
		if (refuseConnect()) return;
		if (this.#thermometerFlashPause.holdConnect()) return;
		this.#launch.cancel('thermometer');
		this.#userTookOver.thermometer = true;
		await this.thermometer.connect();
	}

	/** Disconnect it. A user action: no reconnect this session; the next launch reconnects it (X11). */
	disconnectThermometer(): void {
		this.#launch.cancel('thermometer');
		this.#userTookOver.thermometer = true;
		this.thermometer.disconnect();
		this.#patchThermometer({ model: null, problem: null });
	}

	/** Forget it: disconnect, drop it from launch memory and revoke this site's permission where the browser can. */
	async forgetThermometer(): Promise<void> {
		const live = this.thermometer.bluetoothDevice();
		this.disconnectThermometer();
		const revoked = await forgetDevice('thermometer', live, currentBluetooth());
		this.state.log(
			revoked ? 'Thermometer forgotten and its Bluetooth permission revoked' : 'Thermometer forgotten'
		);
	}

	// ---- Grinder actions ----------------------------------------------------

	/** Connect a grinder (Devices → Grinder) — call from a button handler. */
	async connectGrinder(): Promise<void> {
		if (refuseConnect()) return;
		if (this.#grinderFlashPause.holdConnect()) return;
		this.#launch.cancel('grinder');
		this.#userTookOver.grinder = true;
		await this.grinder.connect();
	}

	/**
	 * Reconnect the grinder that stopped sending data (the card's Reconnect):
	 * the same device, no chooser; the chooser if there is none.
	 */
	async reconnectGrinder(): Promise<void> {
		if (refuseConnect()) return;
		if (this.#grinderFlashPause.holdConnect()) return;
		this.#launch.cancel('grinder');
		this.#userTookOver.grinder = true;
		if (!(await this.grinder.reconnectStalled())) await this.grinder.connect();
	}

	/** Disconnect the grinder. A user action: no reconnect this session; the next launch reconnects it (X11). */
	async disconnectGrinder(): Promise<void> {
		this.#launch.cancel('grinder');
		this.#userTookOver.grinder = true;
		await this.grinder.disconnect();
		this.#patchGrinder({ ...NO_GRINDER, state: this.state.current.grinder.state });
	}

	/**
	 * Forget the grinder: disconnect, drop it from launch memory and its
	 * record link, and revoke this site's Bluetooth permission where the
	 * browser can.
	 */
	async forgetGrinder(): Promise<void> {
		const live = this.grinder.bluetoothDevice();
		const id = this.grinder.identity()?.id ?? this.state.current.grinder.deviceId;
		await this.disconnectGrinder();
		if (id) getGrinderLinkStore().unlink(id);
		const revoked = await forgetDevice('grinder', live, currentBluetooth());
		this.state.log(
			revoked ? 'Grinder forgotten and its Bluetooth permission revoked' : 'Grinder forgotten'
		);
	}

	/** The record link last given to the core (`undefined` = none yet). */
	#pushedGrinderLink: string | null | undefined = undefined;

	/** Give the core the connected grinder's record link (`null` = none). */
	#pushGrinderLink(linked: string | null): void {
		this.#pushedGrinderLink = linked;
		void this.core
			.setGrinderLink(linked)
			.then((out) => {
				this.applyCoreOutput(out);
				getGrinderFollow().setFollowed(this.core.followedGrinderId());
			})
			.catch((e: unknown) => this.state.log(`Grinder: link update failed: ${describeError(e)}`));
	}

	/**
	 * The live grinder record this device's connected grinder (`deviceId`,
	 * the connected one by default) is linked to; else `null`. Reactive: the
	 * link store, the connected device and the library.
	 */
	#linkedGrinderId(deviceId = this.state.current.grinder.deviceId): string | null {
		if (!deviceId) return null;
		const id = getGrinderLinkStore().linkOf(deviceId);
		const record = id ? getBeanStore().getGrinder(id) : null;
		return record && isLiveGrinder(record) ? record.id : null;
	}

	/**
	 * "Pause following" for this session (owner decision 3), or resume: the
	 * stepper comes back, and resuming takes the grinder's value again.
	 */
	async setGrinderFollowPaused(paused: boolean): Promise<void> {
		getGrinderFollow().setPaused(paused);
		this.applyCoreOutput(await this.core.setGrinderFollowPaused(paused));
		getGrinderFollow().setFollowed(this.core.followedGrinderId());
	}

	/**
	 * A bag pick's grinder settings (`BagSelection.grinderApply`): the core
	 * sends them once every hold has cleared; its `GrinderApply` events
	 * drive Brew's grind note.
	 */
	async grinderApply(target: GrinderApplyTarget): Promise<void> {
		this.#ownGrinderApply(target);
		this.applyCoreOutput(await this.core.grinderApply(target));
	}

	/**
	 * Recipe `id` was picked (#861): the pick's one submission to the core,
	 * which sends its settings, says why not, or has nothing to say, and
	 * cancels what the pick before left waiting.
	 */
	async grinderPickRecipe(id: string, origin: PickOrigin): Promise<void> {
		// A replay's core has no grinder. Moving off a recipe is told to the
		// live one when it's back.
		if (this.#replaying) return;
		const library = getBeanStore();
		const doc = getRecipeStore().doc(id);
		try {
			const pick = doc
				? recipeGrinderPick({
						doc,
						origin,
						bag: library.activeBean,
						grinders: library.allGrinders,
						activeGrinderId: library.activeGrinderId
					})
				: {};
			this.#ownGrinderApply(
				pick.target ?? { recipeId: id, beanId: '', grinderId: library.activeGrinderId }
			);
			// Before the pick, so it goes out now and not a reading later.
			this.core.setBrewRecipe(this.brewPicks.recipeId, library.activeGrinder?.presetId ?? null);
			this.applyCoreOutput(await this.core.grinderPickRecipe(pick));
		} catch (e) {
			this.state.log(`Grinder: recipe settings failed: ${describeError(e)}`);
		}
	}

	/** The next `GrinderApply` is `owner`'s; another pick's message ends here. */
	#ownGrinderApply(owner: GrinderApplyOwner): void {
		const was = this.#grinderApplyFor;
		this.#grinderApplyFor = owner;
		const same =
			was?.recipeId === owner.recipeId && was?.beanId === owner.beanId && was?.grinderId === owner.grinderId;
		if (!same) this.state.patch({ grinderApply: null });
	}

	/** What Brew has selected. Reactive. */
	get brewPicks(): BrewPicks {
		const library = getBeanStore();
		return {
			beanId: library.activeBeanId,
			grinderId: library.activeGrinderId,
			recipeId: getBrewSelectionStore().runnerRecipe?.id ?? null
		};
	}

	/** The grind note's Undo: put back what the last apply changed. */
	async undoGrinderApply(): Promise<void> {
		this.applyCoreOutput(await this.core.grinderApplyUndo());
	}

	/**
	 * What the connected grinder is set to now (Brew's Save, the bag
	 * editor's "Use the grinder's current settings"), or `null`.
	 */
	grinderLiveSettings(): GrinderSyncSettings | null {
		return this.core.grinderLiveSettings();
	}

	/**
	 * What grinder record `grinderId`'s grinder is set to now: the live
	 * settings while the connected grinder is linked to it, else `null`.
	 */
	grinderSettingsFor(grinderId: string | null | undefined): GrinderSyncSettings | null {
		if (!grinderId || this.#linkedGrinderId() !== grinderId) return null;
		return this.grinderLiveSettings();
	}

	/**
	 * The connected grinder's presets (its export on this connection) while
	 * it is linked to grinder record `grinderId`, else `null`.
	 */
	grinderPresetsFor(grinderId: string | null | undefined): readonly GrinderPreset[] | null {
		if (!grinderId || this.#linkedGrinderId() !== grinderId) return null;
		return this.state.current.grinder.presets;
	}

	/** The pick whose grinder settings the last apply was for, or `null`. */
	get grinderApplyFor(): GrinderApplyOwner | null {
		return this.#grinderApplyFor;
	}
	#grinderApplyFor = $state.raw<GrinderApplyOwner | null>(null);

	/**
	 * Following: Brew's grind takes the grinder's steady value (§5.2); a
	 * reconnect that changed it says so.
	 */
	#followGrind(grind: string, announce: boolean): void {
		getBrewGrind().set(grind);
		if (!announce) return;
		const grinder = getBeanStore().activeGrinder;
		const where = grinder ? ` from your ${grinder.name}` : ' from the grinder';
		toast.info(`Grind ${formatGrind(grind, grinder?.scale ?? null)}${where}`, 4000);
	}

	/**
	 * A grind on the connected grinder while another record is Brew's
	 * (decision 4): suggest it, never switch on our own.
	 */
	#suggestAfterGrind(session: GrindSession): void {
		const follow = getGrinderFollow().view;
		if (session.kind !== 'Grind' || follow.status !== FollowStatus.Suggest || !follow.grinder_id) return;
		const record = getBeanStore().getGrinder(follow.grinder_id);
		if (!record || !isLiveGrinder(record)) return;
		const id = record.id;
		toast.action(`You ground on ${record.name}`, `Use ${record.name}`, () => void selectGrinder(id));
	}

	#patchGrinder(patch: Partial<ConnectedGrinderView>): void {
		this.state.patch({ grinder: { ...this.state.current.grinder, ...patch } });
	}

	/**
	 * The grinder answered: find its record (§6.1). One unlinked record of its
	 * model is linked at once, with a message; the rest (several candidates,
	 * none, an archived link) is offered on Devices → Grinder.
	 */
	#linkConnectedGrinder(model: string): void {
		const deviceId = this.grinder.identity()?.id;
		if (!deviceId) return;
		const links = getGrinderLinkStore();
		const found = resolveGrinderLink({
			deviceId,
			model,
			grinders: getBeanStore().allGrinders,
			links: links.links
		});
		if (found.kind !== 'auto') return;
		links.link(deviceId, found.grinder.id);
		toast.info(`Linked to your ${found.grinder.name}`, 4000);
		this.state.log(`Grinder linked to ${found.grinder.name}`);
	}

	// ---- Scale actions ----------------------------------------------------

	/** Pair an empty role or reconnect the exact remembered device. */
	async connectScale(): Promise<void> { await this.#connectScaleRole('scale', false); }
	async connectDoseScale(): Promise<void> { await this.#connectScaleRole('dose-scale', false); }
	/** Deliberately replace the remembered assignment; chooser cancellation preserves it. */
	async chooseAnotherScale(role: 'scale' | 'dose-scale'): Promise<void> {
		await this.#connectScaleRole(role, true);
	}

	/** Revalidate the request after the asynchronous browser chooser or identity lookup. */
	#canSelectScale(role: 'scale' | 'dose-scale', expectedId?: string): boolean {
		if (this.scalePairing?.role !== role || this.#selectionBaseline?.role !== role) return false;
		if (expectedId === undefined) {
			return !this.scaleAssignmentLocked && (readLastDevices()[role]?.id ?? null) === this.#selectionBaseline.id;
		}
		return this.#isRememberedScale(role, expectedId);
	}

	#isRememberedScale(role: 'scale' | 'dose-scale', expectedId: string): boolean {
		const last = readLastDevices();
		const otherRole = role === 'scale' ? 'dose-scale' : 'scale';
		const otherManager = role === 'scale' ? this.doseScale : this.scale;
		return last[role]?.id === expectedId && last[otherRole]?.id !== expectedId &&
			otherManager.identity()?.id !== expectedId;
	}

	async #connectScaleRole(role: 'scale' | 'dose-scale', replace: boolean): Promise<void> {
		const state = role === 'scale' ? this.state.current.scaleState : this.state.current.doseScale.state;
		const previous = readLastDevices()[role];
		const remembered = replace ? null : previous;
		// Choose another may replace a scale that is still (re)connecting: the
		// chooser's connect drops that attempt first.
		if (this.scalePairing || (!remembered && this.scaleAssignmentLocked) || (!replace && linkWanted(state))) return;
		if (refuseConnect()) return;
		if ((role === 'scale' ? this.#scaleFlashPause : this.#doseScaleFlashPause).holdConnect()) return;
		this.#launch.cancel(role);
		this.#userTookOver[role] = true;
		const manager = role === 'scale' ? this.scale : this.doseScale;
		const token = ++this.#scalePairingToken;
		this.#selectionBaseline = { role, id: previous?.id ?? null };
		this.scalePairing = { role, stage: 'choosing' };
		try {
			const bluetooth = currentBluetooth();
			if (remembered && supportsLaunchReconnect(bluetooth)) {
				this.scalePairing = { role, stage: 'connecting' };
				const known = await bluetooth!.getDevices().then(
					(devices) => devices.find((d) => d.id === remembered.id), () => undefined
				);
				if (this.#scalePairingToken !== token || !this.#canSelectScale(role, remembered.id)) return;
				const currentState = role === 'scale' ? this.state.current.scaleState : this.state.current.doseScale.state;
				if (linkWanted(currentState)) return;
				if (known) {
					await manager.connectKnown(known);
					return;
				}
				this.scalePairing = { role, stage: 'choosing' };
			}
			await manager.connect(remembered?.id);
		} finally {
			if (this.#scalePairingToken === token) {
				this.#selectionBaseline = null;
				this.scalePairing = null;
			}
		}
	}

	/** User disconnect retains the assignment and affects this role only. */
	async disconnectScale(): Promise<void> {
		if (this.#mayDisconnectScaleRole('scale')) await this.#disconnectScaleRole('scale');
	}
	async disconnectDoseScale(): Promise<void> {
		if (this.#mayDisconnectScaleRole('dose-scale')) await this.#disconnectScaleRole('dose-scale');
	}
	/**
	 * No pairing under way, or this role's own connect, which Cancel ends:
	 * the connect is retired at once (its remembered-device lookup may never
	 * answer), so a late answer starts nothing.
	 */
	#mayDisconnectScaleRole(role: 'scale' | 'dose-scale'): boolean {
		const p = this.scalePairing;
		if (!p) return true;
		if (p.role !== role || p.stage !== 'connecting') return false;
		this.#scalePairingToken++;
		this.#selectionBaseline = null;
		this.scalePairing = null;
		return true;
	}
	async #disconnectScaleRole(role: 'scale' | 'dose-scale'): Promise<void> {
		this.#launch.cancel(role);
		this.#userTookOver[role] = true;
		if (role === 'scale') {
			this.clearScaleHeartbeat();
			await this.scale.disconnect();
			this.#clearScaleReadout();
		} else {
			this.#clearDoseScaleHeartbeat();
			await this.doseScale.disconnect();
		}
	}

	/** Hand the core the container library, as stored now. */
	#pushContainers(): void {
		void this.core
			.setContainers(getBeanStore().allContainers)
			.then((out) => this.applyCoreOutput(out))
			.catch((e: unknown) => this.state.log(`Containers: update failed: ${describeError(e)}`));
	}

	/** Brew's recipe as its document: null for a profile, undefined for one that can't be read. */
	#pickedRecipeDoc(): string | null | undefined {
		const { recipeId } = this.brewPicks;
		return recipeId == null ? null : (getRecipeStore().docJson(recipeId) ?? undefined);
	}

	/** The profiles an arm of Brew's recipe would freeze now, by step id, as JSON; null for none picked, or before they are read. */
	#pickedShotProfiles(): string | null {
		const doc = this.#pickedRecipeDoc();
		return doc && getProfileStore().loaded ? JSON.stringify(shotProfiles(doc)) : null;
	}

	/**
	 * What Brew's selection gives the run's Shot steps now, which every Start
	 * brings: a pick just made may still wait its turn, and the Start must not
	 * run the one before it (#1488). None for any other `action`.
	 */
	#startProfiles(action?: RunAction): StartProfiles | undefined {
		if (action && action.action !== RunActionKind.Start && action.action !== RunActionKind.StartMachine) return undefined;
		const recipeId = this.localRecipeView?.recipeId;
		const doc = recipeId && getProfileStore().loaded ? getRecipeStore().docJson(recipeId) : null;
		return recipeId && doc ? { recipeId, shotProfiles: shotProfiles(doc) } : undefined;
	}

	/** The recipe whose typed dose went into a copy, about to be left for it. */
	#brewDoseSavedAway: string | null = null;

	/** Save wrote recipe `id`'s typed dose into a copy (#1215): the pick that follows offers no Undo of it. */
	brewDoseSavedAway(id: string | null): void {
		this.#brewDoseSavedAway = id;
	}

	/** The recipe the core was last told is on Brew; undefined before it was told. */
	#pushedRecipeId: string | null | undefined = undefined;

	/** Hand the core Brew's recipe; one that can't be read says nothing. */
	#pushPickedRecipe(doc: string | null | undefined, profiles: string | null): void {
		if (doc === undefined) return;
		const before = this.#pushedRecipeId;
		const { recipeId } = this.brewPicks;
		this.#pushedRecipeId = recipeId;
		const saved = before != null && this.#brewDoseSavedAway === before;
		if (before !== recipeId) this.#brewDoseSavedAway = null;
		void this.core
			.setPickedRecipe(doc, profiles)
			.then((out) => {
				this.applyCoreOutput(out);
				// The typed dose shows only beside its own recipe.
				void this.refreshCup();
				for (const e of out.events) {
					// Leaving a recipe ends what was set for its hand brew (#1215) and its
					// shot (#1494), and picking one ends the profile's.
					if (e.type !== 'CupEnded' || saved || before === undefined || before === recipeId) continue;
					const store = getProfileStore();
					const name = recipeId ? getRecipeStore().doc(recipeId)?.name : store.activeId ? store.get(store.activeId)?.name : '';
					this.#offerPickedCupUndo(String(name ?? ''), { ended: e.content.ended, brewG: e.content.brew_g, steam: e.content.steam }, () => {
						if (before === null) getBrewSelectionStore().clearRecipe();
						else getBrewSelectionStore().pickRecipe(before);
					});
				}
			})
			.catch((e: unknown) => this.state.log(`Picked recipe not handed to the core: ${describeError(e)}`));
	}

	/**
	 * Drop the vessel shown on `role`'s scale once the core has none: a
	 * disconnect clears it there and reports nothing. A link that only dropped
	 * keeps it, for when the scale is back.
	 */
	#syncVessel(role: ScaleRole): void {
		if (this.state.current.vessels[role].source === null || this.core.activeVessel(role) !== null) return;
		this.state.patch({ vessels: { ...this.state.current.vessels, [role]: NO_VESSEL } });
	}

	/** Pick the vessel on `role`'s scale by hand, or none with `null` (#670). */
	async pickContainer(role: ScaleRole, containerId: string | null): Promise<void> {
		this.applyCoreOutput(await this.core.pickContainer(role, containerId));
	}

	/** The steady weight on `role`'s scale, or null while it moves (the Containers sheet). */
	steadyWeightG(role: ScaleRole): number | null {
		return this.core.steadyWeightG(role);
	}

	/** Tare the dose scale through the core (`tare_dose_scale`). */
	async tareDoseScale(): Promise<void> {
		this.#applyAsked(await this.core.tareDoseScale(), 'the tare');
	}

	/** Brew's "Pause following" / "Resume following" (for this session). */
	async setDoseFollowPaused(paused: boolean): Promise<void> {
		this.applyCoreOutput(await this.core.setDoseFollowPaused(paused));
	}

	/**
	 * The one-scale offer's "Use 18.3 g as dose": the core takes the cup
	 * scale's steady weight as this cup's dose, if the offer still holds.
	 */
	async useCupWeightAsDose(): Promise<void> {
		this.applyCoreOutput(await this.core.useCupWeightAsDose(performance.now(), Date.now()));
	}

	/**
	 * Which scale Brew's one weight tile follows now (the core's
	 * `weight_chip`, display only). `recipeRun`: a run is live.
	 * `asksTare`: Brew says "Lift the cup or tare to start on the pour".
	 */
	weightChip(recipeRun: boolean, asksTare = false): WeightChipShows {
		try {
			return this.core.weightChip(performance.now(), recipeRun, asksTare).shows;
		} catch {
			return WeightChipShows.Scale;
		}
	}

	/**
	 * "Fill Brew's dose" on the Dose card: off, the dose scale only shows a
	 * weight. Device-local (not a setting), re-applied at launch.
	 */
	async setDoseFillBrew(on: boolean): Promise<void> {
		// Kept only once the core took it: a refused local recipe input
		// leaves the stored choice and the core as they were.
		const output = await this.core.setDoseFillEnabled(on);
		writeJson(DOSE_FILL_KEY, on);
		this.#patchDoseScale({ fillBrew: on });
		this.applyCoreOutput(output);
	}

	/**
	 * "Tare a dosing cup" (#1526): the core tares one it recognizes on the dose
	 * scale. Device-local (not a setting), re-applied at launch.
	 */
	async setDoseCupTare(on: boolean): Promise<void> {
		await this.core.setDoseCupTareEnabled(on);
		writeJson(DOSE_CUP_TARE_KEY, on);
		this.#patchDoseScale({ tareCup: on });
	}

	/**
	 * "Avoid Auto when dosing": the core switches the dose scale out of its
	 * automatic mode when it connects, and now if it is connected. Device-local
	 * (not a setting), re-applied at launch.
	 */
	async setDoseAvoidAuto(on: boolean): Promise<void> {
		const output = await this.core.setDoseAvoidAutoEnabled(on);
		writeJson(DOSE_AVOID_AUTO_KEY, on);
		this.#patchDoseScale({ avoidAuto: on });
		this.applyCoreOutput(output);
	}

	/** Show a setting of `role`'s scale as the user just set it. */
	#showScaleSetting(role: ScaleRole, cup: Partial<UiSnapshot>, dose: Partial<DoseScaleSettings>): void {
		if (role === ScaleRole.Dose) {
			this.#patchDoseScale({ settings: { ...this.state.current.doseScale.settings, ...dose } });
		} else this.state.patch(cup);
	}

	/** What `role`'s scale can do, or null. */
	#scaleCapsOf(role: ScaleRole): ScaleCapabilities | null {
		return role === ScaleRole.Dose ? this.state.current.doseScale.capabilities : this.state.current.scaleCapabilities;
	}

	/** Resume only the exact remembered role, rechecking after flash teardown. */
	async #resumeScaleAfterFlash(role: 'scale' | 'dose-scale', device: BluetoothDevice | null): Promise<void> {
		const state = role === 'scale' ? this.state.current.scaleState : this.state.current.doseScale.state;
		const manager = role === 'scale' ? this.scale : this.doseScale;
		if (this.scalePairing || this.#userTookOver[role] || manager.heldForFirmwareFlash || linkWanted(state)) return;
		if (device && this.#isRememberedScale(role, device.id)) await manager.connectKnown(device);
		else await this.reconnectLastOnLaunch(currentBluetooth(), role);
	}

	#patchDoseScale(patch: Partial<DoseScaleView>): void {
		this.state.patch({ doseScale: { ...this.state.current.doseScale, ...patch } });
	}

	/**
	 * Read the dose scale's capabilities (its buttons, for the Dose card) and
	 * start its keep-alive at the cadence they give (none for most scales),
	 * as the cup scale's. Writes go out only while it is ready.
	 */
	async #refreshDoseScaleCapabilities(): Promise<void> {
		this.#clearDoseScaleHeartbeat();
		const caps = await this.core.doseScaleCapabilities().catch(() => undefined);
		this.#patchDoseScale({ capabilities: caps ?? null });
		const intervalMs = caps?.heartbeat_interval_ms ?? null;
		if (intervalMs == null || intervalMs <= 0) return;
		this.#clearDoseScaleHeartbeat();
		this.#doseScaleHeartbeatId = setInterval(() => {
			if (this.state.current.doseScale.state !== 'ready') return;
			void this.core
				.doseScaleHeartbeat()
				.then((output) => this.applyCoreOutput(output))
				.catch(() => undefined);
		}, intervalMs);
	}

	#clearDoseScaleHeartbeat(): void {
		if (this.#doseScaleHeartbeatId !== null) {
			clearInterval(this.#doseScaleHeartbeatId);
			this.#doseScaleHeartbeatId = null;
		}
	}

	/** Clear every scale-derived field (a disconnect). */
	#clearScaleReadout(): void {
		this.scaleLowBatteryWarned = false;
		this.state.patch({
			scaleWeight: null,
			scaleFlow: null,
			scaleTimer: null,
			scaleCapabilities: null,
			scaleVolume: DEFAULT_SCALE_VOLUME,
			scaleStandby: DEFAULT_SCALE_STANDBY,
			scaleFlowSmoothing: false,
			scaleAutoStop: null,
			scaleAutoStopFor: {},
			scaleAntiMistouch: false,
			scaleActiveMode: null,
			scalePowerOn: null,
			scaleOfferedModes: null,
			scaleBattery: null,
			scaleName: null,
			scaleModel: null,
			scaleFirmware: null,
			scaleSerial: null
		});
	}

	/**
	 * Read the connected scale's capabilities from the core and fold them in,
	 * capturing the advertised name. Called once the core identifies the
	 * scale; the screen gates config controls on the result. Mirrors the
	 * Android shell's `refreshScaleCapabilities`.
	 *
	 * Also (re)arms the Decent-Scale heartbeat clock when the connected scale
	 * is a Decent Scale — the LCD enable packet that the core's auto-policy
	 * sends on the next DE1 Idle transition arms a heartbeat-required flag on
	 * the scale; without periodic heartbeats the LCD goes back to sleep.
	 */
	private async refreshScaleCapabilities(advertisedName: string, label: string): Promise<void> {
		const caps = await this.core.scaleCapabilities();
		this.state.patch({ scaleCapabilities: caps ?? null, scaleName: advertisedName, scaleModel: label });
		this.armScaleHeartbeat(caps?.heartbeat_interval_ms ?? null);
	}

	/**
	 * Re-read the capabilities after the scale reports its firmware, which
	 * some of them depend on. The heartbeat clock is re-armed only when its
	 * cadence changed, so a repeated serial reply doesn't reset it.
	 */
	async #reloadScaleCapabilities(): Promise<void> {
		if (this.state.current.scaleCapabilities == null) return;
		const caps = await this.core.scaleCapabilities();
		if (caps == null) return;
		const before = this.state.current.scaleCapabilities?.heartbeat_interval_ms ?? null;
		this.state.patch({ scaleCapabilities: caps });
		const after = caps.heartbeat_interval_ms ?? null;
		if (after !== before) this.armScaleHeartbeat(after);
	}

	/**
	 * Start (or restart) the scale-heartbeat clock when the connected
	 * scale's capability declares a non-null cadence; clear any existing
	 * clock otherwise. The cadence + device identification both live in
	 * the core (`ScaleCapabilities::heartbeat_interval_ms`); the shell
	 * just owns the host clock.
	 */
	private armScaleHeartbeat(intervalMs: number | null): void {
		this.clearScaleHeartbeat();
		if (intervalMs == null || intervalMs <= 0) return;
		this.scaleHeartbeatId = setInterval(() => {
			// Only while the scale is ready: a reconnecting scale can't take the
			// write (Android stops its heartbeat when not READY too).
			if (this.state.current.scaleState !== 'ready') return;
			void this.core
				.scaleHeartbeat()
				.then((output) => this.applyCoreOutput(output))
				.catch(() => {
					// Best-effort; the next interval retries.
				});
		}, intervalMs);
	}

	/** Clear the scale-heartbeat clock if one is running. */
	private clearScaleHeartbeat(): void {
		if (this.scaleHeartbeatId !== null) {
			clearInterval(this.scaleHeartbeatId);
			this.scaleHeartbeatId = null;
		}
	}

	/**
	 * The next cup as the core resolves it (#659, #662): dose, yield, brew
	 * temperature and pre-infusion, each with its source. The one thing Brew
	 * shows; edits go to the core's cup setters below, one value at a time.
	 * `null` until the first read.
	 */
	resolvedCup = $state.raw<ResolvedCup | null>(null);

	/** A capture replay owns the core's shot selections (from start to its end). */
	#replaying = false;
	/** The shot on Brew's graph is a replay's: no earlier one is behind it. */
	replayOnGraph = $state(false);

	/** Settings › Brew defaults, as the core's `BrewDefaults`: the level under a profile. */
	private brewDefaults(): BrewDefaults {
		const s = getSettingsStore().current;
		return {
			doseG: s.defaultDoseG,
			ratio: s.defaultRatio,
			brewTempC: s.defaultBrewTempC,
			preinfusionS: s.defaultPreinfusionS
		};
	}

	/** Seed this cup from its saved blob at boot, then read the next cup. */
	async seedCup(): Promise<void> {
		this.applyCoreOutput(await seedCup(this.core, performance.now()));
		await this.refreshCup();
	}

	/** The profile last made the desired one, for a pick's Undo. */
	#desiredProfileId: string | null = null;

	/**
	 * A pick that cleared this cup's changes says so, with Undo (#662): the
	 * core's line ("Blooming · this cup's 40 g, 94 °C cleared"). Undo puts
	 * the cleared set back and picks the profile before it again, where the
	 * set applies. With nothing cleared the core gives no line.
	 */
	#offerPickUndo(before: string | null, picked: CremaProfile | null, ended: CupChanges): void {
		this.#offerPickedCupUndo(picked?.name ?? '', { ended }, () => getProfileStore().setActive(before));
	}

	/** The core's line for what a pick of `name` cleared, with Undo: the cup, then `pickBack`. */
	#offerPickedCupUndo(name: string, cleared: { ended: CupChanges; brewG?: number; steam?: unknown }, pickBack: () => void): void {
		const s = getSettingsStore().current;
		const { line } = JSON.parse(
			cupClearedLineJson(
				JSON.stringify({
					profileName: name,
					...cleared,
					tempUnit: s.tempUnit,
					weightUnit: s.weightUnit
				})
			)
		) as { line: string | null };
		if (line === null) return;
		// What was picked before comes back only with its cup: past the window,
		// or after a change since, Undo brings nothing back and the pick stays
		// (#806 review).
		this.offerCupUndo(line, { pickBack });
	}

	/** The offered Undo of this cup's end: its toast, and whether a pick ended it. The core keeps one, so a newer one takes this away. */
	#cupUndo: { toast: number; picked: boolean } | null = null;

	#dropCupUndo(): void {
		const offered = this.#cupUndo;
		this.#cupUndo = null;
		if (offered) dismissToast(offered.toast);
	}

	/**
	 * Offer the core's Undo of what `message` says ended: all of it, or the
	 * core's words when something changed since. While a recipe's shot starts
	 * it waits, offered again. `older` sets back one value of a profile's, which
	 * the core no longer has; never a recipe's (#1494).
	 */
	offerCupUndo(message: string, then: { pickBack?: () => void; older?: () => void } = {}): void {
		this.#dropCupUndo();
		const id = toast.action(message, 'Undo', () => {
			if (this.#cupUndo?.toast === id) this.#cupUndo = null;
			void (async () => {
				const refused = await this.#undoCup();
				if (!refused) then.pickBack?.();
				else if (then.older && !this.cupIsRecipes()) then.older();
				else {
					toast.info(refused.message);
					if (refused.waits) this.offerCupUndo(message, then);
				}
			})();
		});
		this.#cupUndo = { toast: id, picked: then.pickBack !== undefined };
	}

	/** The whole of what the last cup end cleared, or the core's reason why not. */
	async #undoCup(): Promise<CupUndoRefusal | null> {
		const refused = this.core.cupUndoRefusal(performance.now());
		if (!refused) await this.undoCupEnd();
		return refused;
	}

	/** A pick is undone by its own message: the cup it cleared comes back with it (#1494). */
	async undoPickedCup(): Promise<void> {
		if (!this.#cupUndo?.picked) return;
		this.#dropCupUndo();
		await this.#undoCup();
	}

	/** This cup's values are a recipe's one shot's, not a profile's (#1494). */
	cupIsRecipes(): boolean {
		return this.core.cupIsRecipes?.() ?? false;
	}

	/** Read the next cup from the core again, with its chip and ready-card lines. */
	async refreshCup(): Promise<void> {
		try {
			this.resolvedCup = await this.core.resolvedCup(this.brewDefaults());
			const s = getSettingsStore().current;
			this.cupView = await this.core.cupView({
				defaults: this.brewDefaults(),
				grind: this.#cupGrind ?? undefined,
				nowMs: Date.now(),
				tzOffsetMin: -new Date().getTimezoneOffset(),
				tempUnit: s.tempUnit,
				weightUnit: s.weightUnit
			});
		} catch {
			// A core that can't answer keeps the last read.
		}
		// What is read here follows the profile and the recipe, and so does the shot behind the graph.
		this.behind.check();
	}

	/** The "This cup" chip, its list and Brew's ready-card lines (#662), from the core. */
	cupView = $state.raw<CupView | null>(null);
	/** Brew's grind for the cup view, as the dashboard shows it. */
	#cupGrind: CupGrindInput | null = null;

	/** Brew's grind changed (or its bag): the cup view's grind line follows. */
	setCupGrind(grind: CupGrindInput | null): void {
		if (JSON.stringify(grind) === JSON.stringify(this.#cupGrind)) return;
		this.#cupGrind = grind;
		void this.refreshCup();
	}

	/**
	 * Set (`value`) or clear (`null`, ↺) one of this cup's values: the core
	 * normalises it against the profile, the desired profile and the stop
	 * targets follow, and `CupChanged` saves the cup. False when it was refused.
	 */
	async setCupValue(field: CupField, value: number | null): Promise<boolean> {
		const taken = this.#cupTaken(await this.core.setCupValue(field, value, performance.now(), Date.now()));
		await this.refreshCup();
		await this.refreshStopTargets();
		return taken;
	}

	/**
	 * Type this cup's dose for recipe `recipeId`'s hand brew (#1215); `null`
	 * goes back to the weighed one or the recipe's. The core's refusal (the
	 * brew has begun, say) changed nothing and is returned as its message.
	 */
	async setBrewDose(recipeId: string, g: number | null, keepWater?: boolean): Promise<string | null> {
		const out = await this.core.setBrewDose({ recipeId, g, keepWater }, performance.now(), Date.now());
		this.applyCoreOutput(out);
		await this.refreshCup();
		return out.refused ?? null;
	}

	/**
	 * Change the one shot of the recipe on Brew for this cup (#1494), named by
	 * its recipe and step: one value (null goes back), or keep or scale its
	 * yield. The core's refusal changed nothing and is returned as its message.
	 */
	async setRecipeShot(set: Parameters<CremaCore['setRecipeShot']>[0]): Promise<string | null> {
		const out = await this.core.setRecipeShot(set, performance.now(), Date.now());
		this.applyCoreOutput(out);
		await this.refreshCup();
		await this.refreshStopTargets();
		return out.refused ?? null;
	}

	/** An editor of the recipe's dose, yield or milk opened: hot water about to start by itself waits for a Start (#1494). */
	async recipeEditorOpened(): Promise<void> {
		this.applyCoreOutput(await this.core.recipeEditorOpened(performance.now()));
	}

	/** The `g | 1:x` toggle (#662): this cup's yield in `mode`, keeping the number. */
	async setCupYieldMode(mode: YieldMode): Promise<void> {
		this.#cupTaken(await this.core.setCupYieldMode(mode, this.brewDefaults(), performance.now(), Date.now()));
		await this.refreshCup();
		await this.refreshStopTargets();
	}

	/** Reset all of this cup's changes (with Undo through {@link undoCupEnd}). */
	async resetCup(): Promise<boolean> {
		const taken = this.#cupTaken(await this.core.resetCup(performance.now()));
		await this.refreshCup();
		await this.refreshStopTargets();
		return taken;
	}

	/** Apply a cup change's output. False when a recipe's shot has started and the core refused it, which is said (#1494). */
	#cupTaken(out: CoreOutput): boolean {
		this.applyCoreOutput(out);
		const refused = out.events.length === 0 ? this.cupChangeRefusal() : null;
		if (refused) toast.info(refused);
		return !refused;
	}

	/** Why this cup's dose and yield can't change now (a recipe's shot has started, #1494), or null. */
	cupChangeRefusal(): string | null {
		return this.core.cupChangeRefusal?.() ?? null;
	}

	/** Restore what the last cup end cleared. Whether anything came back:
	 *  past the 30 s window (X20), or after a change since, nothing does. */
	async undoCupEnd(restored?: CremaProfile | null): Promise<boolean> {
		// A Save's Undo puts the profile body back first, so the restored cup
		// isn't judged against the body the Save wrote.
		if (restored !== undefined) {
			this.applyCoreOutput((await this.core.setDesiredProfile(restored, performance.now())).output);
		}
		const out = await this.core.undoCupEnd(performance.now());
		this.applyCoreOutput(out);
		await this.refreshCup();
		await this.refreshStopTargets();
		return out?.events?.some((e) => e.type === 'CupChanged') ?? false;
	}

	/**
	 * A Save wrote this cup's changes to `saved` (the profile as written):
	 * the core ends the cup and makes `saved` the desired profile in one step,
	 * so no target moves in between.
	 */
	async cupSaved(saved: CremaProfile | null): Promise<void> {
		this.applyCoreOutput(await this.core.cupSaved(saved, performance.now()));
		await this.refreshCup();
		await this.refreshStopTargets();
	}

	/**
	 * Tell the core which profile the DE1 should hold: the library `profile`
	 * (`null` = none active), run with this cup's changes, which the core
	 * keeps (a different profile ends them, with Undo). The core's profile
	 * sync uploads it (the shell's only way to put a profile on the DE1) — on
	 * every connect, on a change, coalesced while an upload runs, retried with
	 * backoff, never while the machine is busy. The core ignores a repeat. Any
	 * upload it starts is applied like every other output. Returns the sync's
	 * status.
	 */
	async setDesiredProfile(profile: CremaProfile | null): Promise<ProfileSyncStatus> {
		const before = this.#desiredProfileId;
		const { output, status } = await this.core.setDesiredProfile(profile, performance.now());
		this.#desiredProfileId = profile?.id ?? null;
		this.applyCoreOutput(output);
		for (const e of output.events) {
			if (e.type === 'CupEnded' && e.content.reason === 'profileChanged') {
				this.#offerPickUndo(before, profile, e.content.ended);
			}
		}
		await this.refreshCup();
		// The stop targets and the dot come from the desired profile (§3.10).
		await this.refreshStopTargets();
		return status;
	}

	/** Cancel an in-progress profile upload (emits ProfileUploadFailed{Aborted}). */
	async cancelProfileUpload(): Promise<void> {
		this.applyCoreOutput(await this.core.cancelProfileUpload());
	}

	/**
	 * Pin the AC mains frequency the core's volume integrator uses. Called
	 * by the Advanced settings section whenever the user changes the
	 * "AC mains frequency" select. 50/60 selections go through
	 * `MainsConfirmModal` first; `0` (Auto) does not need confirmation.
	 */
	async setLineFrequencyOverride(hz: 0 | 50 | 60): Promise<void> {
		await this.core.setLineFrequencyOverride(hz);
	}

	/**
	 * Push the whole settings bundle to the core: every settings-driven core
	 * input in one call (`applyCommonSettings` — auto-tare, stop-on-weight,
	 * volume stop, max shot, weight unit, low-water threshold), the steam /
	 * hot-water targets with the hot-water dose ({@link pushSteamHotwater}), the mains
	 * line-frequency override, and the idle-sleep timeout. Runs at start-up and
	 * after every whole-bundle write (the settings store's `onReplaced`: a
	 * backup restore, Restore defaults), so the core never keeps stale values
	 * until a reload. Single edits still use their own setters.
	 */
	pushSettings(): void {
		const s = getSettingsStore().current;
		void this.core.applyCommonSettings(JSON.stringify(settingsToCommon(s)));
		// The steam / hot-water packet's targets and the hot-water dose: a
		// restore that switches to ratio must not leave the old packet for the
		// group-head button.
		void this.pushSteamHotwater();
		void this.core.setLineFrequencyOverride(s.lineFrequencyHz === 50 || s.lineFrequencyHz === 60 ? s.lineFrequencyHz : 0);
		this.idleSleep.configure(s.idleSleepMin);
		void this.applyMachineSchedule(s.machineSchedule);
		this.pushScaleButtons(s.scaleButtons);
	}

	/**
	 * Hand the core the scale-button map (`scale-buttons.md`): at startup,
	 * after a restore (both through {@link pushSettings}) and on every edit
	 * (the settings effect). The core dispatches the presses through it.
	 */
	pushScaleButtons(entries: readonly ButtonMapEntry[]): void {
		try {
			this.core.setScaleButtons(entries);
		} catch (e) {
			this.state.log(`Scale buttons: the core refused the map: ${describeError(e)}`);
		}
	}

	/**
	 * A press of the scale's own button did something (`ScaleButtonAction`):
	 * the pill, the rail pulse and, for a stop, the chart mark. The activity
	 * log line is the `ui-state` fold's.
	 */
	#onScaleButtonAction(content: ButtonActionEvent, replayed: boolean): void {
		const snap = this.state.current;
		const last = snap.shotTelemetry.at(-1);
		getScaleButtonFeedback().action(content, {
			model: snap.scaleModel,
			layout: snap.scaleCapabilities?.buttons,
			showPill: !replayed && getSettingsStore().current.showButtonFeedback !== false,
			shotInProgress: snap.shotInProgress,
			shotElapsedSec: last ? last.elapsed / 1000 : null,
			onSetUp: () => void goto(`${devicesHref('scale')}#scale-buttons`),
			onWake: () => void this.wakeMachine().catch(() => undefined)
		});
	}

	/**
	 * The scheduled wake / sleep (`de1_domain::wake_schedule`). The web runs
	 * it only while this tab is open; a Bengle also gets firmware wake
	 * windows, which work with Crema closed. A wake never changes the
	 * selected profile.
	 */
	async applyMachineSchedule(schedule: MachineSchedule | null): Promise<void> {
		const off: MachineSchedule = { enabled: false, wakes: [], sleeps: [] };
		this.applyCoreOutput(await this.core.setMachineSchedule(schedule ?? off, localNowMs()));
	}

	/**
	 * Tell the core which unit the user wants on the connected scale's
	 * on-scale LCD. The Settings page calls this whenever the
	 * `weightUnit` pref changes.
	 *
	 * The core caches the pref so the Decent Scale and Skale II LCD-enable
	 * auto-policy picks the right wire packet on the next DE1 Idle entry,
	 * and the Eureka Precisa / Solo Barista's set-unit-grams write fires
	 * automatically. To push the new variant *immediately* (rather than
	 * waiting for an Idle re-entry), follow this call with
	 * {@link refreshScaleLcd}.
	 */
	async applyWeightUnitPref(unit: 'g' | 'oz'): Promise<void> {
		await this.core.setWeightUnitPref(unit);
	}

	/**
	 * Tell the core the low-water warning threshold, ml (`null` = the core's
	 * default, `0` = off). The Water settings call this on every change; the
	 * core re-arms the warning.
	 */
	async applyWaterWarnMl(ml: number | null): Promise<void> {
		await this.core.setWaterWarnMl(ml ?? undefined);
	}

	/**
	 * Push the user's "auto-tare on shot start" preference into the core.
	 * The core gates the start-of-shot tare on this latched flag, so
	 * toggling it OFF takes effect on the very next shot — including
	 * GHC-initiated shots that bypass {@link startShot}.
	 */
	async applyAutoTare(enabled: boolean): Promise<void> {
		await this.core.setAutoTare(enabled);
	}

	/**
	 * Push the user's "stop on weight" preference into the core. When
	 * off, SAW never arms even if a target weight is configured.
	 */
	async applyStopOnWeight(enabled: boolean): Promise<void> {
		await this.core.setStopOnWeight(enabled);
		await this.refreshStopTargets();
	}

	/**
	 * Per-shot kill switch for the weight target. Set when the user
	 * toggles the QC yield dot OFF (suppressed=true) or ON
	 * (suppressed=false). The core consults this on every shot start in
	 * addition to {@link applyStopOnWeight}; either flag suppresses.
	 */
	async applyWeightTargetDisabled(disabled: boolean): Promise<void> {
		await this.core.setWeightTargetDisabled(disabled);
		await this.refreshStopTargets();
	}

	/**
	 * Opt into the profile's max-volume stop racing stop-at-weight while a
	 * scale is connected. Off (default) = volume only arms as the no-scale
	 * fallback. Purely core-side — the firmware tail volume stop is never
	 * uploaded, so no profile re-upload is needed.
	 */
	async applyVolumeStopWithScale(enabled: boolean): Promise<void> {
		await this.core.setVolumeStopWithScale(enabled);
		await this.refreshStopTargets();
	}

	/** "Steam from milk weight" (#848). Off puts the user's own steam time back on the DE1. */
	async applySteamFromMilk(enabled: boolean): Promise<void> {
		this.applyCoreOutput(await this.core.setSteamFromMilk(enabled));
	}

	/** Hand the core an edit of "Shot timer on the scale" (#1513). */
	applyScaleTimerModes(modes: readonly ScaleTimerMode[]): void {
		try {
			this.core.setScaleTimerModes(modes);
		} catch (e) {
			this.state.log(`Shot timer on the scale: the core refused it: ${describeError(e)}`);
		}
	}

	/** Opt into stopping on the flow-estimated weight with no scale. Core-side only. */
	async applyFlowEstimateStop(enabled: boolean): Promise<void> {
		await this.core.setFlowEstimateStop(enabled);
		await this.refreshStopTargets();
	}

	/**
	 * Clear the running scale-derived peaks (peak weight + final weight).
	 * The Scale page's "Reset peak" button calls this when the user
	 * wants a fresh measurement window.
	 */
	async resetScalePeaks(): Promise<void> {
		await this.core.resetScalePeaks();
	}

	/**
	 * The live steam clock: how long steam has flowed in the open steam
	 * session at `nowMs` (`performance.now()`), ms — the core's count, which
	 * holds through warm-up and the puff. `null` with no session or a
	 * stopped core.
	 */
	steamSteamingElapsedMs(nowMs: number): number | null {
		try {
			return this.core.steamSteamingElapsedMs(nowMs);
		} catch {
			return null;
		}
	}

	/**
	 * Toggle steam eco mode — the core lowers the idle steam heater after
	 * its eco delay without steaming. The core writes the new steam
	 * settings to the firmware; `applyCoreOutput` dispatches the BLE
	 * commands.
	 */
	async applySteamEcoMode(enabled: boolean): Promise<void> {
		this.applyCoreOutput(await this.core.enableSteamEcoMode(enabled));
	}

	/**
	 * Write the fan-on temperature threshold (°C, clamped 0..=50 by the
	 * core) to the DE1. Re-seeded on every connect — the machine boots
	 * with a low firmware default, so without the seed the fan runs
	 * near-constantly (geota/crema#31).
	 */
	async applyFanThreshold(celsius: number): Promise<void> {
		this.applyCoreOutput(await this.core.setFanThreshold(Math.round(celsius)));
	}

	/**
	 * Toggle the DE1 firmware's two-tap steam stop: first stop tap ends
	 * steam without the wand auto-purge; a second tap purges
	 * (geota/crema#34).
	 */
	async applySteamTwoTapStop(enabled: boolean): Promise<void> {
		this.applyCoreOutput(await this.core.setSteamTwoTapStop(enabled ? 1 : 0));
	}

	/**
	 * Write the machine's OWN refill threshold (raw sensor mm) — the
	 * `WaterLevels` `StartFillLevel`. Below it the DE1 blinks for water and
	 * refuses to pour regardless of what the app shows, so this is the
	 * setting that decides when the machine itself asks for a refill
	 * (geota/crema#47). Re-seeded on every connect, like de1app's
	 * `de1_send_waterlevel_settings` and Decenza's `water/refillPoint`.
	 */
	async applyRefillPoint(mm: number): Promise<void> {
		this.applyCoreOutput(await this.core.setRefillThreshold(mm));
	}

	/**
	 * Push the global max-shot-duration safety guardrail into the core,
	 * in seconds. `0` (or any non-positive value) clears the limit.
	 */
	async applyMaxShotDuration(seconds: number): Promise<void> {
		await this.core.setMaxShotDuration(seconds > 0 ? seconds : undefined);
		await this.refreshStopTargets();
	}

	/**
	 * Re-read the core's stop-target projection into the snapshot.
	 *
	 * The core pushes `StopTargetsArmed` on every change, but only from the
	 * scale-reading and telemetry paths — with nothing connected there is no
	 * beat to ride. Called wherever the shell itself changes an input, which
	 * is the one moment it knows the picture moved (geota/crema#56).
	 */
	async refreshStopTargets(): Promise<void> {
		// Re-reads the hot-water target too (the target yield is the ratio's
		// basis).
		await refreshStopTargetsProjection(this.core);
	}

	/**
	 * Re-emit per-scale unit / LCD packets in the *current* weight unit
	 * for every scale that has a reactive surface tied to the user's
	 * weight-unit pref. Use after {@link applyWeightUnitPref} when the
	 * user wants the on-scale display to switch units immediately.
	 *
	 * Each underlying core method is independently capability-gated, so a
	 * call when (say) a Bookoo is connected dispatches nothing — only the
	 * scale that is currently connected reacts.
	 *
	 * Covers (per PR G): Decent Scale (LCD enable in g/oz), Skale II
	 * (`ED EC` + optional `0x03` enable-grams), Eureka Precisa / Solo
	 * Barista (`SET_UNIT_GRAMS` when the pref is grams), Difluid
	 * Microbalance (`SET_UNIT_GRAMS`), Hiroia Jimmy (toggle-unit if the
	 * scale is currently non-grams — the toggle fires automatically from
	 * the weight-notification path; no manual write here).
	 */
	async refreshScaleLcd(): Promise<void> {
		const unit = getSettingsStore().current.weightUnit;
		// Capability-driven now: one `enableScaleLcd` (handles Decent +
		// Skale) and, on grams, one `setScaleUnitGrams` (handles Eureka /
		// Solo / Difluid). Both reject with `UnsupportedOnHardware` for
		// scales without the capability — caught and silently ignored,
		// since this method is called for whatever scale happens to be
		// connected and a no-op on the wrong shape is intended.
		const ignoreUnsupported = (out: Promise<CoreOutput>) =>
			out.then((o) => this.applyCoreOutput(o)).catch(() => undefined);
		await ignoreUnsupported(this.core.enableScaleLcd(unit));
		if (unit === 'g') {
			await ignoreUnsupported(this.core.setScaleUnitGrams());
		}
	}

	/**
	 * Alias preserved for backwards compatibility: `refreshDecentScaleLcd`
	 * was the PR-F shell entry point, before the same reactive flow was
	 * extended to Skale II + Eureka Precisa + Difluid in PR G. New code
	 * should call {@link refreshScaleLcd}.
	 */
	async refreshDecentScaleLcd(): Promise<void> {
		await this.refreshScaleLcd();
	}

	/** Hand the core an edit of "Turn the scale off when the DE1 sleeps" for `role`. */
	async applyScaleOffOnSleep(role: ScaleRole, enabled: boolean): Promise<void> {
		await this.core.setScaleOffOnSleep(role, enabled);
	}

	/** Power off `role`'s scale. Rejects for a scale without the command
	 *  (its capabilities say so, and no button shows). */
	async powerOffScale(role: ScaleRole = ScaleRole.Cup): Promise<void> {
		this.applyCoreOutput(await (role === ScaleRole.Dose ? this.core.powerOffDoseScale() : this.core.powerOffScale()));
	}

	/** Beep `role`'s scale — a test tone / locate-my-scale ping. */
	async scaleBeep(role: ScaleRole = ScaleRole.Cup): Promise<void> {
		this.applyCoreOutput(await (role === ScaleRole.Dose ? this.core.doseScaleBeep() : this.core.scaleBeep()));
	}

	/**
	 * Commit the mains heater voltage to MMR `0x803834`. **Hardware-damaging
	 * if mis-set** — the caller MUST have gone through `MainsConfirmModal`
	 * first. Only `120` and `230` are accepted; the core throws otherwise.
	 *
	 * Wire-side, the core encodes `volts + 1000` (the firmware's
	 * user-committed marker). The shell does not need to know about
	 * that — pass `120` or `230` straight from the modal's confirmed value.
	 */
	async setHeaterVoltage(volts: 120 | 230): Promise<void> {
		this.#applyAsked(await this.core.setHeaterVoltage(volts), 'the heater voltage');
	}

	/**
	 * Reset 7 DE1 machine settings to factory baseline — fan threshold,
	 * hot-water idle temp, heater phase 1/2 flows, espresso warmup
	 * timeout, refill kit auto mode, and steam purge mode. Mirrors
	 * reaprime's `DELETE /api/v1/machine/settings/reset`. The flow
	 * calibration, profiles, shot history, and app preferences are
	 * untouched; only the DE1's MMR registers change. The Advanced
	 * settings section gates this behind a native `window.confirm`
	 * (blast radius: the user retunes their settings — non-damaging).
	 */
	async resetMachineDefaults(): Promise<void> {
		this.#applyAsked(await this.core.resetMachineDefaults(), 'the reset');
	}

	/**
	 * Set the flush water target temperature, °C — the MMR `FlushTemp`
	 * register (`0x803844`) the firmware holds during a group-flush. Real
	 * write; the brew page's Flush stepper calls this on commit so the
	 * QC value reaches the machine. Wire scale `°C × 10` lives in the
	 * core. No read-back here — the connect-time MMR sweep populates
	 * `de1MachineInfo[FlushTemp]`, and the BrewDashboard's `flushTempC`
	 * derive already prefers the live machine value when present.
	 */
	async setFlushTemp(celsius: number): Promise<void> {
		this.applyCoreOutput(await this.core.setFlushTemp(celsius));
	}

	/**
	 * Push the steam / hot-water targets and the hot-water dose to the core —
	 * the one push for the combined cuuid_0B packet (spec §4), read from the
	 * persisted settings (`hotWaterDose()`, never a view's copy). The core
	 * keeps the packet in step: the volume and timeout come from the dose,
	 * the group target is the effective profile's temperature, and the
	 * fields no one here owns (flags, espresso volume) are kept. Every writer
	 * of these settings ends here: the Quick Sheet, Settings → Steam, and the
	 * whole-bundle writes through {@link pushSettings}.
	 */
	async pushSteamHotwater(): Promise<void> {
		const settings = getSettingsStore();
		const s = settings.current;
		this.applyCoreOutput(
			await this.core.setSteamHotwaterTargets({
				steamTempC: s.qcSteamTempC,
				steamTimeoutS: s.qcSteamTimeS,
				hotWaterTempC: s.qcHotWaterTempC,
				hotWater: settings.hotWaterDose()
			})
		);
		await this.refreshHotWaterTarget();
	}

	/**
	 * The user's steam time (the Steam time steppers, which persist it), sent
	 * as theirs (`set_steam_time`): it wins over a time set from milk weight,
	 * even an equal one (#847, #1095). The other packet fields go through
	 * {@link pushSteamHotwater}.
	 */
	async setSteamTime(seconds: number): Promise<void> {
		this.applyCoreOutput(await this.core.setSteamTime(seconds));
	}

	/**
	 * Re-read the core's hot-water target after an input change of our own:
	 * with nothing connected no output carries its `HotWaterTarget` event.
	 */
	async refreshHotWaterTarget(): Promise<void> {
		setHotWaterTarget(await this.core.hotWaterTarget());
	}

	/** Set the steam flow rate, ml/s — the Quick Sheet Steam→Flow stepper. */
	async setSteamFlow(mlPerS: number): Promise<void> {
		this.applyCoreOutput(await this.core.setSteamFlow(mlPerS));
	}

	/** Set the group-flush timeout, seconds — the Quick Sheet Flush→Time
	 *  stepper. The core's setter takes milliseconds. */
	async setFlushTimeoutS(seconds: number): Promise<void> {
		this.applyCoreOutput(await this.core.setFlushTimeout(Math.round(seconds * 1000)));
	}

	/**
	 * Set the cup-warmer plate temperature — Bengle hardware only.
	 * Celsius is the canonical unit (see docs/25 §7). MMR `CupWarmerTemp`
	 * (`0x803874`). `0` turns the plate off; the firmware ignores the
	 * write on non-Bengle models so the call is safe to gate UI-side
	 * without core-side guards.
	 */
	async setCupWarmerTemp(celsius: number): Promise<void> {
		this.#applyAsked(await this.core.setCupWarmerTemp(celsius), 'the cup warmer’s temperature');
	}

	/**
	 * Start the connected scale's built-in timer (Bookoo today;
	 * capability-gated in the core — a weight-only scale gets a no-op).
	 * Surfaced for manual milk-only sessions where shot-state auto-wiring
	 * doesn't fire.
	 */
	async startTimer(): Promise<void> {
		this.#applyAsked(await this.core.startTimer(), 'the timer start');
	}

	/** Stop the connected scale's built-in timer. */
	async stopTimer(): Promise<void> {
		this.#applyAsked(await this.core.stopTimer(), 'the timer stop');
	}

	/** Reset the connected scale's built-in timer to zero. */
	async resetTimer(): Promise<void> {
		this.#applyAsked(await this.core.resetTimer(), 'the timer reset');
	}

	/**
	 * Result of one file submitted to {@link CremaApp.importShotFile}. The
	 * imported record is the same shape the History page reads from the
	 * shared store; `null` `record` means "couldn't parse" — `message`
	 * carries a human-readable explanation in that case.
	 */
	// (Type alias inline so callers don't need a separate import.)

	/**
	 * Import a shot file into the History store: a Crema `crema/v1` JSONL
	 * history export (web's or Android's, F10) adds every shot not already
	 * there; otherwise a single legacy de1app `.shot` (Tcl-dict) or modern
	 * `.shot.json` (v2) file, the parser picked by file extension: `.json` →
	 * v2, anything else → legacy TCL. Returns the first imported record and
	 * the count on success, or an error string the caller can surface as a
	 * toast.
	 */
	async importShotFile(file: File): Promise<{
		record: ReturnType<ReturnType<typeof getHistoryStore>['addImported']>;
		imported: number;
		/** Rows of any kind the 300-row cap dropped. */
		dropped: number;
		error: string | null;
	}> {
		// Not loaded is not empty: every row in the file would look new.
		if (!(await getHistoryStore().readyWithin())) {
			return { record: null, imported: 0, dropped: 0, error: 'Shot history is still loading. Try again in a moment.' };
		}
		let content: string;
		try {
			content = await readImportText(file);
		} catch (e) {
			return {
				record: null,
				imported: 0,
				dropped: 0,
				error: `Could not read ${file.name}: ${e instanceof Error ? e.message : String(e)}`
			};
		}
		if (isCremaJsonl(content)) {
			let shots: StoredShot[];
			try {
				shots = shotsFromCremaJsonl(content);
			} catch (e) {
				return {
					record: null,
					imported: 0,
					dropped: 0,
					error: `Could not import ${file.name}: ${e instanceof Error ? e.message : String(e)}`
				};
			}
			const history = getHistoryStore();
			const fresh = shots.filter((s) => !history.get(s.id));
			if (fresh.length === 0) {
				return { record: null, imported: 0, dropped: 0, error: `${file.name} had no shots that aren't already here.` };
			}
			const { kept, dropped } = history.insertMany(fresh);
			return kept.length > 0
				? { record: kept[0], imported: kept.length, dropped, error: null }
				: {
						record: null,
						imported: 0,
						dropped,
						error: `${file.name} is older than the newest ${history.capacity} brews History keeps.`
					};
		}
		const isV2Json = file.name.toLowerCase().endsWith('.json');
		try {
			const imported = isV2Json
				? await this.core.importV2JsonShot(content)
				: await this.core.importLegacyTclShot(content);
			// Crema-exported `.shot.json` files ride extras under
			// `metadata.crema.*` that the v2 schema (and the Rust wasm
			// parser) doesn't model — grinder model, tags, QC-override
			// snapshot, the inline-bean snapshot's roast extras. Extract
			// them before they're lost so a Crema → file → Crema round-
			// trip reconstructs the same `StoredShot`. Legacy `.shot`
			// imports skip this — TCL files predate the escape valve.
			const extras = isV2Json ? extractCremaExtras(content) ?? undefined : undefined;
			if (!getHistoryStore().fitsHistory(imported.completedAt)) {
				return {
					record: null,
					imported: 0,
					dropped: 0,
					error: `${file.name} is older than the newest ${getHistoryStore().capacity} brews History keeps.`
				};
			}
			const record = getHistoryStore().addImported(imported, extras);
			if (!record) {
				return {
					record: null,
					imported: 0,
					dropped: 0,
					error: `${file.name} parsed cleanly but had no telemetry samples.`
				};
			}
			return { record, imported: 1, dropped: 0, error: null };
		} catch (e) {
			return {
				record: null,
				imported: 0,
				dropped: 0,
				error: `Could not import ${file.name}: ${e instanceof Error ? e.message : String(e)}`
			};
		}
	}

	/**
	 * The effective AC mains frequency the core's volume integrator is
	 * currently using — `null` until either the user pins a value or the
	 * auto-detector locks (1+ s of telemetry into the first shot).
	 */
	async lineFrequencyHz(): Promise<number | null> {
		return this.core.lineFrequencyHz();
	}

	/** Why a tare during a shot, or a tap on the weight during hot water, did nothing. */
	sayTareRefused(hotWater = false): void {
		toast.info(
			hotWater
				? 'Tare ignored — hot water is pouring. Taring now could make it pour too much.'
				: 'Tare ignored — a shot is running. Taring now would break stop-at-weight.'
		);
	}

	/** Tare the connected scale. Routes the core's `WriteScale` to the scale. */
	async tareScale(): Promise<void> {
		this.#applyAsked(await this.core.tareScale(), 'the tare');
	}

	/** Tear the page down: its reactive root, timers and held recipe
	 * handle, as closing the page does (tests reload over the same storage). */
	dispose(): void {
		setGrinderApplySink(null);
		this.#disposeEffects?.();
		this.#disposeEffects = null;
		this.stopBrewTick();
		this.idleSleep.stop();
		clearTimeout(this.#flowAskedTimer);
		this.clearScaleHeartbeat();
		this.#clearDoseScaleHeartbeat();
		// Retire the launch passes and their retries: a pass still waiting
		// must not connect, or arm a new retry, for a page that is gone.
		this.#disposed = true;
		for (const kind of DEVICE_KINDS) this.#launch.cancel(kind);
		// Its link and its clock go with the page's app.
		this.thermometer.disconnect();
		this.#clearScaleRetry('scale');
		this.#clearScaleRetry('dose-scale');
		// New input is refused from now on; what was queued finishes first,
		// then the write in hand.
		void this.#recipeInput.then(() => this.localRecipe?.close()).catch(() => {}).then(() => this.#recipeStoppedNow());
	}

	/** Set by {@link dispose}: no launch pass or retry runs after it. */
	#disposed = false;

	/** The 250 ms tick that drives a recipe step's countdown, only while one runs. */
	private brewTick: ReturnType<typeof setInterval> | null = null;
	#localTickPending = false;

	#syncLocalRecipeTick(): void {
		if (!this.localRecipe) return;
		this.#recipeRev++;
		const view = this.#recipeFailed ? null : untrack(() => this.localRecipeView);
		this.#cuedRun = view?.runId && runLive(view) ? { runId: view.runId, step: view.current } : null;
		if (!this.#recipeFailed && this.#hasHandRecipeStep()) this.startBrewTick();
		else this.stopBrewTick();
	}

	private startBrewTick(): void {
		this.brewTick ??= setInterval(() => {
			const now = performance.now();
			if (this.#localTickPending || this.#recipeFailed) return;
			this.#localTickPending = true;
			void this.core.onTick(now).catch(() => {}).finally(() => { this.#localTickPending = false; });
		}, 250);
	}

	private stopBrewTick(): void {
		if (this.brewTick !== null) {
			clearInterval(this.brewTick);
			this.brewTick = null;
		}
	}

	/**
	 * Set the scale beeper volume to `level`. Clamps to the scale's
	 * `volume` capability bounds, updates the shown value optimistically, then
	 * routes the core's command — the live `device_volume` stream confirms it.
	 * It and the setters below with a `role` set that scale's.
	 */
	async setScaleVolume(level: number, role = ScaleRole.Cup): Promise<void> {
		const range = this.#scaleCapsOf(role)?.volume;
		const clamped =
			range !== undefined ? Math.min(Math.max(level, range.min), range.max) : level;
		this.#showScaleSetting(role, { scaleVolume: clamped }, { volume: clamped });
		this.#applyAsked(await this.core.setScaleVolume(clamped, role), scaleSettingName(role, 'volume'));
	}

	/**
	 * Set the scale auto-standby timeout to `minutes`. Clamped to the
	 * `standby` capability bounds; optimistic, then stream-confirmed.
	 */
	async setScaleStandby(minutes: number, role = ScaleRole.Cup): Promise<void> {
		const range = this.#scaleCapsOf(role)?.standby;
		const clamped =
			range !== undefined ? Math.min(Math.max(minutes, range.min), range.max) : minutes;
		this.#showScaleSetting(role, { scaleStandby: clamped }, { standby: clamped });
		this.#applyAsked(await this.core.setScaleStandby(clamped, role), scaleSettingName(role, 'standby time'));
	}

	/** Toggle the scale's flow smoothing. Optimistic, then stream-confirmed. */
	async setScaleFlowSmoothing(enabled: boolean): Promise<void> {
		this.state.patch({ scaleFlowSmoothing: enabled });
		this.#applyAsked(await this.core.setScaleFlowSmoothing(enabled), 'the scale’s flow smoothing');
	}

	/**
	 * Toggle the scale's anti-mistouch. Optimistic; the `03 0c` serial
	 * response confirms it.
	 */
	async setScaleAntiMistouch(enabled: boolean, role = ScaleRole.Cup): Promise<void> {
		this.#showScaleSetting(role, { scaleAntiMistouch: enabled }, { antiMistouch: enabled });
		this.#applyAsked(await this.core.setScaleAntiMistouch(enabled, role), scaleSettingName(role, 'anti-mistouch setting'));
	}

	/**
	 * Switch the scale display mode to `modeId`. Switching is one
	 * `WriteScale` command per mode, which the core emits in order; {@link applyCoreOutput}'s
	 * loop preserves that order. Optimistic, then stream-confirmed.
	 */
	async setScaleMode(modeId: number, role = ScaleRole.Cup): Promise<void> {
		this.#showScaleSetting(role, { scaleActiveMode: modeId }, { activeMode: modeId });
		this.#applyAsked(await this.core.setScaleMode(modeId, role), scaleSettingName(role, 'mode'));
	}

	/**
	 * Select the scale auto-stop mode (`0` = flow-stop, `1` = cup-removal).
	 * Optimistic; the live `device_auto_stop` stream confirms it.
	 */
	async setScaleAutoStop(modeId: number): Promise<void> {
		this.state.patch({ scaleAutoStop: modeId });
		this.#applyAsked(await this.core.setScaleAutoStop(modeId), 'the scale’s auto-stop setting');
	}

	/**
	 * Set the auto-stop mode for one of the scale's `auto_stop_targets`. Not
	 * every firmware says what it is, so the one set here is shown.
	 */
	async setScaleAutoStopFor(targetId: number, modeId: number): Promise<void> {
		const out = await this.core.setScaleAutoStopFor(targetId, modeId);
		if (out.commands.length === 0) return;
		this.state.patch({
			scaleAutoStopFor: { ...this.state.current.scaleAutoStopFor, [targetId]: modeId }
		});
		this.#applyAsked(out, 'the scale’s auto-stop setting');
	}

	/** Set how the scale powers on. The scale's answer is what the row shows. */
	async setScalePowerOn(id: number, role = ScaleRole.Cup): Promise<void> {
		this.#applyAsked(await this.core.setScalePowerOn(id, role), scaleSettingName(role, 'power-on setting'));
	}

	/**
	 * Have the scale offer one of its `offered_modes` or not. The core writes
	 * the whole set and asks for it back; the answer is what the rows show.
	 */
	async setScaleModeOffered(id: number, offered: boolean, role = ScaleRole.Cup): Promise<void> {
		this.#applyAsked(await this.core.setScaleModeOffered(id, offered, role), scaleSettingName(role, 'modes'));
	}

	/**
	 * Read one DE1 sensor's calibration value. `factory: true` reads the
	 * factory baseline; `false` (the default) reads the in-use value the
	 * DE1 is applying. The DE1 replies on the Calibration characteristic
	 * (`cuuid_12`), which decodes to an `Event::Calibration` that lands
	 * on `snapshot.de1Calibration[sensor].{current|factory}`.
	 *
	 * Used by the Settings → Calibration screen on mount (legacy reference:
	 * `gui.tcl:2445-2452` reads temperature + pressure current/factory on
	 * calibration-screen open).
	 */
	async readCalibration(
		sensor: import('#lib/core/index.js').CalTarget,
		factory = false
	): Promise<void> {
		this.applyCoreOutput(await this.core.readCalibration(sensor, factory));
	}

	/**
	 * Write a new sensor calibration: the DE1 reported `reported` while the
	 * externally-measured true value was `measured`. Both arguments are in
	 * the sensor's canonical units (°C / bar / ml·s⁻¹) — the caller is
	 * responsible for converting from display units. Re-reads the current
	 * calibration after the write so the UI reflects the value the DE1 now
	 * reports as in-use; the factory read is unchanged.
	 */
	async writeCalibration(
		sensor: import('#lib/core/index.js').CalTarget,
		reported: number,
		measured: number
	): Promise<void> {
		const out = await this.core.writeCalibration(sensor, reported, measured);
		this.#applyAsked(out, 'the calibration');
		// The core's guard (Sleep / Idle only, finite in-band values) refused
		// it: nothing was written, so say why instead of re-reading.
		const refusal = calibrationRefusalIn(out);
		if (refusal !== null) throw new CalibrationRefusedError(refusal);
		await this.readCalibration(sensor, false);
	}

	/**
	 * Reset a sensor to its factory calibration. After the reset, refreshes
	 * both the in-use and factory values so the UI reflects what the DE1
	 * now applies (and a stale factory readout from a prior session is
	 * brought up to date).
	 */
	async resetCalibrationToFactory(sensor: import('#lib/core/index.js').CalTarget): Promise<void> {
		const out = await this.core.resetCalibrationToFactory(sensor);
		this.#applyAsked(out, 'the calibration');
		const refusal = calibrationRefusalIn(out);
		if (refusal !== null) throw new CalibrationRefusedError(refusal);
		await this.readCalibration(sensor, false);
		await this.readCalibration(sensor, true);
	}

	/**
	 * Read one MMR register from the DE1. The reply lands as an
	 * `Event::MmrValue` and folds into `de1MachineInfo[register]` on the
	 * snapshot. Used by the Calibration screen on mount to populate the
	 * flow-multiplier row from `MmrRegister::CalibrationFlowMultiplier`,
	 * and after each Apply / Reset so the row's "Current" label re-renders
	 * from the live read.
	 */
	async readMmr(register: import('#lib/core/index.js').MmrRegister): Promise<void> {
		this.applyCoreOutput(await this.core.readMmr(register));
	}

	/**
	 * Write the DE1's flow-calibration multiplier (MMR `0x80383C`). The core
	 * clamps to 0.35 up to the firmware's cap (2.0 below build 1337 or
	 * unknown, 3.0 from it), sends `int(1000 × multiplier)` rounded to the
	 * nearest thousandth as one LE word once the machine is Idle or Sleep,
	 * and reads it back (#674). Re-reads the register after the write so
	 * `de1MachineInfo` (and the Calibration screen's Current label) reflect
	 * the firmware's accepted value.
	 */
	async setCalibrationFlowMultiplier(multiplier: number): Promise<void> {
		this.applyCoreOutput(await this.core.setCalibrationFlowMultiplier(multiplier));
	}


	/**
	 * Stash the live Quick Sheet `BrewParams` snapshot on the orchestrator
	 * so the next `ShotCompleted` can freeze them onto the persisted
	 * `StoredShot`. Mirrors the bean / grinder-model / tags snapshot
	 * pattern: capture-time-frozen, not live-read at export, so a later
	 * dial change cannot rewrite history.
	 *
	 * Callable independently of {@link startShot} — the brew dashboard
	 * calls this every time the user taps Coffee (just before the shot
	 * request goes out). A manual on-machine start (no Crema tap) finds it
	 * `null` (cleared at `ShotCompleted` and on a failed start) and records
	 * the dial the core was given instead.
	 */
	setBrewParamsSnapshot(snapshot: {
		yieldTarget: number;
		brewTemp: number;
		preinfuseTarget: number;
		stopOnWeight: boolean;
		autoTare: boolean;
	}): void {
		this.brewParamsAtShotStart = { ...snapshot };
	}

	/**
	 * Start an espresso shot — the Brew screen's primary action. The active
	 * profile with the caller's Quick Controls overrides goes to the core,
	 * which runs the whole start (F16, `shot_start.rs`): the profile sync
	 * wait, the firmware's profile-download guard, the optional pre-shot
	 * flush and Espresso, held until the machine reports it. A second start
	 * while one runs, or while a shot runs, is refused; any machine request
	 * ({@link stopShot} above all) cancels it.
	 *
	 * Resolves when the start is over (started, cancelled, or a group-head
	 * shot overtook it). Throws {@link NoActiveProfileError} with no active
	 * profile, {@link ScaleRequiredError} when "Require scale to start"
	 * refuses, and {@link ProfileSyncFailedError} when the profile can't
	 * reach the DE1 (too many steps, a failed or timed-out upload).
	 *
	 * @param qc Per-shot Quick Controls overrides — the live
	 *   `BrewParamState.current` fields. Defaults to none (the profile bare).
	 */
	async startShot(): Promise<void> {
		const requests = this.#machineRequests;
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		// Stopped (or another mode asked for) while the library loaded: the
		// start is over before it began — no errors, no toasts for it.
		if (this.#machineRequests !== requests) return;
		const id = profiles.activeId;
		const profile = id === null ? undefined : profiles.get(id);
		if (!profile) {
			this.brewParamsAtShotStart = null;
			throw new NoActiveProfileError();
		}
		await this.pushStartSettings();
		// Only this page's own Coffee button gets here: a remote starts no shot
		// on a web hub.
		const result = await this.core.startShot(profile, performance.now(), true, this.#startProfiles());
		const ended = result.accepted
			? new Promise<void>((resolve, reject) => {
					this.#startWaiter = { resolve, reject };
				})
			: null;
		this.applyCoreOutput(result.output);
		if (ended === null) {
			// A refused start brews nothing: its dial snapshot must not be
			// recorded onto a later group-head shot.
			this.brewParamsAtShotStart = null;
			const message = result.message ?? 'Shot not started.';
			switch (result.refusal?.kind) {
				case 'AlreadyStarting':
				case 'ShotRunning':
					this.state.log(`${message} — Start ignored.`);
					return;
				case 'ScaleRequired': {
					// One recovery and its words, from the core (#637), as Android:
					// reconnect the remembered scale where this browser can, else
					// offer Connect.
					const bluetooth = currentBluetooth();
					const notice = scaleRequiredNotice(
						hasRememberedDevice('scale') && supportsLaunchReconnect(bluetooth)
					);
					if (notice.recovery === ScaleRecovery.ReconnectRemembered) {
						toast.info(notice.message);
						void this.reconnectLastOnLaunch(bluetooth, 'scale');
					} else {
						toast.action(notice.message, 'Connect', () => void this.connectScale());
					}
					throw new ScaleRequiredError(notice.message);
				}
				default:
					throw new ProfileSyncFailedError(message);
			}
		}
		try {
			await ended;
		} catch (e) {
			this.brewParamsAtShotStart = null;
			throw e;
		}
	}

	/**
	 * The core's wake hint (`WakeAt`): one one-shot tick, replaced by each
	 * hint. Never cancelled on a link drop or a hidden tab: a deadline such as
	 * a silent scale's dead timeout outlives both (#706).
	 */
	private readonly wake = new WakeTimer(
		() => performance.now(),
		(now) => void this.core.onTick(now).then((out) => this.applyTick(out))
	);

	/** The pending {@link startShot}, settled by the core's `ShotStartEnded`. */
	#startWaiter: { resolve: () => void; reject: (e: Error) => void } | null = null;

	/** The core's start ended: tell the user what needs telling, settle the caller. */
	private onShotStartEnded(end: StartEnd, message: string | null): void {
		this.state.patch({ shotStarting: false });
		const waiter = this.#startWaiter;
		this.#startWaiter = null;
		switch (end.kind) {
			case 'UploadFailed':
			case 'UploadTimedOut': {
				const error = new ProfileSyncFailedError(message ?? 'The profile did not upload.');
				if (waiter) waiter.reject(error);
				else toast.error(error.message);
				return;
			}
			case 'FlushLeftIdle':
				this.state.log(`Pre-shot flush ended in ${end.details.state} — shot not started.`);
				toast.error(message ?? 'Shot not started — the machine left the flush');
				break;
			case 'FlushNotEntered':
				this.state.log('The pre-shot flush did not begin within 10 s — shot not started.');
				toast.error(message ?? 'Shot not started — the pre-shot flush didn’t begin');
				break;
			case 'NotEntered':
				this.state.log('The machine did not enter Espresso within 5 s of the request.');
				toast.info(message ?? 'The machine didn’t start the shot — start it on the machine', 7000);
				break;
			case 'StoodDown':
				this.state.log('Shot started on the machine — app start dropped.');
				break;
			case 'NotPressed':
				// #808: the machine may have waited for its group-head press,
				// and none came: the start ends quietly (its hint already
				// showed at 5 s).
				this.state.log('Espresso did not begin within 60 s — start ended.');
				break;
			case 'Cancelled':
				this.state.log('Shot start cancelled.');
				if (message !== null) toast.info(message, 6000); // lost with the DE1's link
				break;
			default:
				break;
		}
		waiter?.resolve();
	}

	/** The "Didn't start" toast's id while it shows (#653). */
	#flowRetryToast: number | null = null;

	/**
	 * Offer Try again for a steam / hot water / flush that never began. The
	 * retry goes out only from Idle or Sleep: over a running flow (a late
	 * entry, a group-head shot) it would bounce that flow through Idle.
	 */
	#offerFlowRetry(state: MachineState, message: string): void {
		this.#dropFlowRetry();
		const id = toast.action(
			message,
			'Try again',
			() => {
				const now = this.state.current.machineStateName;
				if (now !== MachineState.Idle && now !== MachineState.Sleep) return;
				void this.requestMachineState(state);
			},
			8000,
			'info',
			{
				onDismiss: () => {
					if (this.#flowRetryToast === id) this.#flowRetryToast = null;
				}
			}
		);
		this.#flowRetryToast = id;
	}

	/** Take the Try again down, if it shows. */
	#dropFlowRetry(): void {
		if (this.#flowRetryToast === null) return;
		dismissToast(this.#flowRetryToast);
		this.#flowRetryToast = null;
	}

	/** The group-head banner's toast (pinned until the shot ends or a tap). */
	#groupHeadBanner: number | null = null;

	private showGroupHeadBanner(lines: string[]): void {
		if (this.#groupHeadBanner !== null) dismissToast(this.#groupHeadBanner);
		this.#groupHeadBanner = toast.action(lines.join('\n'), 'OK', () => undefined, 0, 'info', {
			onDismiss: () => {
				this.#groupHeadBanner = null;
			}
		});
		this.state.log(`Shot started on the machine: ${lines.join('; ')}`);
	}

	/** Latch the start settings in the core (also kept current by an effect). */
	private async pushStartSettings(): Promise<void> {
		const s = getSettingsStore().current;
		await this.core.setStartSettings(s.groupFlushBeforeShot, s.requireScale, s.autoPurgeAfterSteam);
	}

	/** Stop a running shot — requests `Idle`, which the DE1 honours from any
	 *  session state. Also cancels a shot start still pending (05 F2). */
	async stopShot(): Promise<void> {
		await this.requestMachineState(MachineState.Idle);
	}

	/**
	 * The screensaver's marks and its sleep and wake coupling (SS3, #841):
	 * the idle timer's Sleep, the schedule's sleep and wake, and each machine
	 * state with the one before it. The rules are the core's (`SaverPresence`).
	 */
	#saverEvent(event: CoreOutput['events'][number], prev: MachineState | null): void {
		const saver = getScreensaver();
		switch (event.type) {
			case 'IdleSleepRequested':
				saver.idleSleepSent();
				break;
			case 'ScheduleSlept':
				saver.appSleepRequested();
				break;
			case 'ScheduleWoke':
				saver.scheduleWoke();
				break;
			case 'MachineStateChanged':
				saver.machineState(
					prev,
					event.content.state,
					this.firmware.running || this.firmware.holdsLink,
					this.localRecipeView?.holds.saver ?? false
				);
				break;
		}
	}

	/**
	 * Ask the DE1 to enter a machine state — most usefully Sleep or Idle.
	 * One byte gets written to the RequestedState characteristic
	 * (cuuid_02). Idle is Stop; a Wake is {@link wakeMachine}. Other requestable states (Espresso, Steam, HotWater,
	 * Flush, Descale, Clean) are normally triggered by on-machine touch
	 * buttons; the shell exposes them for completeness.
	 */
	/** Counts {@link requestMachineState} calls, so a start can tell one
	 *  happened while it was still loading the library. */
	#machineRequests = 0;

	/** Steam, hot water or a flush was asked for and hasn't begun yet. */
	#flowAsked = $state(false);
	#flowAskedTimer: ReturnType<typeof setTimeout> | undefined;

	#setFlowAsked(asked: boolean): void {
		clearTimeout(this.#flowAskedTimer);
		this.#flowAsked = asked;
		// The core waits 5 s for it, after up to 3 s behind a profile upload;
		// a request it refused ends here too.
		if (asked) this.#flowAskedTimer = setTimeout(() => (this.#flowAsked = false), 8_000);
	}

	/**
	 * The DE1 is at rest (or asleep): no shot, flow or cycle runs or is about
	 * to start, and no recipe run is live.
	 */
	get atRest(): boolean {
		const ui = this.state.current;
		const resting =
			ui.machineStateName === MachineState.Idle ||
			ui.machineStateName === MachineState.SchedIdle ||
			ui.machineStateName === MachineState.Sleep;
		return resting && !ui.shotStarting && ui.maintenance === null && !this.#flowAsked && !runLive(this.localRecipeView);
	}

	/**
	 * This tab's own DE1 link: the browser's id for the device it is
	 * connected (or connecting) to, or `null`. Never read from storage other
	 * tabs share, so a tab never takes another tab's DE1 for its own.
	 */
	de1LinkId(): string | null {
		return this.de1.identity()?.id ?? null;
	}

	/**
	 * A hub's power command over MQTT (#828): the core's one-way wake or
	 * sleep, which checks the DE1 again when it writes, never the power
	 * button's request (whose Idle is Stop's write). `null` when sent or
	 * already so. Otherwise why not.
	 *
	 * The wake is unattended: a hub can send it with nobody home, so with
	 * "Sleep after" set to Never the core still sleeps the DE1 after its cap.
	 */
	async hubPower(wake: boolean, authorized: () => boolean): Promise<string | null> {
		if (!authorized()) return mqttLink().commandsOff;
		const now = performance.now();
		const answer = wake ? await this.core.headlessWake(now, true) : await this.core.headlessSleep(now);
		const intent = answer.intent;
		// Nothing a hub asked stays in the core: once written, dropped or
		// refused, its intent goes, so it can't go out later on its own (on
		// a later link, after an upload) once commands are off.
		const withdraw = (): void => {
			if (intent !== null) void this.core.cancelPower(intent).catch(() => undefined);
		};
		switch (answer.outcome) {
			case 'ReadOnly':
				return "This browser doesn't control the DE1";
			case 'Gone':
				return 'Another power request replaced it';
			case 'AlreadyThere':
				this.applyCoreOutput(answer.output);
				return null;
			case 'NotReady':
			case 'Busy':
			case 'FirmwareUpdate':
				withdraw();
				this.applyCoreOutput(answer.output);
				if (answer.outcome === 'FirmwareUpdate') return 'The DE1 is updating its firmware';
				return wake ? "The DE1 isn't ready for a wake" : mqttLink().busy;
			case 'Sent':
				break;
		}
		let settle: (written: boolean) => void = () => {};
		const result = new Promise<boolean>((resolve) => (settle = resolve));
		this.#hubWrites.set(answer.output, { wake, authorized, settle });
		this.applyCoreOutput(answer.output);
		const written = await result;
		withdraw();
		if (!written) return wake ? 'The DE1 changed before the wake went out' : 'The DE1 got busy before the sleep went out';
		// A sleep the hub asked for is deliberate, as the power button's is.
		if (!wake) getScreensaver().appSleepRequested();
		return null;
	}

	/**
	 * Wake the DE1: what every Wake button, the screensaver and the scale's
	 * pill ask. The core writes it only while the DE1 still sleeps, checked
	 * again as it leaves the GATT queue, so a late one never stops what has
	 * begun since, and it leaves a pending shot start alone (#1301).
	 */
	async wakeMachine(): Promise<void> {
		this.applyCoreOutput((await this.core.requestWake()).output);
	}

	async requestMachineState(state: MachineState): Promise<void> {
		this.#machineRequests += 1;
		// A sleep the app asked for is deliberate, not idle: it doesn't
		// raise the screensaver, and a tap on the saver doesn't undo it.
		if (state === MachineState.Sleep) getScreensaver().appSleepRequested();
		// A user's request (a control, the power button, a maintenance run)
		// cancels a pending shot start in the core (05 F2, F16): a Stop, or
		// another mode, during the sync or the pre-flush never ends in
		// Espresso. The core holds the request through the firmware's
		// profile-download guard (BC 9788201734) when it must.
		this.#setFlowAsked(isAppStartedFlow(state));
		this.#applyAsked(await this.core.requestMachineState(state));
	}

	// ---- Capture replay (developer tool) ----------------------------------

	/**
	 * Replay a recorded BLE capture file through the core — a developer/admin
	 * tool that lets a previously-exported shot be watched in the web UI with no
	 * live machine.
	 *
	 * The file is parsed into inbound notifications (see `lib/replay`), the core
	 * is `reset()` so the replay starts from a clean session, and each event is
	 * fed through `core.onNotification(source, bytes, t)` with its captured
	 * timestamp — exactly the path a live notification takes. Every resulting
	 * `CoreOutput` funnels through {@link applyCoreOutput}, so the UI fills just
	 * as it would from a real device: telemetry into the `LiveChart`, the timer
	 * and readouts, and `ShotCompleted` into the History store.
	 *
	 * The replay is paced at real time by the events' timestamps (see
	 * `#lib/services/replay`'s `replayCaptureProgram`); `opts.speed` scales the
	 * pace. Progress and outcome are exposed on `state.current.replay`;
	 * {@link cancelReplay} stops it.
	 *
	 * The replay's writes are dropped, so a scale press in the capture doesn't
	 * act on a connected scale (#700).
	 *
	 * Only one replay runs at a time — a second call while one is in progress is
	 * ignored. The replay does not interact with any live BLE connection: it
	 * resets the core, so a connected device's session would be discarded — it
	 * is strictly an offline diagnostic.
	 */
	async replayCapture(file: File, opts: ReplayCaptureOptions = {}): Promise<void> {
		if (this.localRecipe) throw new Error('Replay is disabled in local attributed mode');
		// A replay swaps the live core out; a firmware flash must not lose its
		// notifications and link events to it (audit L3).
		if (this.firmware.status !== null) {
			toast.error('Finish or close the firmware update before replaying a capture.');
			return;
		}
		if (this.replayFiber) return;
		// A live DE1 keeps notifying while the replay's shadow core is
		// installed — its packets would land in the shadow session and both
		// streams would fight over the one display (review #35). Replay is
		// strictly an offline diagnostic: require a disconnect first.
		if (this.state.current.de1State === 'ready' || this.state.current.de1State === 'subscribing') {
			this.state.patch({
				replay: {
					phase: 'error',
					fileName: file.name,
					done: 0,
					total: 0,
					message: 'Disconnect the DE1 before replaying — a live session would fight the replay for the display.'
				}
			});
			return;
		}

		// Pre-flight (no shadow core touched yet, so a failure just paints
		// `error` and returns): the file-size cap, the parse, and the empty check.
		const MAX_REPLAY_FILE_BYTES = 50 * 1024 * 1024; // 50 MB
		const errorState = (message: string) =>
			this.state.patch({ replay: { phase: 'error', fileName: file.name, done: 0, total: 0, message } });

		if (file.size > MAX_REPLAY_FILE_BYTES) {
			errorState(
				`Capture file is ${(file.size / 1024 / 1024).toFixed(1)} MB — Crema caps replay at ${MAX_REPLAY_FILE_BYTES / 1024 / 1024} MB to keep the tab responsive. Trim the file or replay it through the Rust CLI.`
			);
			return;
		}

		let parsed;
		try {
			parsed = await parseCaptureFile(file);
		} catch (error) {
			errorState(`Could not read capture: ${describeError(error)}`);
			return;
		}
		if (parsed.events.length === 0) {
			errorState('No replayable notifications found in this capture.');
			return;
		}

		// The shadow-core swap + paced loop run as an Effect (T-28). It needs no
		// services (everything's injected), so it runs on Effect's *default*
		// runtime — offline replay keeps working even where the Web-Bluetooth-
		// gated `AppRuntime` never mounts. The fiber is held for `cancelReplay`
		// → `Fiber.interrupt`; the program restores the live core + clears
		// ActiveShot in its `acquireUseRelease` release, no matter how it ends.
		// From here the shadow core holds the capture's selections: Brew's
		// changes wait for the live core (see the selections effect).
		this.#replaying = true;
		const fiber = Effect.runFork(
			replayCaptureProgram({
				core: this.core,
				parsed,
				fileName: file.name,
				speed: opts.speed,
				clearedReadout: CLEARED_DE1_READOUT,
				applyOutput: (output) => this.applyCoreOutput({ ...output, commands: [] }, undefined, true),
				setShotSelections: (selections) => this.core.setShotSelections(selections),
				patch: (snapshot) => this.state.patch(snapshot),
				setActiveShot: (data) => getActiveShotStore().set(data),
				clearActiveShot: () => getActiveShotStore().clear(),
				currentDone: () => this.state.current.replay?.done ?? 0
			})
		);
		this.replayFiber = fiber;
		try {
			await Effect.runPromise(Fiber.await(fiber));
		} finally {
			this.replayFiber = null;
			// The live core is back: hand it Brew's selections, which may have
			// changed during the replay.
			this.#replaying = false;
			this.core.setShotSelections(this.shotSelections());
			// It missed what changed meanwhile.
			this.behind.changed(null);
			this.core.setBrewRecipe(this.brewPicks.recipeId, getBeanStore().activeGrinder?.presetId ?? null);
		}
	}

	/** Cancel an in-progress capture replay, if one is running. Interrupting the
	 *  fiber cancels the in-flight `Effect.sleep` and runs the program's release
	 *  (restore live core + clear ActiveShot) → `cancelled` state. */
	cancelReplay(): void {
		if (this.replayFiber) Effect.runFork(Fiber.interrupt(this.replayFiber));
	}
}

/**
 * Load the wasm core and construct the orchestrator. Call once at app start,
 * e.g. in the screen's `onMount`.
 */
export async function createCremaApp(runtime: AppRuntime | null = null): Promise<CremaApp> {
	return createAppWithCore(await loadCore(), runtime, null);
}

/** The recipe app. Recovery of the exact stage-2 checkpoint precedes
 * construction, listeners or BLE: the history's opener did it, with `bags`
 * agreed, or, with none (tests), it runs here. Then only the route's facts are
 * read, in what is left of the page's wait (#1343). */
export async function createLocalRecipeApp(runtime: AppRuntime | null = null, bags: HistoryBags | null = null): Promise<CremaApp> {
	requireLocalRecipeWriterAdmission();
	const core = await loadCore();
	const boot = await bootHistoryDb({ existingAuthorityOnly: true });
	if (!core.recipeCore || !boot?.client || boot.choice.stage !== 2) throw new Error('Local recipe capture requires the existing history authority');
	// The store waits for an opener, which there is none of here.
	if (!bags) await getHistoryStore().openWith(stage2Of(boot));
	// first owner heartbeat before once-only calls
	if (!bags) await boot.client.read('writeSeq').catch((e: unknown) => { throw new RecipesNotOpen(e); });
	// Construct (or read) the library without its load migration: no
	// writer is admitted yet, and recovery must precede any library write.
	const library = getBeanLibraryStoreForRecovery();
	const recipe = new RecipeCaptureCoordinator(core.recipeCore, boot.client, library, undefined, undefined, undefined, bags);
	recipe.onRefused = (line) => { toast.error(line); };
	try {
		// Recovered, then the idempotent load migration with no ordinary
		// library writer (a bag's debit) between its read of the
		// library and its replacement; then the recipe route opens. While
		// nothing waits to be written, this page's ordinary writers are
		// admitted (1c). The route is the last to open: a failure leaves it
		// closed, and the app may start without recipes.
		await getHistoryStore().whenReady();
		const at = () => ({ monoMs: Math.floor(performance.now()), wallMs: Date.now() });
		if (bags) await recipe.openRecovered(at, withinHistoryWait);
		else await recipe.open(at(), () => { runGrinderMigration(library); });
	} catch (e) { await recipe.close(); throw new RecipesNotOpen(e); }
	try { return await createAppWithCore(core, runtime, recipe); }
	catch (e) { await recipe.close(); throw e; }
}

async function createAppWithCore(core: CremaCore, runtime: AppRuntime | null, recipe: RecipeCaptureCoordinator | null): Promise<CremaApp> {
	getHistoryStore().onBagsEmptied = (beanIds) => { for (const id of beanIds) void promptBagEmpty(id); };
	const app = new CremaApp(core, runtime, recipe);
	// The read-side context singletons (BrewContext, MachineReadout,
	// HistoryContext) construct themselves lazily on first access via
	// the shared store + `getCremaUiState()` singletons — no bind step
	// needed. See `#lib/state/{brew-context,machine-readout,history-context}.svelte`.
	// Push the persisted settings into the core — the shot behaviour (so SAW
	// and auto-tare fire on the very first shot, including one started from
	// the group head), the weight unit (the scale LCD auto-policy), the
	// low-water threshold, the mains frequency and the idle-sleep timeout —
	// and again whenever the whole bundle is replaced (restore, Restore
	// defaults). Single edits flow through the matching `applyXxx(...)`.
	// The hot-water migration runs once, here, right after the wasm core has
	// loaded and before anything reads the dose (the connect sweep can run
	// before any card renders): it stores the core's answer for a record from
	// before the hot-water modes.
	getSettingsStore().migrateHotWater();
	app.pushSettings();
	getSettingsStore().onReplaced = () => app.pushSettings();
	// Seed the learned SAW drip model (core-owned opaque blob) from its
	// persisted store; saved back after every completed shot. A corrupt
	// blob is quarantined, not lost (see `saw-model-store.ts`).
	void seedSawModel(core).catch(() => undefined);
	// The flow-calibration ledger (#673), the same way.
	void seedFlowCalibration(core)
		.then(() => app.startFlowCalibration())
		.catch(() => undefined);
	// The learned warm-ups (#671, time to ready); device-local.
	void seedWarmupModel(core).catch(() => undefined);
	// The milk thermometers' learned leads (#854); device-local.
	void seedMilkLead(core).catch(() => undefined);
	// The steam calibration and the recorded stops (#848); device-local.
	void app.startSteamMilk().catch(() => undefined);
	// Whether a milk probe may stop steam (#857); device-local.
	app.startMilkProbe();
	// This cup (#662): persisted until it ends, device-local.
	if (!recipe?.attributed) void app.seedCup().catch(() => undefined);
	// The idle-sleep timer ("Sleep after", `idle-sleep.ts`): the core owns
	// the decision; the shell feeds it the setting, DOM activity (pointer,
	// keyboard, the tab turning visible), the link state and a 30 s tick
	// whose expiry is computed from wall-clock timestamps, so a throttled
	// hidden-tab timer still fires on its next run. Replaces the old
	// per-touch UserPresent heartbeat: presence is now poked by the core on
	// activity only, throttled.
	app.idleSleep.start();
	if (typeof document !== 'undefined') app.idleSleep.attach(document);
	// The active profile is the core's desired profile: set at boot (once the
	// library has loaded) and on every activation (`ProfileStore.setActive`
	// from BrewDashboard, ProfileEditor, ShotDetail, the profiles page, a
	// delete that re-points), with no overrides — a profile change clears
	// them. The Brew dashboard adds the live overrides; edits of the active
	// profile set it again. The core's profile sync decides when to upload
	// (every connect, a change, retries; never while busy) — so activating
	// while disconnected simply goes out on the next connect.
	{
		const profiles = getProfileStore();
		// Profile-deletion cascade: clear bean linked-profile references so
		// activation never chases a tombstone (registered here, not imported
		// in the store — $lib/bean/activate imports $lib/profiles).
		profiles.onDeleted = (id) => {
			getBeanLibraryStore().clearLinksTo(id);
		};
		profiles.onActivate = (profile) => {
			void app.setDesiredProfile(profile);
		};
		void profiles.ensureLoaded().then(() => {
			const id = profiles.activeId;
			return app.setDesiredProfile(id === null ? null : (profiles.get(id) ?? null));
		});
	}
	// Reconnect the last DE1 / scale where the browser can (client-only: this
	// factory runs from the layout's onMount, never during SSR / prerender).
	// On iPhone / iPad the Beacio bridge goes in first, so it can see the
	// remembered devices; an extension that shows up later re-runs it.
	let stopAvailability = (): void => undefined;
	const onBluetoothReady = (bridged: boolean): Promise<void> => {
		if (bridged) app.state.log('Bluetooth: using the Beacio Safari extension');
		// Bluetooth switched off / back on: log it, and on "on" retry a
		// device that is reconnecting or was never reached at launch.
		stopAvailability();
		let known: boolean | null = null;
		stopAvailability = watchBluetoothAvailability((on) => {
			// The first answer is only news when it's "off".
			if (known !== null || !on) {
				app.state.log(on ? 'Bluetooth is available again' : 'Bluetooth is off or unavailable');
			}
			if (on && known === false) app.kickReconnect('bt-on');
			known = on;
		});
		return app.reconnectLastOnLaunch();
	};
	void installIosBridge({
		onLateInstall: () => {
			void onBluetoothReady(true).catch((e: unknown) => {
				app.state.log(`Reconnect on launch failed: ${describeError(e)}`);
			});
		}
	})
		.then(onBluetoothReady)
		.catch((e: unknown) => {
			app.state.log(`Reconnect on launch failed: ${describeError(e)}`);
		});
	return app;
}
