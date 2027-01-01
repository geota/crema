<script lang="ts">
	import {
		ml_to_fl_oz as mlToFlOz,
		resolveModeTargets as wasmResolveModeTargets,
		steam_at_temperature as wasmSteamAtTemperature,
		group_at_temperature as wasmGroupAtTemperature,
		machine_not_ready as wasmMachineNotReady,
		coffeeTapJson,
		modeTapJson,
	} from '#lib/wasm/de1_wasm.js';
	import type { CoffeeTapInput, QuickSaveRecipe, GrinderSyncSettings, ModeTapInput, ModeTargetInputs, ModeTargets } from '#lib/core/crema-core.js';
	import { PressShown } from '#lib/brew/press-shown.js';
	import { CoffeeButton, CoffeeTap, ModeTap } from '#lib/core/crema-core.js';
	import { onMount, tick, untrack, type Snippet } from 'svelte';
	import type { CremaCore } from '#lib/core/index.js';
	import Icon from '#lib/icons/Icon.svelte';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import ArrowsClockwiseIcon from 'phosphor-svelte/lib/ArrowsClockwiseIcon';
	import ArrowsOutIcon from 'phosphor-svelte/lib/ArrowsOutIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import CoffeeIcon from 'phosphor-svelte/lib/CoffeeIcon';
	import PlayIcon from 'phosphor-svelte/lib/PlayIcon';
	import DotsThreeVerticalIcon from 'phosphor-svelte/lib/DotsThreeVerticalIcon';
	import MoonIcon from 'phosphor-svelte/lib/MoonIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import PlugsIcon from 'phosphor-svelte/lib/PlugsIcon';
	import ShapesIcon from 'phosphor-svelte/lib/ShapesIcon';
	import SlidersHorizontalIcon from 'phosphor-svelte/lib/SlidersHorizontalIcon';
	import StopIcon from 'phosphor-svelte/lib/StopIcon';
	import SunIcon from 'phosphor-svelte/lib/SunIcon';
	/**
	 * `BrewDashboard` — the Brew route's centrepiece, ported from the
	 * `variant === 'g'` path of `WebQDashV2` in `web-dashboard-v2.jsx`.
	 *
	 * Top→bottom: the profile header strip, the `320px 1fr` main grid (left:
	 * `ExtractionTimer` + Yield / Ratio target cards; right: a 4-up
	 * `ChannelReadout` grid above the `LiveChart`), and the docked Quick Sheet
	 * (variant G).
	 *
	 * ## What is wired to real data
	 *
	 * The **display** side is wired to `lib/state`'s telemetry — the timer, the
	 * four readouts, the Yield / Ratio cards and the chart all read the live
	 * `UiSnapshot`. The **control** side (the Quick Sheet steppers, favorites
	 * selection and the Start / Stop button) drives the real DE1 through the
	 * orchestrator — `tapCoffee` wakes the DE1, or runs / stops a shot (`app.startShot` /
	 * `app.stopShot`, with lazy profile re-upload + optional group flush), and
	 * the steppers edit the live Quick-Sheet params.
	 *
	 * ## The phone layout
	 *
	 * At ≤ 600 px the template renders Android's `PhoneBrewScreen` instead of the
	 * grid: the profile + bean strip, the Ready card or the running shot, and the
	 * foot pinned above the tab bar. It is a second arrangement of this same
	 * state: the mode chips, Coffee / Stop, the banners and the chart are shared
	 * snippets, so both layouts run the same handlers under the same rules.
	 */
	import {
		waterTankMl,
		waterTankPercent,
		waterRefillSoon,
		NoActiveProfileError,
		ProfileSyncFailedError,
		ScaleRequiredError,
		type UiSnapshot
	} from '#lib/state/index.js';
	import {
		CupField,
		CupLineKind,
		type CupItem,
		type CupLine,
		HotWaterMode,
		Level,
		MachineState,
		MmrRegister,
		ShotPhase,
		SourceNote,
		type StopReason
	} from '#lib/core/crema-core.js';
	import {
		hotWaterRestingAmount,
		hotWaterRunning,
		hotWaterTargetSeconds
	} from '#lib/brew/hot-water.js';
	import ModeChip from './ModeChip.svelte';
	import ModeCard from './ModeCard.svelte';
	import SteamRunCard from '#lib/components/steam/SteamRunCard.svelte';
	import SteamRestCard from '#lib/components/steam/SteamRestCard.svelte';
	import { pourWords } from '#lib/brew/water-pour.js';
	import { milkTemp, probeRun } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
	import { cupSteam, NOT_ARMED, readyCupSteam } from '#lib/steam/cup-steam.js';
	import type { SteamSetTo } from '#lib/history/recipe-capture.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
	import BrewStatusCard from './BrewStatusCard.svelte';
	import FlowCalChip from '../flow-cal/FlowCalChip.svelte';
	import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
	import {
		getSettingsStore,
		convertWeight,
		convertTemp,
		convertPressure,
		convertVolume,
		formatTemp,
		formatVolume,
		formatWeight
	} from '#lib/settings/index.js';
	import {
		brewTempRange,
		effectiveCremaProfile,
		getProfileStore,
		newProfileId,
		preinfusionDial,
		type CremaProfile,
		type ProfileFingerprintOverrides
	} from '#lib/profiles/index.js';
	import { formatRatio } from '#lib/utils/ratio.js';
	import { doseStepperView, weightChipDisplay, type DoseAction } from '#lib/brew/dose-brew.js';
	import { MachineSession, PickerLayout, ScaleRole, VesselChipTap, WeightChipShows, WeightTileAct, WeightTileRecipe } from '#lib/core/crema-core.js';
	import { cupScaleBusy, vesselReadout } from '#lib/scale/vessel.js';
	import { runWeighsOn } from '#lib/brew/recipe-scale.js';
	import { weightTile, weightTileTap } from '#lib/brew/weight-tile.js';
	import { ContainerShape } from '#lib/bean/container.js';
	import VesselChip from '#lib/components/containers/VesselChip.svelte';
	import VesselLine from '#lib/components/containers/VesselLine.svelte';
	import VesselSheets, { type VesselSheet } from '#lib/components/containers/VesselSheets.svelte';
	import { recipeBootPickLock } from '#lib/brew/pick-gate.js';
	import { NO_DOSE_SCALE } from '#lib/state/ui-state.svelte.js';
	import {
		getBeanStore,
		roasterMarkTone,
		beanDaysOffRoast,
		roastBand,
		beanFreshness,
		freshnessColor,
		bagStock,
		emptyBagBannerText,
		showsEmptyBagBanner,
		type Bean,
		type Roaster, activateBean } from '#lib/bean/index.js';
	import { selectBag } from '#lib/bean/activate.js';
	import { scoreMap, searchBeans } from '#lib/bean/search.js';
	import type { GrinderChoice, LastGrind } from '#lib/bean/grinder.js';
	import { grinderRowViews, grindView } from '#lib/brew/grind-view.js';
	import { selectGrinder } from '#lib/bean/activate.js';
	import { hasVariableSpeed, isLiveGrinder } from '#lib/bean/grinder.js';
	import { followDisplay, getGrinderFollow, type FollowCell } from '#lib/grinder/follow.svelte.js';
	import { grinderApplyNote } from '#lib/grinder/apply.js';
	import { devicesHref } from '#lib/components/grinders/devices-link.js';
	import type { GrinderPickRow } from '#lib/components/grinders/GrinderPicker.svelte';
	import { getBrewGrind } from '#lib/brew/grind-session.svelte.js';
	import BeanPicker from '#lib/components/history/BeanPicker.svelte';
	import { getMaintenanceStore } from '#lib/maintenance/index.js';
	import { dismissToast, toast } from '#lib/components/shared/toast.svelte.js';
	import {
		quickSavePlan,
		runQuickSave,
		undoQuickSave,
		type QuickSaveDeps,
		type QuickSaveResult,
		type QuickSaveUndo
	} from '#lib/brew/quick-save.js';
	import { loadProfile, loadSaved, pickBrewProfile, pickBrewRecipe, pickDialIn, pickSavedRecipe, profileLoadVerdict, SaveOrigin } from '#lib/brew/load-verdict.js';
	import { keepToastsAbove } from '#lib/components/shared/toast-inset.svelte.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { getActiveShotStore, getBrewContext, getMachineReadout } from '#lib/state/index.js';
	import { BrewParamState, DEFAULT_BREW_PARAMS, type BrewParamSeed, type CupAccess } from './brew-params.svelte';
	import ExtractionTimer from './ExtractionTimer.svelte';
	import ChannelReadout from './ChannelReadout.svelte';
	import PhaseIndicatorCard from './PhaseIndicatorCard.svelte';
	import MaxStopConditionsCard, { type StopConditionRow } from './MaxStopConditionsCard.svelte';
	import BrewHeader, { type RecipeHeader } from './BrewHeader.svelte';
	import { type PickerItem } from './HeaderPicker.svelte';
	import RecipeRunner from './manual/RecipeRunner.svelte';
	import { targetText } from '#lib/brew/lead-card.js';
	import { PressGuard, type Control } from '#lib/brew/press-guard.js';
	import { milkText, secondsText, tempText } from '#lib/steam/copy.js';
	import ProfilePreview from '#lib/components/profiles/ProfilePreview.svelte';
	import RecipeShotSteps from './manual/RecipeShotSteps.svelte';
	import type { StepList } from './manual/step-rows.js';
	import RecipeDocEditor from '#lib/components/recipes/RecipeDocEditor.svelte';
	import type { RecipeDocJson } from '#lib/brew/recipe-doc.js';
	import { docPickerRow, docRecipeLine, previewSteps, RecipeRun, HAND_FEET, pressId, samePress, shotProfiles, STARTS, stopsFlow, waterCountingDown, type FlowStop, type FootPress } from '#lib/brew/recipe-run.svelte.js';
	import { describeError } from '#lib/utils/error.js';
	import { DeviceRole, RunPhase, StartPolicy, StepGroup, StepKindName, StepStatus, TargetMode, WaterFollowKind, type StepView, type WaterPourView } from '#lib/core/crema-core.js';
	import RecipeEditor from '#lib/components/brewlog/RecipeEditor.svelte';
	import {
		brewPickLock,
		getBrewSelectionStore,
		recipeSummary
	} from '#lib/brew/selection.svelte.js';
	import { recipesOffLine } from '#lib/history/opening.svelte.js';
	import {
		getRecipeStore,
		type RecipeRow,
		isBuiltinRecipe,
		newRecipeFor,
		recipeEstimateLabel
	} from '#lib/brew/recipes.svelte.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import type { BrewRecipe } from '#lib/core/crema-core.js';
	import LiveChart from './LiveChart.svelte';
	import BehindLabel from './BehindLabel.svelte';
	import ChartModal from '#lib/components/shared/ChartModal.svelte';
	import QuickSheet from './QuickSheet.svelte';
	import type { RecipeSheet } from './recipe-sheet.js';
	import CupChip from './CupChip.svelte';
	import CupLines from './CupLines.svelte';
	import CupSheet from './manual/CupSheet.svelte';
	import LastShotCard from './LastShotCard.svelte';
	import SaverAllowChip from '#lib/saver/SaverAllowChip.svelte';
	import { getSaverPrefs } from '#lib/saver/prefs.svelte.js';
	import DialInCard from './DialInCard.svelte';
	import { takePendingDialIn } from './dial-in.svelte';
	import {
		applyDialInPlan,
		dialInContext,
		dialInPlan,
		dialInShot
	} from '#lib/brew/dial-in-plan.js';
	import { getHistoryStore, peaksOf, yieldOf, type AnyShot } from '#lib/history/index.js';
	import { bagRows, getHistoryReads, lastGrinds, newestRow, runRow, runStepRow } from '#lib/history/reads.svelte.js';
	import PowerButton from '#lib/components/PowerButton.svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { beanEditPath } from '#lib/beans/editor-path.js';
	import { promptDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import PhoneOverflowSheet, { type OverflowItem } from '#lib/shell/PhoneOverflowSheet.svelte';
	import {
		readinessLabel,
		UNKNOWN_VALUE,
		brewReadiness,
		estimatedShotSeconds,
		modeChipSubs,
		peakPressureBar,
		type ModeState
	} from '#lib/brew/phone-brew.js';
	import { rankBeansForPicker as rankForPicker } from '#lib/bean/picker.js';
	import { rankForPicker as rankProfilesForPicker } from '#lib/profiles/library-view.js';
	import PhoneBrewStrip, {
		type StripBeanRow,
		type StripProfileRow,
		type StripRecipeRow
	} from './PhoneBrewStrip.svelte';
	import PhoneDualChip from './PhoneDualChip.svelte';
	import PhoneMachineStats from './PhoneMachineStats.svelte';
	import PhoneModeBanner from './PhoneModeBanner.svelte';
	import PhoneQuickSheet from './PhoneQuickSheet.svelte';
	import PhoneReadyCard from './PhoneReadyCard.svelte';
	import TimeToReadyTimer from './TimeToReadyTimer.svelte';
	import { TtrStatus } from '#lib/core/crema-core.js';
	import PhoneShotTimer from './PhoneShotTimer.svelte';
	import { getScaleButtonFeedback } from '#lib/scale/button-feedback.svelte.js';

	let { ui

	/** The live UI snapshot from the shared orchestrator. */
	 }: { ui: UiSnapshot } = $props();

	// ── App context (real — orchestrator for write actions) ─────────────
	/** Live ref to the shared CremaApp; used for the mode-chip writes. */
	const appCtx = getCremaAppContext();
	/** The CremaApp orchestrator, or `null` while the core is loading. */
	const app = $derived(appCtx().app);

	// ── Profile library (real — the lib/profiles store) ──────────────────
	/** The shared profile library — the source of pinned favorites + active. */
	const profileStore = getProfileStore();
	const brew = getBrewContext();
	const machine = getMachineReadout();
	void profileStore.ensureLoaded();

	// ── Mode chips (Steam / Hot water / Flush) ───────────────────────────
	//
	// Derives a coarse `'idle' | 'steaming' | 'dispensing' | 'flushing'`
	// state from the live MachineState the DE1 reports. Espresso is NOT
	// represented here — the big Start button in the foot handles it; the
	// chip row is for service modes only.
	//
	// `ready` gates on de1State === 'ready' (matches the floating
	// PowerButton's threshold so the user only sees actionable controls).
	const modeState = $derived.by<ModeState>(() => {
		switch (ui.machineStateName) {
			case MachineState.Steam:
				return 'steaming';
			case MachineState.HotWater:
				return 'dispensing';
			case MachineState.HotWaterRinse:
				return 'flushing';
			default:
				return 'idle';
		}
	});
	const modeReady = $derived(ui.de1State === 'ready');
	// ── Steam from milk weight (#848) ────────────────────────────────────
	const steam = getSteamMilkStore();
	/** The steam running now, with when it stops; null outside one. */
	const steamRun = $derived(modeState === 'steaming' ? (steam.view?.running ?? null) : null);
	/** The steam card at rest: the steam just ended, or the last milk weigh. */
	const steamRest = $derived(
		modeState === 'idle' && !ui.shotInProgress && (steam.view?.topUp || steam.view?.note) ? steam.view : null
	);

	// Every tap sends its request, on every machine (#808, #811), as
	// de1app's `start_*` do: a machine that starts flows only from its group
	// head lights the matching button and waits for the press. Brew looks
	// the same whatever the machine; the core words a slow start.

	/** The recipe runner's Steam step: write RequestedState; cancel returns to Idle. */
	function tapSteam(): void {
		void appCtx().app?.requestMachineState(MachineState.Steam);
	}
	function cancelMode(): void {
		void appCtx().app?.requestMachineState(MachineState.Idle);
	}
	/**
	 * A Steam, Hot water or Flush chip's tap (X60): it does what the chip
	 * showed when touched, `showedStop` for its run's Stop. The core's
	 * `mode_tap` decides: a Stop always goes at once, and a start does
	 * nothing for a second after a run ends. `mode` is the chip's run.
	 */
	function modeTap(mode: MachineState, showedStop: boolean, touchedAt: number): void {
		// The tap that closed a sheet over the chip, or its double tap's second. A Stop never waits.
		if (!showedStop && pressGuard.early(touchedAt)) return;
		const ended = ui.runEndedAt;
		const input: ModeTapInput = ended === null ? { showedStop } : { showedStop, sinceRunEndMs: performance.now() - ended };
		let tap: ModeTap;
		try {
			tap = JSON.parse(modeTapJson(JSON.stringify(input))) as ModeTap;
		} catch {
			tap = showedStop ? ModeTap.Stop : ModeTap.Nothing;
		}
		if (tap === ModeTap.Stop) cancelMode();
		else if (tap === ModeTap.Start) void appCtx().app?.requestMachineState(mode);
	}

	// ── Unit preferences (real — the lib/settings store) ─────────────────
	/** The shared app-preferences store — drives every readout's display unit. */
	const settings = getSettingsStore();
	/** The live preference bundle — reactive; a unit change re-renders readouts. */
	const prefs = $derived(settings.current);

	// ── Live mode telemetry — drives the head pill's progress bar
	/**
	 * The resolved service-mode targets — steam / hot-water / flush temps,
	 * volumes, and timeout ceilings. The precedence per field (live machine
	 * value from the connect-time `ShotSettings` / `FlushTemp`-MMR reads →
	 * the user's Quick Controls value → legacy de1app default, with a
	 * partial payload's literal `0` treated as missing) lives in the core —
	 * `de1_domain::resolve_mode_targets`, review #41: this derivation and
	 * Android's `ModeTargets.kt` had drifted. The raw deci-°C FlushTemp MMR
	 * word crosses as-is; the ÷10 lives core-side too.
	 */
	// `$derived.by(fn)` rather than `$derived(value)` so the closure runs
	// lazily — `params` is declared later in the file, and a non-lazy
	// expression would hit the temporal-dead-zone error.
	const modeTargets = $derived.by<ModeTargets>(() => {
		const inputs: ModeTargetInputs = {
			machineSteamTempC: ui.de1ShotSettings?.steamTemp,
			machineSteamTimeoutS: ui.de1ShotSettings?.steamTimeout,
			machineHotWaterTempC: ui.de1ShotSettings?.hotWaterTemp,
			machineHotWaterTimeoutS: ui.de1ShotSettings?.hotWaterTimeout,
			machineFlushTempDeciC: machine.flushTempC ?? undefined,
			qcSteamTempC: params.current.steamTemp,
			qcSteamTimeS: params.current.steamTime,
			qcHotWaterTempC: params.current.waterTemp,
			hotWater: ui.hotWaterTarget ?? undefined,
			qcFlushTempC: params.current.flushTemp,
			qcFlushTimeS: params.current.flushTime
		};
		return JSON.parse(wasmResolveModeTargets(JSON.stringify(inputs))) as ModeTargets;
	});
	/** The hot-water copy follows the user's weight and volume units. */
	const hotWaterUnits = $derived({ weightUnit: prefs.weightUnit, volumeUnit: prefs.volumeUnit });
	/** Per-mode target ceilings — the timeouts the firmware enforces. */
	const MODE_TARGET_SEC = $derived.by<
		Record<'steaming' | 'dispensing' | 'flushing', number>
	>(() => ({
		steaming: modeTargets.steamTimeoutS,
		// Time mode's seconds; volume and ratio pours have no time target (the
		// 60 s backstop isn't the dose), so no progress bar.
		dispensing: ui.hotWaterTarget ? hotWaterTargetSeconds(ui.hotWaterTarget) : 0,
		flushing: modeTargets.flushTimeS
	}));
	/**
	 * The resting chip sub-labels — the *target* (set) values the firmware
	 * will hold during the session, formatted from {@link modeTargets}.
	 * While a mode runs the chip swaps to a live `elapsed / total` counter,
	 * so the chip says "what will happen" until it says "what's happening."
	 */
	const MODE_TARGET_LABEL = $derived.by<
		Record<'steaming' | 'dispensing' | 'flushing', string>
	>(() => ({
		steaming: `${formatTemp(modeTargets.steamTempC, prefs.tempUnit)} · ${modeTargets.steamTimeoutS} s`,
		// The amount is the core's resolved target, never the machine echo
		// (which can carry the 250 ml scale backstop).
		dispensing: ui.hotWaterTarget
			? `${formatTemp(modeTargets.hotWaterTempC, prefs.tempUnit)} · ${hotWaterRestingAmount(ui.hotWaterTarget, hotWaterUnits)}`
			: formatTemp(modeTargets.hotWaterTempC, prefs.tempUnit),
		flushing: `${formatTemp(modeTargets.flushTempC, prefs.tempUnit)} · ${modeTargets.flushTimeS} s`
	}));
	/**
	 * `performance.now()` when the DE1 transitioned into the current
	 * service mode — a pure `$derived` keyed off `modeState`. Recomputes
	 * (and re-anchors to the wall clock) exactly when `modeState`
	 * changes, so an idle → non-idle flip yields a fresh `t = 0` and a
	 * non-idle → non-idle flip (cancel-and-restart) re-anchors cleanly
	 * too. The associated `modeNowMs` is a tiny write-only effect that
	 * ticks every 250 ms while a mode is active, giving the progress
	 * bar a smooth fill without coupling to the BLE telemetry cadence.
	 */
	const modeStartedAtMs = $derived<number | null>(
		modeState === 'idle' ? null : performance.now()
	);

	// Heater readiness, distinct from `modeReady` (which is BLE reachability).
	// Steam has its own boiler; Coffee, Hot water and Flush all draw on the
	// group, so they share one signal. Both rules live in core so the three
	// shells cannot drift (the Android phone had its own hardcoded 130 °C).
	const steamHot = $derived(
		wasmSteamAtTemperature(ui.latestTelemetry?.steamTemp ?? undefined, modeTargets.steamTempC)
	);
	const groupHot = $derived(wasmGroupAtTemperature(ui.machineSubstate ?? undefined));

	/**
	 * The temperature channel follows the running mode (geota/crema#57).
	 * During steam or hot water the group temperature is not what the user is
	 * watching; the displaced channel is DEMOTED to the secondary rather than
	 * dropped, and label/icon/colour move together so the tile can never read
	 * as a mislabelled "COFFEE 150°". Only the LABEL moves — the thermometer
	 * and the temperature colour identify the channel, and this is the
	 * temperature card in every mode. Espresso and Flush are both group-path,
	 * so Coffee stays primary for them.
	 */
	const tempChannel = $derived.by(() => {
		if (modeState === 'steaming')
			return {
				icon: 'thermometer', label: 'STEAM', color: 'var(--tel-temp)',
				value: steamTempM.value, unit: steamTempM.unit,
				target: convertTemp(modeTargets.steamTempC, prefs.tempUnit).value,
				secondaryLabel: 'COFFEE', secondaryValue: tempM.value, secondaryUnit: tempM.unit
			};
		// Hot water shows the MIX reading — the blended water the DE1 actually
		// delivers — promoted from its usual secondary slot. No new channel, so
		// no claim about which heater feeds the tap.
		if (modeState === 'dispensing')
			return {
				icon: 'thermometer', label: 'WATER', color: 'var(--tel-temp)',
				value: mixTempM.value, unit: mixTempM.unit,
				target: convertTemp(modeTargets.hotWaterTempC, prefs.tempUnit).value,
				secondaryLabel: 'COFFEE', secondaryValue: tempM.value, secondaryUnit: tempM.unit
			};
		return {
			icon: 'thermometer', label: 'COFFEE', color: 'var(--tel-temp)',
			value: tempM.value, unit: tempM.unit,
			target: brewTempTarget.value,
			secondaryLabel: 'WATER', secondaryValue: mixTempM.value, secondaryUnit: mixTempM.unit
		};
	});
	let modeNowMs = $state(0);
	// Tick: pure write — seeds `modeNowMs` to the current wall clock on
	// transition (so the first frame reads elapsed ≈ 0) and ticks it every
	// 250 ms while a mode is active. No own-state read.
	$effect(() => {
		if (modeState === 'idle') return;
		modeNowMs = performance.now();
		const id = window.setInterval(() => {
			modeNowMs = performance.now();
		}, 250);
		return () => window.clearInterval(id);
	});
	/**
	 * Seconds the active mode has run (0 when idle). Steam reads the core's
	 * count of flowing steam on the same tick, so warm-up and the puff hold
	 * the clock (#655); hot water and flush keep the wall clock.
	 */
	const modeElapsedSec = $derived.by(() => {
		if (modeStartedAtMs === null) return 0;
		if (modeState === 'steaming') return (app?.steamSteamingElapsedMs(modeNowMs) ?? 0) / 1000;
		return Math.max(0, (modeNowMs - modeStartedAtMs) / 1000);
	});
	/** Target seconds for the active mode — 0 when idle. */
	const modeTargetSec = $derived(
		modeState === 'idle' ? 0 : (steamRun?.stopsAtS ?? MODE_TARGET_SEC[modeState])
	);
	/** Progress percentage 0-100 for the mode card's bar. */
	const modeProgressPct = $derived(modeTargetSec > 0
		? Math.min(100, modeElapsedSec / modeTargetSec * 100)
		: 0);
	/**
	 * The hot water running now, as the core reads it (`waterPour`): asked
	 * again on every snapshot and tick, as its estimate grows without either.
	 */
	const waterView = $derived.by<WaterPourView | null>(() => {
		void ui;
		void modeNowMs;
		return modeState === 'dispensing' ? (app?.waterPour?.() ?? null) : null;
	});
	/** That pour in words: "62 of 108 g". */
	const pour = $derived(waterView && pourWords(waterView, modeElapsedSec, prefs.weightUnit));
	/**
	 * Everything the mode card needs that varies by mode. The label is the
	 * NOUN, matching the foot chips — the extraction timer's step line already
	 * carries the gerund, and the same word in two places two cards apart reads
	 * as a rendering fault. Hot water's fixed target is its VOLUME rather than a
	 * temperature: the millilitres are what the user set, and the temperature
	 * is already promoted into the temperature channel while it dispenses.
	 */
	/** The mode card's fixed hot-water target: the ml poured, or time mode's
	 *  seconds ("no limit" when it pours until stopped). */
	function hotWaterCardTarget(): { value: string; unit: string } {
		const t = ui.hotWaterTarget;
		if (t?.mode === HotWaterMode.Time) {
			return t.timeS == null ? { value: 'no limit', unit: '' } : { value: String(Math.round(t.timeS)), unit: 's' };
		}
		return convertVolume(t?.volumeMl, prefs.volumeUnit);
	}
	const modeCardView = $derived.by(() => {
		if (modeState === 'dispensing')
			return {
				label: 'Hot water',
				icon: 'drop',
				color: 'var(--mc-water)',
				target: hotWaterCardTarget()
			};
		if (modeState === 'flushing')
			return {
				label: 'Flush',
				icon: 'sparkle',
				color: 'var(--mc-flush)',
				target: convertTemp(modeTargets.flushTempC, prefs.tempUnit)
			};
		return {
			label: 'Steam',
			icon: 'cloud',
			color: 'var(--mc-steam)',
			target: convertTemp(modeTargets.steamTempC, prefs.tempUnit)
		};
	});
	/**
	 * Per-chip sub line — the resting target when idle, a live
	 * `elapsed / total s` counter while the chip's mode is the one
	 * running.
	 */
	const steamChipSub = $derived(
		modeState === 'steaming'
		? `${modeElapsedSec.toFixed(1)} / ${modeTargetSec.toFixed(1)} s`
			: MODE_TARGET_LABEL.steaming
	);
	/** The Steam chip's line while a milk probe is in charge (#857); else null. */
	const probe = getMilkProbeStore();
	const probeChipSub = $derived.by(() => {
		if (modeState === 'steaming') {
			const run = steamRun && !steamRun.puffing ? probeRun(probe.view, steamRun.stopsAtS ?? null, prefs.tempUnit) : null;
			return !run?.leads ? null : run.stopNow ? 'stop now' : `${run.reading} → ${run.to}`;
		}
		if (!probe.stopsNext) return null;
		const to = milkTemp(probe.view?.targetC, prefs.tempUnit);
		return phoneLayout.current ? to : `milk to ${to}`;
	});
	const waterChipSub = $derived(
		pour ? pour.chip : modeState === 'dispensing' && ui.hotWaterTarget
			? hotWaterRunning(ui.hotWaterTarget, modeElapsedSec, hotWaterUnits)
			: MODE_TARGET_LABEL.dispensing
	);
	const flushChipSub = $derived(
		modeState === 'flushing'
		? `${modeElapsedSec.toFixed(1)} / ${modeTargetSec.toFixed(1)} s`
			: MODE_TARGET_LABEL.flushing
	);
	/** The same chips' shorter lines on the phone (Android `ModeCluster`). */
	const phoneChipSubs = $derived({
		...modeChipSubs({
			mode: modeState,
			elapsedS: modeElapsedSec,
			targets: steamRun?.stopsAtS == null ? modeTargets : { ...modeTargets, steamTimeoutS: steamRun.stopsAtS },
			hotWater: ui.hotWaterTarget ?? null,
			tempUnit: prefs.tempUnit,
			units: hotWaterUnits,
			// The targets resolve from the user's Quick Controls without a machine,
			// so they are only unknown until the app has loaded.
			known: app !== null
		}),
		...(pour ? { water: pour.phoneChip } : {})
	});

	/** The real pinned profiles, shown as favorite chips in the Quick Sheet. */
	const pinnedProfiles = $derived(profileStore.all.filter((p) => p.pinned));

	/**
	 * The profile the brew page should display — routed through
	 * {@link BrewContext.activeProfile}, so the in-flight shot's
	 * profileName (live or replay META) resolves through the library
	 * before falling back to the user's currently-active selection. Same
	 * shape as `profileStore.get(...)` — components downstream don't need
	 * to know about the in-flight branch.
	 */
	const activeProfile = $derived(brew.activeProfile);

	// ── Bean library — drives the bean half of the unified favourites strip ─
	/** The shared bean library — pinned beans + roasters + active pointer. */
	const beanLibrary = getBeanStore();
	/** Brew's grind for the next shot (#488): per device, persisted. */
	const brewGrind = getBrewGrind();
	/**
	 * The pinned beans shown alongside profiles in the Quick Sheet's unified
	 * favourites strip. "Pinned" = favourited and not archived; an archived
	 * bag is a finished one, which should not appear in the brew picker.
	 */
	const pinnedBeans = $derived(
		beanLibrary.beans.filter((b) => b.favourite && b.archivedAt == null)
	);
	/**
	 * Set the active bean from the strip — same idiom as `selectFavorite` for
	 * profiles, so picking a bag from the QC strip activates it for the brew.
	 */
	function selectBean(bean: Bean): void {
		activateBean(bean.id);
	}

	// ── Quick Sheet local control state ──────────────────────────────────
	/**
	 * The brew-target seed for the Quick Sheet params — a pure `$derived`. When
	 * a profile is active its dose / yield / brew temp / pre-infusion win; with
	 * no active profile the Settings brew defaults seed it instead (D2 — the
	 * yield is `dose × ratio`, the `defaultRatio` being the `x` in `1:x`).
	 *
	 * This is the seed `BrewParamState` mirrors: a stepper edit reassigns the
	 * param `$derived` away from this seed, and a genuine seed change (a
	 * different profile, an edited Settings default) re-seeds it — no sentinel,
	 * no state-syncing `$effect`.
	 */
	/** What Quick Controls sets the next cup of: a recipe's one shot, as the recipe has it, else the active profile. */
	const dialProfile = $derived.by(() => shotOwn ?? activeProfile);
	/** Its brew-temperature dial range and anchor (core-owned). */
	const activeBrewTempRange = $derived(dialProfile ? brewTempRange(dialProfile) : null);
	/** Its pre-infusion dial (core-owned range, seed, adjustable). */
	const activePreinfusionDial = $derived(dialProfile ? preinfusionDial(dialProfile) : null);
	/** The level under this cup: the recipe's or the profile's own values, or the app defaults (↺'s target). */
	const belowSeed = $derived.by<BrewParamSeed>(() => {
		if (dialProfile) {
			// The core's anchor (the profile's own brew temp) and pre-infusion
			// total — the values an override is measured from.
			return {
				dose: dialProfile.dose,
				yield: dialProfile.yieldOut,
				brewTemp: activeBrewTempRange?.anchor ?? dialProfile.brewTemp,
				preinf: activePreinfusionDial?.seconds ?? 0
			};
		}
		return {
			dose: prefs.defaultDoseG,
			yield: prefs.defaultDoseG * prefs.defaultRatio,
			brewTemp: prefs.defaultBrewTempC,
			preinf: prefs.defaultPreinfusionS
		};
	});
	/**
	 * The next cup as the core resolves it (#662): this cup's changes over the
	 * profile, or the app defaults with none. The steppers show it; until the
	 * first read, the level below.
	 */
	const resolved = $derived(app?.resolvedCup ?? null);
	// Settings › Brew defaults are the level under a profile: the core
	// resolves the next cup again when they change.
	$effect(() => {
		void [prefs.defaultDoseG, prefs.defaultRatio, prefs.defaultBrewTempC, prefs.defaultPreinfusionS];
		// The cup view's words follow the units.
		void [prefs.tempUnit, prefs.weightUnit];
		untrack(() => void app?.refreshCup());
	});
	const paramSeed = $derived.by<BrewParamSeed>(() =>
		resolved
			? {
					dose: resolved.dose.value,
					yield: resolved.yieldG.value,
					brewTemp: resolved.brewTemp.value,
					preinf: resolved.preinf.value
				}
			: belowSeed
	);
	/** The core's cup field for each of the Quick Sheet's four cup keys. */
	const CUP_FIELD: Record<keyof BrewParamSeed, CupField> = {
		dose: CupField.Dose,
		yield: CupField.Yield,
		brewTemp: CupField.BrewTemp,
		preinf: CupField.Preinf
	};
	/** A value this cup set (typed: a weighed dose is upright, and stays on Save). */
	function fromCup(key: keyof BrewParamSeed): boolean {
		if (!resolved) return false;
		const v = key === 'yield' ? resolved.yieldG : resolved[key];
		return v.from === Level.Cup && v.note !== SourceNote.Weighed;
	}
	/** This cup's changes as the core's `CupChanges`: what a Save writes to the profile. */
	function cupChanges(): ProfileFingerprintOverrides {
		if (!resolved) return {};
		const out: ProfileFingerprintOverrides = {};
		if (fromCup('dose')) out.dose = resolved.dose.value;
		if (fromCup('yield')) {
			if (resolved.yieldTarget.mode === 'ratio') out.ratio = resolved.yieldTarget.value;
			else out.yield = resolved.yieldG.value;
		}
		if (fromCup('brewTemp')) out.brewTemp = resolved.brewTemp.value;
		if (fromCup('preinf')) out.preinf = resolved.preinf.value;
		return out;
	}
	/**
	 * The Quick Sheet's parameter model. Its dose / yield / temp / pre-infusion
	 * track {@link paramSeed} so the header, the ratio readout and the steppers
	 * all agree; the steppers may then edit it locally. On Start the live
	 * snapshot is frozen onto the orchestrator and drives the actual shot.
	 */
	// Quick Sheet steam / hot-water key → its persisted Settings field (issue
	// 14). These three share the cuuid_0B packet with the hot-water dose (which
	// the Hot water card stores itself); the rest persist via literal keys in
	// their own `case`.
	const QC_SETTING = {
		steamTime: 'qcSteamTimeS',
		steamTemp: 'qcSteamTempC',
		waterTemp: 'qcHotWaterTempC'
	} as const;

	/** This cup's values as the Quick Sheet reads and writes them. */
	const cupAccess: CupAccess = {
		fromCup,
		write: (key, value) => void app?.setCupValue(CUP_FIELD[key], value),
		reset: () => {
			void app?.resetCup();
			// The recipe's Steam step is this cup's too (#1207).
			if (steamCup && (steamCup.step.setMilkG != null || steamCup.step.setS != null)) steamCup.set(null);
		},
		below: () => belowSeed,
		changes: () => {
			const c = cupChanges();
			const out: Partial<BrewParamSeed> = {};
			if (c.dose !== undefined) out.dose = c.dose;
			if (c.yield !== undefined) out.yield = c.yield;
			if (c.brewTemp !== undefined) out.brewTemp = c.brewTemp;
			if (c.preinf !== undefined) out.preinf = c.preinf;
			return out;
		},
		yieldTarget: () => resolved?.yieldTarget ?? null,
		setYieldMode: (mode) => void app?.setCupYieldMode(mode),
		writeRatio: (x) => void app?.setCupValue(CupField.Ratio, x)
	};
	const params = new BrewParamState(
		() => paramSeed,
		(key, value) => {
			if (typeof value !== 'number') return;
			// The yield needs no push of its own: it rides the overrides into the
			// core's desired profile (the effect below), and the core takes the
			// stop target from there (`DESIGN.md` §3.10), Reset included.
			switch (key) {
				case // Steam temp/time + the hot-water temperature share the one
				// cuuid_0B packet with the hot-water dose — persist, then the
				// app's one push sends them from the settings store (issue 14).
				// The steam time goes as the user's own, which wins over one
				// set from milk weight (#1095).
				'steamTime':
				case 'steamTemp':
				case 'waterTemp': {
						settings.set(QC_SETTING[key as keyof typeof QC_SETTING], value);
						if (key === 'steamTime') void app?.setSteamTime(value);
						else void app?.pushSteamHotwater();
						break;
					}
				case // Steam flow + flush temp/time are standalone MMR writes.
				'steamFlow':
					settings.set('qcSteamFlowMlS', value);
					void app?.setSteamFlow(value);
					break;
				case 'flushTime':
					settings.set('qcFlushTimeS', value);
					void app?.setFlushTimeoutS(value);
					break;
				case 'flushTemp':
					settings.set('qcFlushTempC', value);
					void app?.setFlushTemp(value);
					break;
			}
		},
		// Seed the steam / hot-water / flush params from the persisted Quick
		// Sheet values so they stick across reloads. Read `untrack`ed: this is a
		// one-time default source, not a live dependency — otherwise every QC
		// edit (which persists to `prefs`) would re-run `current` and wipe the
		// user's dose / yield / brew overrides back to the profile seed.
		() =>
			untrack(() => ({
				steamTime: prefs.qcSteamTimeS,
				steamFlow: prefs.qcSteamFlowMlS,
				steamTemp: prefs.qcSteamTempC,
				waterTemp: prefs.qcHotWaterTempC,
				flushTime: prefs.qcFlushTimeS,
				flushTemp: prefs.qcFlushTempC
			})),
		() => activeBrewTempRange,
		() => activePreinfusionDial,
		// The four cup keys are the core's (#662): edits go to its cup setters.
		cupAccess
	);
	/**
	 * This cup's changes as the core keeps them (already normalised against
	 * the profile) — what the shot runs with and what a Save writes.
	 */
	function effectiveOverrides(): ProfileFingerprintOverrides {
		return cupChanges();
	}

	/**
	 * Quick Controls' Save (save-boundaries review F1, Android parity): each
	 * changed part to its owner — the grind to the active bag, the recipe
	 * dials to a custom profile in place (Undo in the message) or, for a
	 * built-in, to a named copy, made active unless the pick lock holds it
	 * back ("Load now" in the message, #611). Nothing is written until the
	 * user confirms; cancelling the name prompt writes nothing. See
	 * `#lib/brew/quick-save.js`.
	 */
	/**
	 * What runs, as the pick lock reads it: a shot or its start (Android's
	 * `shotInProgress || shotStarting`), from this dashboard's snapshot. A recipe run's lock is the
	 * core's own gate (`recipeBootPickLock`).
	 */
	const lockInput = $derived({
		shotRunning: ui.shotInProgress || ui.shotStarting,
		guidedBrewRunning: false
	});
	/**
	 * What the active grinder is set to now while the connected grinder is
	 * linked to it, as JSON: read on each reading (the core's view isn't
	 * reactive), and only a changed value moves Save's plan.
	 */
	const grinderSettingsJson = $derived.by(() => {
		void ui.grinder.reading;
		const live = app?.grinderSettingsFor(beanLibrary.activeGrinder?.id) ?? null;
		return live === null ? null : JSON.stringify(live);
	});
	/** The armed recipe with this cup's values in it: where Save puts them (#1390). */
	const recipeToSave = $derived(ofBrewsRecipe((doc) => app?.recipeToSave(doc)));
	/** What `save` has for the recipe on Brew. */
	function ofBrewsRecipe(save: (doc: RecipeRow) => QuickSaveRecipe | null | undefined): QuickSaveRecipe | null {
		// A typed dose needs no run: the recipe only has to be picked (#1215).
		for (const id of new Set([app?.localRecipeView?.recipeId, selection.runnerRecipe?.id])) {
			const doc = id ? getRecipeStore().doc(id) : null;
			const plan = doc ? save(doc) : null;
			if (plan) return plan;
		}
		return null;
	}
	const savePlan = (toProfile: boolean, recipe: QuickSaveRecipe | null = recipeToSave) =>
		quickSavePlan({
			bean: beanLibrary.activeBean,
			grinder: beanLibrary.activeGrinder,
			brewGrind: brewGrind.value,
			profile: activeProfile ?? null,
			overrides: activeProfile ? effectiveOverrides() : {},
			lock: lockInput,
			grinderSettings: grinderSettingsJson === null ? null : (JSON.parse(grinderSettingsJson) as GrinderSyncSettings),
			recipe,
			toProfile
		});
	const quickSave = $derived(savePlan(false));
	const quickSaveDeps: QuickSaveDeps = {
		beans: {
			getBean: (id) => beanLibrary.getBean(id),
			// With the grinder linked and connected, its preset and speeds now
			// are saved with the grind (grind-by-weight, Brew's Save).
			saveBagGrind: (beanId, grinder, grind) =>
				beanLibrary.saveBagGrind(beanId, grinder, grind, app?.grinderSettingsFor(grinder?.id) ?? null),
			storeBagFromCore: (bean) => beanLibrary.storeBagFromCore(bean)
		},
		profiles: profileStore,
		recipes: getRecipeStore(),
		bake: effectiveCremaProfile,
		newId: newProfileId,
		// The core ends this cup as saved to the copy before it is picked.
		beforeActivate: (copy) => void app?.cupSaved(copy),
		pickCopy: (copy, make) => {
			const plan = loadSaved(copy.id, copy.name, SaveOrigin.QuickControls, make);
			return plan.load ? null : (plan.note ?? '');
		},
		pickRecipeCopy: (id, _name, from) => {
			let held: string | null = null;
			// The copy has the dose now: leaving `from` loses nothing.
			app?.brewDoseSavedAway(from);
			if (!pickSavedRecipe(id, (message) => (held = message), true)) {
				app?.brewDoseSavedAway(null);
				return held ?? '';
			}
			recipeRun.savedAs(from, id);
			return null;
		}
	};
	/** The last Save's message: a newer Save replaces it, so an older Undo can't linger. */
	let quickSaveToast: number | null = null;

	/** Tell the core what a Save, or its Undo, left in the armed recipe. */
	async function recipeStored(doc: RecipeRow, cup: unknown, undo: boolean): Promise<void> {
		// With no run armed, the core has the recipe from the pick alone.
		if (!(cup as { runId?: string } | null)?.runId) return;
		const refused = await app?.recipeSaved(doc, shotProfiles(JSON.stringify(doc)), cup, undo);
		if (refused) toast.info(refused);
	}

	/** `to`: "Save as new…", or "Save to profile instead…" of an armed recipe. `done`: what the Done line's Save writes. */
	async function runSave(to: 'owner' | 'new' | 'profile' = 'owner', done?: QuickSaveRecipe): Promise<void> {
		const asNew = to === 'new';
		// This cup as the core holds it now: a Save right after a tap writes
		// the tap (#751 review).
		await app?.refreshCup();
		const plan = to === 'profile' ? savePlan(true) : done ? savePlan(false, done) : quickSave;
		let copyName: string | null = null;
		if (plan.needsName || (asNew && plan.offersSaveAsNew)) {
			copyName =
				(
					await promptDialog({
						title: asNew ? 'Save as new profile' : 'Save a copy',
						message: plan.recipe?.copy ? 'Recipe name:' : 'Profile name:',
						initialValue: plan.copyNameSeed,
						confirmLabel: 'Save'
					})
				)?.trim() || null;
			if (!copyName) return;
		}
		const profile = activeProfile ?? null;
		let result: QuickSaveResult | null;
		try {
			result = runQuickSave(plan, quickSaveDeps, {
				profile,
				overrides: profile ? effectiveOverrides() : {},
				copyName,
				asNew
			});
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
			return;
		}
		if (!result) return;
		if (result.savedRecipe) await recipeStored(result.savedRecipe.doc, result.savedRecipe.cup, false);
		// An in-place write: the core ends this cup and takes the profile the
		// Save wrote, in one step (#662), so no target moves in between. A copy
		// made active was told before its pick; a copy held back, or the grind
		// alone, saved no cup.
		if (result.savedInPlace) await app?.cupSaved(result.savedInPlace);
		if (quickSaveToast !== null) dismissToast(quickSaveToast);
		quickSaveToast = null;
		const undo = result.undo;
		const loadNow = result.loadNow;
		if (undo) {
			quickSaveToast = toast.action(result.message, 'Undo', () => void undoSave(undo));
		} else if (loadNow) {
			quickSaveToast = toast.action(result.message, 'Load now', () => {
				quickSaveToast = null;
				if ('recipeId' in loadNow) pickBrewRecipe(loadNow.recipeId);
				else loadProfile(loadNow.profileId);
			});
		} else {
			toast.success(result.message);
		}
	}

	// ── The "This cup" chip and the ready card's lines (#662) ────────────────
	// Brew's grind, unsaved, for the core's grind line and the chip's list.
	$effect(() => {
		const bag = beanLibrary.activeBean;
		const g = grindInfo;
		const input =
			bag && g.saveGrind !== null
				? { grind: g.value, bagName: bag.name, saved: g.saved ?? undefined, autoSaved: false }
				: null;
		untrack(() => app?.setCupGrind(input));
	});
	/** The value a cup field holds now, for ↺'s Undo. */
	function cupValue(field: CupField): number | null {
		if (!resolved) return null;
		switch (field) {
			case CupField.Dose:
				return resolved.dose.value;
			case CupField.Yield:
				return resolved.yieldG.value;
			case CupField.Ratio:
				return resolved.yieldTarget.value;
			case CupField.BrewTemp:
				return resolved.brewTemp.value;
			case CupField.Preinf:
				return resolved.preinf.value;
		}
	}
	/** Whether `field` is this cup's own value now (the yield and ratio as one). */
	function cupOwns(field: CupField): boolean {
		if (!resolved) return false;
		const v =
			field === CupField.Dose
				? resolved.dose
				: field === CupField.BrewTemp
					? resolved.brewTemp
					: field === CupField.Preinf
						? resolved.preinf
						: resolved.yieldG;
		return v.from === Level.Cup && v.note !== SourceNote.Weighed;
	}
	/** ↺ on one of this cup's values, with Undo (sets it back, unless the
	 *  value was changed again since: a newer edit wins, #806 review). */
	async function resetCupItem(item: CupItem): Promise<void> {
		const before = cupValue(item.field);
		const older = () => {
			if (before !== null && !cupOwns(item.field)) void app?.setCupValue(item.field, before);
		};
		// A recipe's comes back whole, from the core alone (#1494).
		const then = app?.cupIsRecipes() ? {} : { older };
		if ((await app?.setCupValue(item.field, null)) === false || before === null) return;
		app?.offerCupUndo(`${item.label} ${item.value} reset`, then);
	}
	/** Type this cup's dose for the hand brew, or end it; the core's refusal is a message. */
	async function setBrewDose(recipeId: string, g: number | null, keepWater?: boolean): Promise<boolean> {
		const refused = await app?.setBrewDose(recipeId, g, keepWater);
		if (refused) toast.info(refused);
		return !refused;
	}
	/** Change the recipe's one shot for this cup (#1494); the core's refusal is a message. */
	async function setRecipeShot(set: Parameters<CremaCore['setRecipeShot']>[0]): Promise<void> {
		const refused = await app?.setRecipeShot(set);
		if (refused) toast.info(refused);
	}
	/** ↺ on the hand brew's typed dose, with Undo (the core's). */
	async function resetBrewDose(): Promise<void> {
		const item = app?.cupView?.brewItem;
		const id = selection.runnerRecipe?.id ?? app?.localRecipeView?.recipeId;
		if (!item || !id) return;
		if (!(await setBrewDose(id, null))) return;
		app?.offerCupUndo(`${item.label} ${item.value} reset`);
	}
	/** ↺ on the recipe's milk set for this cup (#1494). */
	async function resetCupMilk(stepId: string): Promise<void> {
		const refused = await app?.setSteamStep(runOnBrew?.runId ?? NOT_ARMED, stepId, null);
		if (refused) toast.info(refused);
	}
	/** Reset all of this cup's changes, with Undo (the core's). */
	async function resetAllCup(): Promise<void> {
		if ((await app?.resetCup()) === false) return;
		app?.offerCupUndo('This cup\u2019s changes reset');
	}
	/** Save Brew's grind to the bag (the grind line's Save). */
	function saveBrewGrind(): void {
		const bag = beanLibrary.activeBean;
		const grind = grindInfo.saveGrind;
		if (!bag || grind === null) return;
		// With the grinder linked and connected, its preset and speeds now
		// are saved with the grind (grind-by-weight, Brew's Save).
		const settings = app?.grinderSettingsFor(beanLibrary.activeGrinderId) ?? null;
		beanLibrary.saveBagGrind(bag.id, beanLibrary.activeGrinder, grind, settings);
		toast.success(`Grind ${grindInfo.value} saved to ${bag.name}`);
	}
	/** A ready-card line's button: Save what the ended cup was made with, or the grind. */
	async function cupLineAction(line: CupLine): Promise<void> {
		if (line.kind === CupLineKind.Grind) {
			saveBrewGrind();
			return;
		}
		// A recipe's made cup is on record: the next cup is no part of it (#1494).
		const done = ofBrewsRecipe((doc) => app?.recipeDoneSave(doc));
		if (done) return runSave('owner', done);
		if (app?.cupIsRecipes()) {
			// The next cup has begun, or another recipe was picked: the line goes too.
			toast.info('That cup can’t be saved any more');
			return void app.refreshCup();
		}
		// A profile's come back as this cup, then Save writes them; when
		// nothing came back (the window passed), nothing is saved.
		if (!(await app?.undoCupEnd())) return;
		await tick();
		await runSave();
	}

	/** Undo an in-place Save: the profile (if unchanged since) and this cup it ended. */
	async function undoSave(u: QuickSaveUndo): Promise<void> {
		quickSaveToast = null;
		let r: ReturnType<typeof undoQuickSave>;
		try {
			r = undoQuickSave(u, quickSaveDeps);
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
			return;
		}
		if (r.recipeRestored) await recipeStored(r.recipeRestored, u.cup, true);
		if (r.profileRestored && u.previous && profileStore.activeId === u.core.profileId) {
			await tick();
			// The cup comes back unless a value moved since (the core closes
			// its Undo window on any new change).
			await app?.undoCupEnd(u.previous);
		}
		toast.info(r.message);
	}
	/**
	 * Whether the Quick Sheet is docked open. Starts hidden — the dashboard is
	 * the primary view; the header's QuickPill opens the sheet, and its Close
	 * button or a scrim tap dismisses it again.
	 */
	// The grind stepper shows Brew's grind (#488, review F9; DESIGN "No grind
	// set is its own state"): per device, persisted, and reset only by a bag
	// or grinder pick (`activateBean`, `selectGrinder`, through the core's
	// pick order). A library write — a shot's debit, a sync, a favourite —
	// never touches it, so an unsaved grind is never snapped back
	// (REVIEW-497 M1). Not set, it shows blank: no placeholder number.

	let quickSheetOpen = $state(false);
	/**
	 * Whether the DE1 is currently running an espresso shot — strict
	 * equality on the typed state name covers every Espresso substate
	 * (Heating, Stabilising, Preinfusion, Pouring, Ending). Honest,
	 * two-way: a shot the user kicks off via the on-machine touch button
	 * reads as running here too, and the dashboard's Stop button can end
	 * it.
	 */
	const running = $derived(ui.machineStateName === MachineState.Espresso);
	/**
	 * The big button reads Stop: a shot runs, or a start is still pending
	 * (sync, pre-shot flush, waiting for Espresso). Stop then cancels the
	 * start, so a stopped pre-flush never ends in a shot (05 F2).
	 */
	const stoppable = $derived(running || ui.shotStarting);
	/**
	 * What Brew's own Stop does now, for a recipe, which hides
	 * it: a shot's, or a service mode's. None for a steam that an app stop
	 * isn't known to end, as on the steam card.
	 */
	const flowStop = $derived.by<FlowStop>(() => {
		if (stoppable) return 'stop';
		if (modeState === 'idle') return null;
		if (steamRun?.appStop === false) return 'none';
		return steamRun?.puffing ? 'purge' : 'stop';
	});

	const p = $derived(params.current);

	// ── Header meta ──────────────────────────────────────────────────────
	/** Live yield-to-dose ratio for the header / target cards (`1:N`, one decimal). */
	const ratio = $derived(formatRatio(p.dose, p.yield));

	/**
	 * The header profile name. Prefers the DE1's *real* active profile —
	 * the name Crema most recently uploaded successfully
	 * (`ui.activeProfileName`, populated by the `ProfileUploadCompleted`
	 * event handler) — so the brew page always reflects what the machine
	 * actually has loaded. Falls back to the Profiles-page UI selection
	 * (`activeProfile.name`) for the brief window between a Load-on-Brew
	 * click and the upload completing, then to a neutral fallback for
	 * first-launch / no-profile-ever.
	 */
	// During an in-flight shot (live or replay), prefer the ActiveShot's
	// frozen profile name — it's the authoritative answer to "what is
	// the shot in progress brewing against?" For replay specifically
	// this is essential: the user's loaded profile is unrelated to the
	// replayed shot. See docs/49 §3. The full fallback chain
	// (in-flight → snapshot.activeProfileName → library → placeholder)
	// lives in `BrewContext.displayProfileName`.
	const activeShot = getActiveShotStore();
	const profileName = $derived(brew.displayProfileName);
	/**
	 * Compact summary of the profile the DE1 firmware actually has loaded
	 * — drawn from `loadedProfileShape` (the `ProfileHeaderRead` cached at
	 * connect time). The DE1's wire shape doesn't carry the profile
	 * title, so this is shape-only ("4 frames · 1 preinfuse · max 8 ml/s")
	 * and complements the `profileName` displayed above it. `null` before
	 * the first `HeaderRead` lands (pre-connect or pre-handshake), and
	 * the subline element hides itself in that case.
	 */
	const loadedShapeSubline = $derived.by<string | null>(() => {
		const s = ui.loadedProfileShape;
		if (!s) return null;
		const parts: string[] = [];
		parts.push(`${s.frameCount} frame${s.frameCount === 1 ? '' : 's'}`);
		if (s.preinfuseFrameCount > 0) parts.push(`${s.preinfuseFrameCount} preinfuse`);
		if (s.maximumFlow > 0)
			parts.push(`max ${s.maximumFlow.toFixed(1)} ml/s`);
		return `On DE1: ${parts.join(' · ')}`;
	});

	// ── Real telemetry (the DISPLAY side — wired to lib/state) ───────────
	// The timer, the four readouts and the foot all show LIVE machine data —
	// temperature in particular is the warmed-up signal, so it must never
	// freeze. The just-finished shot's result is shown separately by the
	// `LastShotCard` at the bottom of the left column.
	// ── Chart pinning ────────────────────────────────────────────────────
	/**
	 * Click-to-pin state. Elapsed-time (seconds) of a moment the user
	 * clicked on the live chart; `null` = live. While pinned, the 4 top
	 * cards swap from the latest telemetry to the values at this moment
	 * — useful for studying "what was the pressure when the flow peaked?"
	 * The footer stays live as a "what's happening now" reference.
	 *
	 * Cleared when a new shot starts (`shotInProgress` flips low→high) so
	 * a stale pin from the previous shot doesn't outlive its data.
	 */
	let pinnedTimeSec = $state<number | null>(null);
	/** Tap-to-enlarge: the live chart in a full-viewport modal (issue #11). */
	let chartExpanded = $state(false);
	// Plain `let` (not `$state`) so the rising-edge effect only tracks the prop.
	let lastShotInProgress = false;
	$effect(() => {
		if (ui.shotInProgress && !lastShotInProgress) {
			pinnedTimeSec = null;
		}
		lastShotInProgress = ui.shotInProgress;
	});
	/** Esc unpins. Document-level click outside the chart also unpins. */
	function onKeydown(e: KeyboardEvent): void {
		if (e.key === 'Escape' && pinnedTimeSec !== null) {
			pinnedTimeSec = null;
		}
	}

	/**
	 * Find the sample whose elapsed-time is nearest the pinned moment.
	 * Linear scan — the buffer is small (≤ 2000 samples capped). Returns
	 * `null` when there is no pin or no buffered series.
	 */
	const pinnedSample = $derived.by(() => {
		if (pinnedTimeSec === null) return null;
		const series = ui.shotTelemetry;
		if (series.length === 0) return null;
		const targetMs = pinnedTimeSec * 1000;
		let best = series[0];
		let bestD = Math.abs(best.elapsed - targetMs);
		for (let i = 1; i < series.length; i++) {
			const d = Math.abs(series[i].elapsed - targetMs);
			if (d < bestD) {
				bestD = d;
				best = series[i];
			}
		}
		return best;
	});

	/**
	 * The sample the channel cards read. When a pin is set, swap the live
	 * `latestTelemetry` for the nearest sample at the pinned time — every
	 * `convert*` reactive derives downstream picks this up automatically.
	 */
	const tel = $derived(pinnedSample ?? ui.latestTelemetry);
	/** Shot elapsed time, seconds — live; resets to 0 between shots. */
	const elapsedSec = $derived(ui.shotElapsed / 1000);
	/** The just-finished shot's summary, or null. */
	const lastShot = $derived(ui.completedShot);
	/** The screensaver shows photos: its folder's "Allow" chip may show. */
	const saverPhotos = $derived(getSaverPrefs().current.background === 'photos');
	/** Show the Last-shot card once a shot has finished, until the next starts. */
	const showLastShot = $derived(lastShot !== null && !ui.shotInProgress);

	// ── The earlier shot behind the graph ───────────────────────────────
	const graphBehind = $derived(prefs.graphBehind);
	const shotRuns = $derived(ui.shotInProgress);
	/** The graph has a shot on it, running or done: what it started with stays behind it. */
	const shotOnGraph = $derived(ui.shotInProgress || ui.shotTelemetry.length > 0);
	const behindShot = $derived.by(() => {
		if (graphBehind === 'off' || (shotOnGraph && app?.replayOnGraph)) return null;
		// A start changes the core's answer, the last shot still on the graph or not.
		void shotRuns;
		return app?.behind.drawn(graphBehind, shotOnGraph) ?? null;
	});

	// ── Dial-in card — "pick up where you left off" for the active bag ──
	const historyStore = getHistoryStore();
	/**
	 * The active bag's most recent stored shot — the dial-in card's source.
	 * The history store is newest-first, so `find` is the latest match;
	 * shots are matched by the frozen bean snapshot's id, same as the
	 * bean drawer's per-bag shot list.
	 */
	const historyReads = getHistoryReads();
	/** The active bag's shots, newest first, by a query (#310 W3). */
	const activeBagShots = historyReads.watch(() => {
		const beanId = beanLibrary.activeBeanId;
		return beanId ? bagRows(beanId) : null;
	}, []);
	/** The newest row, by a query (#310 W3). */
	const newestShot = historyReads.watch(() => newestRow(), null);
	const lastBeanShot = $derived.by<AnyShot | null>(() => {
		const beanId = beanLibrary.activeBeanId;
		if (!beanId) return null;
		// Machine shots only (issue #10): a logged pourover on the same bag
		// must not seed the DE1 dial-in card — its grind / water targets
		// belong to a different instrument. Filter dial continuity comes
		// from "Log again" instead.
		return activeBagShots.value.find((s) => s.bean?.beanId === beanId && !s.brewMethod) ?? null;
	});
	/**
	 * The history row of the just-finished shot: the newest stored shot, when it
	 * is that shot. The snapshot's summary carries no id, so the duration is the
	 * check; a mismatch leaves the card without a rating rather than rating the
	 * wrong shot.
	 */
	const lastStoredShot = $derived.by<AnyShot | null>(() => {
		const newest = newestShot.value;
		return newest && lastShot && newest.record.duration === lastShot.duration ? newest : null;
	});
	/**
	 * The shot before the cup a recipe is about to make: this session's, else on
	 * a wide page, whose card draws no curve, the newest pulled one in History.
	 */
	const previousShot = $derived.by(() => {
		if (showLastShot && lastShot) return { shot: lastShot, dose: lastStoredShot?.metadata.dose ?? p.dose, stopReason: ui.lastStopReason, stored: lastStoredShot, series: ui.shotTelemetry };
		const row = newestShot.value;
		if (phoneLayout.current || !row || row.brewMethod || row.runOnly) return null;
		const peaks = peaksOf(row);
		const shot = { duration: row.record.duration, yieldOut: yieldOf(row, peaks), peakPressure: peaks.peakPressure, peakTemp: peaks.peakTemp, completedAt: performance.now() - (Date.now() - row.completedAt) };
		return { shot, dose: row.metadata.dose ?? 0, stopReason: (row.stopReason as StopReason | null | undefined) ?? null, stored: row, series: [] };
	});

	/**
	 * Show the dial-in card when idle — but yield to the session Last-shot
	 * card right after a pull, so the same shot is never described twice.
	 */
	const showDialIn = $derived(
		!ui.shotInProgress && !ui.shotStarting && !showLastShot && lastBeanShot !== null
	);

	/**
	 * "Start from this shot" (#610): the core's plan says what the shot sets
	 * up (bag, grinder, profile, grind, and the dose, yield, temperature and
	 * pre-infusion as next-shot overrides) and Brew carries it out. Never a
	 * global setting: a different stop-on-weight or auto-tare is a notice in
	 * the message. While a shot (or its start) or a guided brew runs, the
	 * plan applies nothing and the message is the lock's note. Load-into-brew:
	 * no history record is created.
	 */
	async function applyDialIn(shot: AnyShot): Promise<void> {
		const live = dialInContext({
			beans: beanLibrary.beans,
			grinders: beanLibrary.allGrinders,
			profiles: profileStore.all,
			activeBeanId: beanLibrary.activeBeanId,
			activeGrinderId: beanLibrary.activeGrinderId,
			stopOnWeight: prefs.stopOnWeight,
			autoTare: prefs.autoTareOnShotStart,
			lock: lockInput
		});
		const plan = dialInPlan(
			dialInShot(shot, new Date(shot.completedAt).toLocaleDateString()),
			live
		);
		if (plan.apply && !pickDialIn(plan)) return;
		await applyDialInPlan(plan, {
			// A part of the plan's one pick (`pickDialIn`): the gate isn't asked again.
			activateBean: selectBag,
			activateGrinder: (id) => beanLibrary.setActiveGrinder(id),
			loadProfile: (id) => {
				const profile = profileStore.get(id);
				if (!profile) return;
				selection.pickProfile(profile.id);
				void app?.setDesiredProfile(profile);
			},
			settle: tick,
			setGrind: (grind) => brewGrind.set(grind),
			setOverride: (key, value) => params.set(key, value),
			notify: (message, warn) => (warn ? toast.info(message) : toast.success(message))
		});
	}

	// Consume a "start from this shot" hand-off from /history (the mailbox
	// is one-shot, so a plain visit to Brew never replays a stale request).
	onMount(() => {
		const pendingShot = takePendingDialIn();
		if (pendingShot) void applyDialIn(pendingShot);
	});

	/** A human phase caption for the timer, from the core's shot phase. */
	const phaseLabel = $derived.by(() => {
		if (!ui.shotInProgress) return 'Ready';
		switch (ui.shotPhase) {
			case ShotPhase.Heating:
				return 'Heating';
			case ShotPhase.Preinfusion:
				return 'Pre-infusion';
			case ShotPhase.Pouring:
				return 'Extraction';
			case ShotPhase.Ending:
				return 'Ending';
			default:
				return 'Extraction';
		}
	});

	/** The big clock counts the steam, through the puff, while one runs (#848). */
	const steamClock = $derived(modeState === 'steaming' && !ui.shotInProgress);

	/** Format a channel value, or a dim dash when there is no reading. */
	const fmt = (v: number | null | undefined, digits = 1): string =>
		v == null ? '—' : v.toFixed(digits);

	/**
	 * Format a dispensed-water reading. Stored canonically in ml; rendered
	 * in ml or fl oz per the volume pref. One decimal so the digit density
	 * matches FLOW next to it on the card. `null`/non-finite → `'0.0'` so
	 * the caller can independently decide pre-telemetry → `'—'`.
	 */
	function formatDispensedMl(ml: number | null | undefined, unit: 'ml' | 'floz'): string {
		if (ml == null || !Number.isFinite(ml)) return '0.0';
		// Core conversion (review #42) — no hand-rolled constant.
		return (unit === 'floz' ? mlToFlOz(ml) : ml).toFixed(1);
	}

	// Unit-aware channel measurements — all driven by the Settings unit prefs
	// so a unit change in Settings re-renders every readout at once (D1).
	/** Pressure readout, in the chosen pressure unit. */
	const pressureM = $derived(convertPressure(tel?.pressure, prefs.pressureUnit));
	/** Group-head temperature readout, in the chosen temperature unit. */
	const tempM = $derived(convertTemp(tel?.temp, prefs.tempUnit));
	/** Mix ("group") temperature readout, in the chosen temperature unit. */
	const mixTempM = $derived(convertTemp(tel?.mixTemp, prefs.tempUnit));
	/** Steam-heater temperature readout, in the chosen temperature unit. */
	const steamTempM = $derived(convertTemp(tel?.steamTemp, prefs.tempUnit));

	/** Live weight (g) — from the scale stream, independent of shot state. */
	/**
	 * The final sample of the just-finished shot — used to freeze the
	 * shot-relevant readouts (weight, dispensed volume, weight flow) at
	 * their end-of-shot values between `ShotCompleted` and the next
	 * `ShotStarted`. Without this, the cards would keep tracking the
	 * scale's live weight stream — so lifting the cup off the scale
	 * after a shot read as a "weight went up" surprise.
	 *
	 * The `shotTelemetry` buffer is preserved through ShotCompleted
	 * (the LastShotCard reads its peaks); the last entry is exactly
	 * the final sample.
	 *
	 * Returns `null` when a shot is in progress (cards should be live)
	 * OR when there's no recorded shot yet (no buffer to read from).
	 * Temperature channels intentionally do NOT consult this — heater
	 * temp is the warmed-up signal and must stay live regardless.
	 */
	const finalShotSample = $derived.by(() => {
		if (ui.shotInProgress) return null;
		if (!lastShot) return null;
		const series = ui.shotTelemetry;
		return series.length > 0 ? series[series.length - 1] : null;
	});

	/**
	 * Scale weight readout. Three modes:
	 *  - pinned moment on the chart → buffered sample's weight
	 *  - between shots (post-`ShotCompleted`) → final shot weight (so
	 *    lifting the cup doesn't push the card around)
	 *  - otherwise → live `scaleWeight` stream
	 */
	const weight = $derived(
		pinnedSample
		? pinnedSample.weight
		: finalShotSample
			? finalShotSample.weight
			: // floor at 0: a post-stop cup-lift flips live weight crazy-negative (null stays null)
			ui.scaleWeight != null && ui.scaleWeight < 0 ? 0 : ui.scaleWeight);

	/**
	 * Weight readout, in the chosen weight unit. With no scale weight, the
	 * core's flow estimate (no scale connected) stands in, marked as an
	 * estimate ("36.0 g est.") so it's never read as a scale weight.
	 */
	const weightM = $derived.by(() => {
		const est = weight == null && !pinnedSample ? ui.estimatedWeight : null;
		if (est == null) return convertWeight(weight, prefs.weightUnit);
		const m = convertWeight(est, prefs.weightUnit);
		return { value: m.value, unit: `${m.unit} est.` };
	});
	/** The container on the cup scale, as its readout shows it (#670). */
	const cupVessel = $derived(vesselReadout(ScaleRole.Cup, ui, beanLibrary.allContainers, prefs.weightUnit));
	const cupHoldsMilk = $derived(ui.vessels?.[ScaleRole.Cup].measure?.contents === 'milk');
	/**
	 * The weight feeding the Yield / Ratio cards: live during a shot, then held
	 * at the last shot's final yield once it completes — so those cards read as
	 * the shot's result rather than the drifting scale. The 4-up WEIGHT readout
	 * and the foot keep the live `weight`.
	 */
	const shotWeight = $derived(
		showLastShot && lastShot
			? lastShot.yieldOut
			: // Between shots, what's in the container, as the weight tile reads (#670).
				// Milk isn't coffee: it counts as an empty scale (#1131).
				!ui.shotInProgress && !running && !pinnedSample && cupVessel
				? cupHoldsMilk ? 0 : cupVessel.grams
				: weight
	);
	/** Yield / Ratio weight in the chosen weight unit. */
	const shotWeightM = $derived(convertWeight(shotWeight, prefs.weightUnit));
	/** Brew-temperature target, in the chosen temperature unit. */
	const brewTempTarget = $derived(convertTemp(p.brewTemp, prefs.tempUnit));
	/** Yield target, in the chosen weight unit. */
	const yieldTarget = $derived(convertWeight(p.yield, prefs.weightUnit));

	// ── Secondary-channel measurements (the right-side number on each
	//    ChannelReadout). Each value is converted to the user's unit; the
	//    line itself is plotted on the LiveChart only when the matching
	//    toggle (prefs.show*) is on, but the *number* on the card stays
	//    visible regardless so the user never loses the data.
	/**
	 * Puck resistance — raw value (no chart-scaling multiplier here).
	 *
	 * Pre-telemetry (no `tel` sample → pre-connect) shows `—`. Once
	 * telemetry is flowing but the value is `null` (flow below the
	 * core's resistance floor — between shots, near-zero flow), shows
	 * `0.00` to match the other "connected but quiet" channels rather
	 * than the eye-grabbing dash.
	 */
	// Auto-switch to the scale-derived resistance when a scale
	// estimate exists for this sample (`resistanceWeight ?? resistance`).
	// Same per-sample fallback the charts apply — a shot with no
	// scale paired reads the DE1-flow value, a paired shot reads
	// the truer extraction signal (what exits the puck).
	const resistanceVal = $derived.by<string>(() => {
		let r: number | null | undefined;
		if (pinnedSample) {
			r = pinnedSample.resistanceWeight ?? pinnedSample.resistance;
		} else if (finalShotSample) {
			r = finalShotSample.resistanceWeight ?? finalShotSample.resistance;
		} else if (tel === null) {
			return '—';
		} else {
			r = tel.resistanceWeight ?? tel.resistance;
		}
		return r != null && Number.isFinite(r) ? r.toFixed(2) : '0.00';
	});
	/**
	 * Which resistance source the readout is currently displaying — drives
	 * the unit label. Mirrors the `resistanceWeight ?? resistance` fallback
	 * above so the unit is always in sync with the number above it. Flow-
	 * based is `bar / (ml/s)² = bar·s²/ml²`; weight-based swaps `ml` → `g`
	 * since the scale flow is in g/s. Reflects per-sample, so a shot that
	 * starts unscaled and later pairs a scale auto-swaps mid-shot.
	 */
	const resistanceUnit = $derived.by<string>(() => {
		const sample = pinnedSample ?? finalShotSample ?? tel;
		const fromWeight = sample != null && sample.resistanceWeight != null;
		return fromWeight ? 'bar·s²/g²' : 'bar·s²/ml²';
	});
	/**
	 * Dispensed-water readout — the volume of water the pump has emitted,
	 * integrated from `group_flow × Δt`. Matches the legacy de1app's
	 * `water_dispensed` channel and the v2 export's `totals.water_dispensed`.
	 * **Not** the espresso volume in the cup — the puck absorbs ~2× the dose
	 * before the first drop falls, so dispensed-water > cup-volume always.
	 *
	 * Empty-state rule (matches the other primary readouts): pre-telemetry
	 * (no `tel` sample yet — pre-connect or pre-handshake) shows `—`; once
	 * the DE1 is streaming, shows the integrator value (0 between shots,
	 * climbing live, frozen at the final value via `finalShotSample`
	 * post-shot, pinned-sample value when the chart is pinned).
	 */
	const dispensedVolumeVal = $derived.by<string>(() => {
		if (pinnedSample) {
			const v = pinnedSample.dispensedVolume;
			return v != null && Number.isFinite(v)
				? formatDispensedMl(v, prefs.volumeUnit)
				: '0.0';
		}
		if (finalShotSample) {
			const v = finalShotSample.dispensedVolume;
			return v != null && Number.isFinite(v)
				? formatDispensedMl(v, prefs.volumeUnit)
				: '0.0';
		}
		if (tel === null) return '—';
		return formatDispensedMl(ui.dispensedVolume, prefs.volumeUnit);
	});
	const dispensedVolumeUnit = $derived(prefs.volumeUnit === 'floz' ? 'fl oz' : 'ml');
	/**
	 * Weight flow (g/s) — the scale's host-side mass-flow estimate. Same
	 * pre-/post-/pinned/live ladder as the other secondary readouts. Pre-
	 * telemetry: `—`; otherwise the current value (0 when no flow).
	 */
	const weightFlowVal = $derived.by<string>(() => {
		let v: number | null | undefined;
		if (pinnedSample) {
			v = pinnedSample.weightFlow;
		} else if (finalShotSample) {
			v = finalShotSample.weightFlow;
		} else if (tel === null) {
			return '—';
		} else {
			v = ui.scaleFlow;
		}
		return v != null && Number.isFinite(v) ? v.toFixed(1) : '0.0';
	});
	/** Whether a scale is connected — drives the foot's "Scale" cluster. */
	const scaleConnected = $derived(
		ui.scaleState === 'ready' || ui.scaleState === 'subscribing'
	);
	/** The connected scale's advertised name, with a neutral fallback. */
	const scaleName = $derived(ui.scaleName ?? 'Scale');
	/** Yield progress as a 0..100 % bar width. */
	const yieldPct = $derived(shotWeight == null ? 0 : Math.min(100, shotWeight / p.yield * 100));

	/**
	 * Whether the per-shot weight target is engaged, from the core's
	 * projection: the core turns it back on for each new profile (`DESIGN.md`
	 * §3.10), so both shells agree on a profile with no yield of its own.
	 */
	const yieldTargetOn = $derived(!(ui.stopTargets?.weightTargetDisabled ?? false));
	/** Flip the yield-target dot; the core keeps it until another profile. */
	function onToggleYieldTarget(): void {
		void app?.applyWeightTargetDisabled(yieldTargetOn);
	}

	/**
	 * Whether the Yield stop-condition row should render — gated on the active
	 * profile having a configured weight target (`yieldOut > 0`, the SAW source
	 * the core stops on) and a positive live target. Deliberately independent of
	 * the per-shot dot, so the row reflects the profile's configured stop even
	 * when the dot is toggled off for the current shot.
	 */
	// Stop conditions come from the CORE's projection, never from the active
	// profile. The card used to compose them from `activeProfile` and re-run
	// the demotion rule over its own inputs — same rule as the core, different
	// inputs — so it could promise a yield target the core had never armed.
	// That is exactly what happened in geota/crema#56.
	const stopTargets = $derived(ui.stopTargets);
	const yieldCardVisible = $derived(stopTargets?.weightG != null);
	/** The configured-but-unarmable weight target, in display units. Sourced
	 *  from the CORE's projection, not the shell's brew params — a blocked row
	 *  must show what the core actually holds. */
	const blockedYieldTarget = $derived(
		convertWeight(stopTargets?.weightConfiguredG ?? 0, prefs.weightUnit)
	);
	const maxVolumeCardVisible = $derived(stopTargets?.volumeMl != null);
	/** Volume progress as 0..100 % for the max-volume card's bar. */
	const maxVolumePct = $derived.by(() => {
		const cap = stopTargets?.volumeMl ?? 0;
		if (cap <= 0) return 0;
		return Math.min(100, ui.shotVolume / cap * 100);
	});
	/** Whether to render the Max Duration target card. */
	const maxDurationCardVisible = $derived(stopTargets?.maxTimeS != null);
	/** Elapsed-time progress as 0..100 % for the max-duration card's bar. */
	const maxDurationPct = $derived.by(() => {
		const cap = stopTargets?.maxTimeS ?? 0;
		if (cap <= 0) return 0;
		return Math.min(100, elapsedSec / cap * 100);
	});

	/**
	 * Stop-condition rows for `MaxStopConditionsCard`, built from the SAME
	 * gates/values as the old inline `.crema-target-stack` — only the
	 * presentation changes, not what shows or when. Yield = weight (scales /
	 * --tel-weight), Volume = flow (drop-half / --tel-flow), Time = neutral.
	 */
	const stopConditionRows = $derived.by<StopConditionRow[]>(() => {
		const out: StopConditionRow[] = [];
		if (yieldCardVisible)
			out.push({
				key: 'yield',
				label: 'Yield',
				icon: 'scales',
				color: 'var(--tel-weight)',
				live: shotWeightM.value,
				target: yieldTarget.value,
				unit: yieldTarget.unit,
				pct: yieldPct
			});
		// A target the user configured that CANNOT fire — the scale dropped, or
		// the cup was never tared. Keep the row rather than letting it vanish: a
		// row disappearing mid-session reads as a glitch, and silently losing
		// stop-at-weight to a dropped scale is issue #29's original complaint.
		if (!yieldCardVisible && stopTargets?.weightConfiguredG != null)
			out.push({
				key: 'yield',
				label: 'Yield',
				icon: 'scales',
				color: 'var(--text-muted)',
				live: '\u2014',
				target: yieldTarget.value,
				unit: yieldTarget.unit,
				pct: 0,
				note: stopTargets.weightBlockedNote ?? ''
			});
		if (maxVolumeCardVisible)
			out.push({
				key: 'volume',
				label: 'Volume',
				icon: 'drop-half',
				color: 'var(--tel-flow)',
				live: ui.shotVolume.toFixed(0),
				target: String(stopTargets?.volumeMl ?? ''),
				unit: 'ml',
				pct: maxVolumePct
			});
		if (maxDurationCardVisible)
			out.push({
				key: 'time',
				label: 'Time',
				icon: 'timer',
				color: 'rgba(var(--tint-rgb), 0.6)',
				live: elapsedSec.toFixed(0),
				target: String(prefs.maxShotDurationS),
				unit: 's',
				pct: maxDurationPct
			});
		return out;
	});

	/**
	 * Nothing will stop the shot — a real state, and the most important thing
	 * this card can say. Rendering nothing here is what made #56 invisible.
	 *
	 * Derived from the ROWS, not from the legs directly: a configured-but-
	 * blocked weight target produces a row while every armed leg is still
	 * null, and checking the legs alone made the eyebrow announce "NONE" over
	 * a visible Yield row. Android reads `rows.isEmpty()` for the same reason.
	 * Still gated on a non-null projection, so "the core hasn't reported yet"
	 * stays distinct from "nothing is armed".
	 */
	const noStopCondition = $derived(stopTargets != null && stopConditionRows.length === 0);

	// ── Brew modes (spec §2–§4): the selection decides Espresso or Manual ──
	const selection = getBrewSelectionStore();
	const recipeStore = getRecipeStore();
	/**
	 * The recipe runner on the core (R10): Manual. In a page that started
	 * without recipes it shows the recipe, and `recipesOff` says why Start
	 * is off.
	 */
	const recipeRun: RecipeRun = new RecipeRun({
		app: () => app,
		scaleConnected: (role) => (role === DeviceRole.DoseScale ? doseScale.state === 'ready' : scaleConnected),
		recipeId: () => selection.runnerRecipe?.id ?? null,
		flow: () => flowStop,
		flowId: () => (stoppable ? 'shot' : modeState === 'idle' ? null : { steaming: 'steam', dispensing: 'water', flushing: 'flush' }[modeState]),
		shotOf: (runId, stepId) => {
			const row = recipeShotRow.value;
			return row?.run?.runId === runId && row.run.stepId === stepId ? row.id : null;
		},
		stopFlow: async () => (stoppable ? await stopShot() : cancelMode()),
		asleep: () => modeReady && ui.machineStateName === MachineState.Sleep,
		wake: () => tapCoffee(CoffeeButton.Wake)
	});
	/** The History row the finished recipe run wrote: its Done card's rating and notes. */
	const doneRun = $derived(recipeRun.finished?.card.runId ?? null);
	const recipeDoneRow = historyReads.watch(() => (doneRun === null ? null : runRow(doneRun)), null);
	/** The History row of the shot a run can still leave out: "Don't count that shot". */
	// By its ids alone: the run's view is a new object with every reading.
	const offerRun = $derived(recipeRun.view?.detachOffer?.runId ?? null);
	const offerStep = $derived(recipeRun.view?.detachOffer?.stepId ?? null);
	const recipeShotRow = historyReads.watch(() => (offerRun !== null && offerStep !== null ? runStepRow(offerRun, offerStep) : null), null);
	/** Why no recipe can start in this page. */
	const recipesOff = $derived(recipesOffLine());
	/** The big button stops a flow now, where the recipe hides Brew's own Stop: red. */
	const footStops = $derived(stopsFlow(recipeRun.foot));
	/** Manual shows while a recipe is selected, and while a brew runs or waits to be saved. */
	const manual = $derived(selection.manual || recipeRun.armedOrLive);
	/** The run's steps, or with no run the selected recipe's, none of them current. */
	const recipeSteps = $derived.by<StepList>(() => {
		if (recipeRun.armedOrLive && recipeRun.view) return recipeRun.view;
		const recipe = selection.runnerRecipe;
		return { steps: recipe ? previewSteps(recipe.id) : [] };
	});
	/**
	 * A recipe's shot runs or is starting (#856, X56): Brew shows it on the
	 * espresso page, the recipe's steps in the Phase card's place. So does a
	 * shot begun at the group head before a run is armed. The foot stays the
	 * recipe's. A tap never tares while it starts, as on the step page.
	 */
	const recipeShot = $derived(
		stoppable && recipeSteps.steps.some((s) => s.kind === StepKindName.Shot)
	);
	/** This cup's changes are an espresso shot's: a recipe with no Shot step doesn't use them. */
	const cupChipShown = $derived(!manual || app?.cupView?.brewItem != null || recipeSteps.steps.some((s) => s.kind === StepKindName.Shot));
	/**
	 * The live run's own shot, finished: its curve stays under the step card,
	 * where there is room. After a start stopped before it poured there is none:
	 * the samples are then an earlier shot's.
	 */
	const recipeCurve = $derived(
		recipeRun.live && recipeRun.view?.runId === app?.shotRecipeRun &&
			ui.shotTelemetry.length > 0 &&
			hasShotMade(recipeSteps.steps)
	);
	/** A Shot step that has run: "Don't count that shot" puts it back among those to come. */
	function hasShotMade(steps: readonly StepView[]): boolean {
		return steps.some((s) => s.kind === StepKindName.Shot && s.status !== StepStatus.Pending && s.status !== StepStatus.NotRun);
	}
	/** The run on the page, or the one its Done card is of, made the shot on the chart. */
	const shotOfRun = $derived(recipeCurve || (doneRun !== null && doneRun === app?.shotRecipeRun && ui.shotTelemetry.length > 0 && (recipeRun.finished?.steps === undefined || hasShotMade(recipeRun.finished.steps))));
	/** What the next Shot step would start with: its own profile, and this cup's numbers. */
	// In steps, so a run's clocks and weights ask the core for nothing again.
	const previewDoc = $derived.by(() => {
		const id = recipeRun.live ? recipeRun.view?.recipeId : selection.runnerRecipe?.id;
		return manual && id ? recipeStore.docJson(id) : null;
	});
	const previewProfiles = $derived(previewDoc ? shotProfiles(previewDoc) : {});
	const recipePreview = $derived.by(() => {
		const next = previewDoc ? app?.recipeShotPreview?.(previewDoc, previewProfiles) : null;
		return next ? { cup: next.cup, profile: next.profile as CremaProfile } : null;
	});
	/** Before Start with no shot, what the machine makes first: its water, or its milk. */
	const recipeAmount = $derived.by(() => {
		const id = selection.runnerRecipe?.id;
		const first = (id ? (recipeRun.ready(id)?.steps ?? previewSteps(id)) : []).find((s) => s.group === StepGroup.Machine);
		const d = first?.detail;
		if (!first || !d) return null;
		if (d.type === 'water') {
			const amount = first.waterG == null ? (first.primary ?? '') : targetText(Math.round(first.waterG), prefs.weightUnit);
			const [value, unit = ''] = amount.split(' ');
			return { label: 'Hot water', value, unit, of: d.content.tempC == null ? 'water' : `water at ${tempText(d.content.tempC, prefs.tempUnit)}` };
		}
		if (d.type !== 'steam') return null;
		const [value, unit = ''] = (d.content.milkG != null ? milkText(d.content.milkG, prefs.weightUnit) : d.content.steamS != null ? secondsText(d.content.steamS) : '').split(' ');
		return value ? { label: 'Steam', value, unit, of: d.content.milkG != null ? 'milk' : 'of steam' } : null;
	});
	/** This run's finished shot, for "This shot". */
	const recipeMade = $derived.by(() => {
		if (!lastShot || !shotOfRun || ui.shotTelemetry.length === 0) return null;
		const g = convertWeight(lastShot.yieldOut, prefs.weightUnit);
		const bar = convertPressure(lastShot.peakPressure, prefs.pressureUnit);
		const line = [lastShot.yieldOut == null ? null : `${g.value} ${g.unit}`, `${Math.round(lastShot.duration / 1000)} s`, `${bar.value} ${bar.unit}`].filter(Boolean).join(' · ');
		return { series: ui.shotTelemetry, line };
	});
	/** The curve on the wide page's chart: the profile planned for the next shot, until there is one. */
	const recipePlan = $derived(!recipeCurve && !shotOfRun ? recipePreview?.profile : undefined);
	/**
	 * The picker lock. On the recipe boot, the core's gate: anything being
	 * made locks every row (§3.4). On the facade, a shot locks the profile
	 * rows.
	 */
	const pickLock = $derived.by(() => {
		const gate = recipeBootPickLock();
		return gate !== undefined ? gate : brewPickLock(lockInput);
	});

	/** A recipe amount: whole grams, or the ounces setting. */
	function recipeWeight(g: number): string {
		return prefs.weightUnit === 'g' ? `${Math.round(g)} g` : formatWeight(g, prefs.weightUnit);
	}

	/** "15 g · 250 g water · 100 °C · ~3:00" for a recipe. */
	function recipeMeta(r: BrewRecipe): string {
		const sum = recipeSummary(r);
		const own = headerDose && selection.runnerRecipe?.id === r.id ? headerDose : null;
		const parts = [recipeWeight(own?.g ?? sum?.doseG ?? r.doseG), `${recipeWeight(own?.waterG ?? sum?.waterG ?? r.waterG)} water`];
		const temp = sum ? sum.tempC : r.tempC;
		if (temp != null) parts.push(prefs.tempUnit === 'C' ? `${Math.round(temp)} °C` : formatTemp(temp, prefs.tempUnit));
		const est = recipeEstimateLabel(r);
		if (est) parts.push(`~${est}`);
		return parts.join(' · ');
	}

	/** The run of the recipe on Brew, armed or begun. One that is over isn't the next cup, nor is what milk set before Start leaves. */
	const runOnBrew = $derived.by(() => {
		const v = recipeRun.view;
		const r = selection.runnerRecipe;
		if (recipeRun.live) return v;
		return v?.runId != null && v.phase !== RunPhase.Ended && (!r || v.recipeId === r.id) ? v : null;
	});
	/** This cup's own dose for the picked recipe's hand brew, armed or not (#1215). */
	const headerDose = $derived.by(() => {
		const r = selection.runnerRecipe;
		if (!r) return null;
		const view = runOnBrew ?? recipeRun.ready(r.id);
		return view?.brewDose ?? null;
	});

	/** The recipe's one shot for this cup, armed or not (#1494); null for a recipe with none or several. */
	const shotCup = $derived.by(() => {
		const v = runOnBrew;
		const r = selection.runnerRecipe;
		if (v) return v.shot ? { recipeId: v.recipeId, shot: v.shot } : null;
		const shot = r && recipeRun.ready(r.id)?.shot;
		return shot ? { recipeId: r.id, shot } : null;
	});
	/** That shot's profile with the step's values, and nothing of this cup's: what its changes are measured from. */
	const shotOwn = $derived.by<CremaProfile | null>(() => {
		if (!shotCup) return null;
		const { recipeId, shot } = shotCup;
		const body = previewProfiles[shot.stepId] as CremaProfile | undefined;
		const own = previewSteps(recipeId).find((s) => s.id === shot.stepId)?.detail;
		if (!body || own?.type !== 'shot') return null;
		const { doseG, yieldTarget, tempOffsetC, preinfS } = own.content;
		return effectiveCremaProfile(body, {
			dose: doseG,
			yield: yieldTarget?.mode === 'grams' ? yieldTarget.value : undefined,
			ratio: yieldTarget?.mode === 'ratio' ? yieldTarget.value : undefined,
			brewTemp: tempOffsetC == null ? undefined : brewTempRange(body).anchor + tempOffsetC,
			preinf: preinfS
		});
	});
	/** Done's "Back to … for next cup", for as long as the core has the cup it would save; undefined for a recipe without one shot. */
	const doneBackTo = $derived(recipeRun.finished && shotCup ? (app?.cupView?.lines.find((l) => l.kind === CupLineKind.BackTo) ?? null) : undefined);
	// The core says so when asked: ask as the card comes.
	const doneCard = $derived(recipeRun.finished?.card.runId);
	$effect(() => {
		if (doneCard !== undefined) untrack(() => void app?.refreshCup());
	});
	/** A hand brew's dose row is on the page: the phone's "This cup" chip is on it. */
	const doseRow = $derived.by(() => {
		if (!manual || recipeShot || (recipeRun.finished && !recipeRun.live)) return false;
		const r = selection.runnerRecipe;
		const at = runOnBrew ?? (r && recipeRun.ready(r.id));
		return at?.brewDose?.open === true;
	});

	/** A tea, say: nothing of the bag goes into it. */
	const noBeans = $derived(manual && !cupChipShown && recipeSteps.steps.length > 0 && headerDose === null);

	/** "Classic 9 bar · 1:2.0 · 36.0 g · 93 °C": the shot a recipe starts with, then its milk. */
	function shotMeta(shot: NonNullable<typeof recipePreview>): string {
		const { dose, yieldG, brewTemp } = shot.cup;
		const milk = recipeSteps.steps.flatMap((s) => (s.detail?.type === 'steam' && s.detail.content.milkG != null ? [`${milkText(s.detail.content.milkG, prefs.weightUnit)} milk`] : []));
		return [shot.profile.name, formatRatio(dose.value, yieldG.value), formatWeight(yieldG.value, prefs.weightUnit), formatTemp(brewTemp.value, prefs.tempUnit), ...milk].join(' · ');
	}

	/** The Profile block in Manual. */
	const recipeHeader = $derived.by<RecipeHeader | null>(() => {
		const r = manual ? selection.recipe : null;
		if (!r) {
			// A recipe only the runner brews: its method, else its steps (Android #1066).
			const d = manual ? selection.runnerRecipe : null;
			if (!d) return null;
			return {
				eyebrow: d.method ? `Recipe · ${methodLabel(d.method)}` : 'Recipe',
				name: d.name,
				meta: d.method ? '' : recipePreview ? shotMeta(recipePreview) : docRecipeLine(d),
				builtin: d.builtin ?? false
			};
		}
		return {
			eyebrow: `Recipe · ${methodLabel(r.method)}`,
			name: r.name,
			meta: recipeMeta(r),
			builtin: isBuiltinRecipe(r.id)
		};
	});

	/** The picker's Manual rows: your recipes and the built-ins you keep, in the library's order (core §5.1). */
	const recipeItems = $derived.by<PickerItem[]>(() => {
		const list: BrewRecipe[] = [...recipeStore.all, ...recipeStore.visibleBuiltins];
		const sel = selection.recipe;
		if (sel && !list.some((r) => r.id === sel.id)) list.push(sel);
		const rows: PickerItem[] = list.map((r) => {
			const method = methodLabel(r.method);
			const est = recipeEstimateLabel(r);
			return {
				id: r.id,
				primary: r.name,
				secondary: [method, recipeWeight(r.doseG), recipeWeight(r.waterG), est ? `~${est}` : null]
					.filter(Boolean)
					.join(' · '),
				pinned: recipeStore.isFavorite(r.id),
				method: r.method,
				search: `${r.name} ${method}`.toLowerCase()
			};
		});
		// On the recipe boot, the recipes only its runner brews (a machine step, a tea; Android #1066).
		for (const d of selection.docRecipes) {
			const row = docPickerRow(d);
			rows.push({ id: row.id, primary: row.name, secondary: row.line || undefined, pinned: recipeStore.isFavorite(row.id), method: row.method, icon: row.icon, search: row.search });
		}
		return recipeStore.inLibraryOrder(rows);
	});

	// ── Recipe editor: Add recipe, Edit recipe, Duplicate to edit ──
	let recipeEditing = $state<BrewRecipe | null>(null);
	let recipeEditingNew = $state(false);

	function openRecipeEditor(r: BrewRecipe, isNew: boolean): void {
		recipeEditing = r;
		recipeEditingNew = isNew;
	}

	/** A built-in edits as a credited copy, which becomes the selection. */
	/** A recipe only the runner brews, open in the recipe editor (as Library's Edit). */
	let docEditing = $state<RecipeDocJson | null>(null);

	function editSelectedRecipe(): void {
		const r = selection.recipe;
		if (!r) {
			const d = selection.runnerRecipe;
			const copy = d?.builtin ? recipeStore.duplicateDoc(d.id) : null;
			if (d?.builtin && !copy) {
				toast.error("Couldn't duplicate it");
				return;
			}
			if (copy) pickSavedRecipe(copy);
			docEditing = d ? recipeStore.doc(copy ?? d.id) : null;
			return;
		}
		if (isBuiltinRecipe(r.id)) {
			const copy = recipeStore.duplicate(r.id);
			if (!copy) return;
			pickSavedRecipe(copy.id);
			openRecipeEditor(copy, false);
		} else {
			openRecipeEditor(r, false);
		}
	}

	function saveRecipe(r: BrewRecipe): void {
		const saved = recipeStore.saveEdit(r);
		recipeEditing = null;
		recipeEditingNew = false;
		pickSavedRecipe(saved.id);
	}

	/**
	 * What a press on Brew's buttons may do (recipe-brew-page.md §4): it acts on
	 * what its button showed when it began, and a start that took another
	 * button's place needs a new press. One for the big button, Coffee and the
	 * recipe's small actions.
	 */
	const pressGuard = new PressGuard();
	const footControl = $derived<Control>({ id: pressId(recipeRun.press), starts: STARTS.has(recipeRun.foot), hand: HAND_FEET.has(recipeRun.foot) });
	function footClick(e: MouseEvent): void {
		// Not `disabled` while it waits: that would drop the keyboard's place.
		if (pressGuard.take(e, footControl) && !footWaits) void manualAction(recipeRun.press);
	}
	function coffeeClick(e: MouseEvent): void {
		const showed = coffeePress.take(e);
		// Only a start waits for a fresh press; the core settles the rest by what the button showed.
		const fresh = pressGuard.take(e, coffeeControl);
		if (showed === CoffeeButton.Coffee && !fresh) return;
		void tapCoffee(showed);
	}
	/** One tap makes the shot and its hot water (#864). */
	const waterReady = $derived.by(() => {
		const id = selection.runnerRecipe?.id;
		if (id == null || recipeRun.live) return false;
		return recipeRun.ready(id)?.waterFollow?.kind === WaterFollowKind.Ready;
	});
	const manualButton = $derived.by((): string => {
		const { foot } = recipeRun;
		switch (foot) {
			case 'arm':
			case 'startMachine':
				// A tap for both, before the cup starts (#864).
				return waterReady ? 'Start shot + water' : recipeRun.finished ? 'Start again' : 'Start';
			case 'start':
				return recipeRun.finished ? 'Start again' : 'Start';
			case 'startSteam':
				return 'Start steam';
			case 'wake':
				return wakeLabel;
			case 'stop':
				return 'Stop';
			case 'purge':
				return 'Purge';
			case 'resume':
				return 'Resume';
			case 'next':
				return 'Next';
			case 'markDone':
				return 'Mark done';
			case 'redo':
				return 'Redo';
			case 'skip':
				return 'Skip';
			case 'none':
				return '';
			default:
				return foot satisfies never;
		}
	});
	const manualDisabled = $derived.by((): boolean => {
		const { foot } = recipeRun;
		if (footStops) return stoppable && !modeReady;
		if (foot === 'wake') return false;
		return !recipeRun.enabled || recipeRun.stopped || (!recipeRun.armedOrLive && !selection.runnerRecipe);
	});

	/** This step's start was asked for: the DE1 begins it, or a press on its group head does. */
	const startAsked = $derived((recipeRun.foot === 'startMachine' || recipeRun.foot === 'startSteam') && recipeRun.view?.starting != null);
	/** The last press is still on its way: another does nothing. A Stop never waits. */
	const footWaits = $derived((recipeRun.busy || startAsked) && !footStops && recipeRun.foot !== 'wake');

	async function manualAction(press: FootPress): Promise<void> {
		try {
			await recipeAction(press);
		} catch (e) {
			toast.error(`The recipe couldn't go on: ${describeError(e)}`);
		}
	}

	/**
	 * Manual's big button: it acts on `press`, what the button showed when
	 * pressed, never on what it became (#1057). Arm and start is one tap.
	 */
	async function recipeAction(press: FootPress): Promise<void> {
		if (press.foot !== 'arm') return recipeRun.actFoot(press);
		if (!samePress(press, recipeRun.press)) return;
		// The selected recipe, or one only the runner brews (a machine step, a tea; Android #1066).
		const r = selection.runnerRecipe;
		if (!r) return;
		if (!(await recipeRun.armAndStart(r.id))) return; // it has said why
		// Its method's default follows what was made (a recipe with no dose line has none), and so do the pickers' recent ones.
		recipeStore.touchId(r.id);
	}


	/** The Done card's Notes in History: the run's row, open in History. */
	function openRecipeNotes(id: string): void {
		void goto(resolve(`history?shot=${encodeURIComponent(id)}`));
	}

	// ── BrewHeader wiring (presentational; reuses the profile + bean stores) ──
	/** Profile rows for the header's ▾ picker — all profiles, pinned first. */
	const profilePickerItems = $derived.by<PickerItem[]>(() =>
		profileStore.all.map((pr) => ({
			id: pr.id,
			primary: pr.name,
			secondary: pr.author || (pr.tags.length ? pr.tags.join(' · ') : undefined),
			pinned: pr.pinned,
			segments: pr.segments,
			search: `${pr.name} ${pr.author ?? ''} ${pr.tags.join(' ')}`.toLowerCase()
		}))
	);

	/** The active bean's roaster record (for the avatar mark/tone), or null. */
	/** Profile identity line — non-espresso beverage type, roast level, tags. */
	const profileIdentity = $derived.by(() => {
		const pr = activeProfile;
		if (!pr) return '';
		const parts: string[] = [];
		if (pr.beverageType) parts.push(pr.beverageType[0].toUpperCase() + pr.beverageType.slice(1));
		if (pr.roast) parts.push(pr.roast[0].toUpperCase() + pr.roast.slice(1));
		const author = pr.author?.trim();
		if (author) parts.push(author);
		return parts.join(' · ');
	});
	/** Profile tags — the faint third line. */
	const profileTags = $derived(
		activeProfile ? activeProfile.tags.filter((t) => t && t !== 'Built-in').join(' · ') : ''
	);
	const activeRoaster = $derived.by<Roaster | null>(() => {
		const b = beanLibrary.activeBean;
		if (!b?.roasterId) return null;
		return beanLibrary.roasters.find((r) => r.id === b.roasterId) ?? null;
	});
	const headerBeanName = $derived.by(() => {
		const b = beanLibrary.activeBean;
		if (!b) return 'No bean selected';
		const r = activeRoaster?.name?.trim() ?? '';
		const t = b.name.trim();
		return r && t ? `${r} · ${t}` : r || t || 'Untitled bean';
	});
	const headerBeanRoast = $derived.by(() => {
		const b = beanLibrary.activeBean;
		if (!b) return null;
		const band = roastBand(b.roastLevel);
		return band ? band[0].toUpperCase() + band.slice(1) : null;
	});
	const headerBeanDaysOff = $derived(
		beanLibrary.activeBean ? beanDaysOffRoast(beanLibrary.activeBean) : null
	);
	const headerFreshLabel = $derived(
		headerBeanDaysOff != null ? `${headerBeanDaysOff}d off roast` : null
	);
	const headerFreshColor = $derived.by(() =>
		freshnessColor(beanLibrary.activeBean ? beanFreshness(beanLibrary.activeBean) : null)
	);
	const headerBeanMeta = $derived.by(() => {
		const b = beanLibrary.activeBean;
		if (!b) return 'Tap ▾ to choose a bag';
		const loc = [b.origin.country, b.origin.region]
			.filter((x): x is string => !!x && x.trim() !== '')
			.map((x) => x.trim())
			.join(', ');
		const parts: string[] = [];
		if (loc) parts.push(loc);
		const variety = b.origin.variety?.trim();
		if (variety) parts.push(variety);
		const proc = b.origin.processing?.trim();
		if (proc) parts.push(proc);
		return parts.join(' · ');
	});
	/** Second bean meta line — roast level + grind. */
	/** Bean tags — the faint third line. */
	const headerBeanTags = $derived(
		beanLibrary.activeBean ? beanLibrary.activeBean.tags.filter(Boolean).join(' · ') : ''
	);
	const headerBeanPrep = $derived.by(() => {
		const b = beanLibrary.activeBean;
		if (!b) return '';
		const parts: string[] = [];
		if (headerBeanRoast) parts.push(headerBeanRoast);
		if (b.roastType) parts.push(b.roastType[0].toUpperCase() + b.roastType.slice(1));
		if (b.mix) parts.push(b.mix[0].toUpperCase() + b.mix.slice(1));
		return parts.join(' · ');
	});

	/**
	 * The empty-bag banner (#302): stock only, so it never gates a shot, and it
	 * makes way while one runs. "Empty" needs no doses, so none are read here.
	 */
	const showEmptyBag = $derived(
		beanLibrary.activeBean != null &&
			showsEmptyBagBanner(bagStock(beanLibrary.activeBean), ui.shotInProgress)
	);
	let bagPickerOpen = $state(false);

	function switchBag(id: string | null): void {
		bagPickerOpen = false;
		if (id) activateBean(id);
		else beanLibrary.setActiveBean(null);
	}

	/** Bean rows for the header's ▾ picker — all non-archived, in the core's order. */
	const beanPickerItems = $derived.by<PickerItem[]>(() => rankForPicker(
		beanLibrary.beans.filter((b) => b.archivedAt == null),
		beanLibrary.activeBeanId
	).map((b) => {
		const r = b.roasterId
			? beanLibrary.roasters.find((x) => x.id === b.roasterId) ?? null
			: null;

		const mt = roasterMarkTone(r);
		const rn = r?.name?.trim() ?? '';
		const tn = b.name.trim();
		return {
			id: b.id,
			primary: rn && tn ? `${rn} · ${tn}` : rn || tn || 'Untitled bean',
			secondary: b.origin.country || undefined,
			pinned: b.favourite,
			mark: mt.mark,
			tone: mt.tone,
			linked: b.linkedProfileId != null,
			search: `${rn} ${tn} ${b.origin.country ?? ''} ${b.tags.join(' ')}`.toLowerCase()
		};
			})
	);

	/**
	 * Rank the brew bean dropdown with the core matcher (issue 62) so the
	 * quick picker finds a bag by its origin, process or tasting notes — the
	 * same query that works on `/beans`, rather than the name-and-country
	 * prefix the picker's own substring filter managed.
	 */
	function rankBeansForPicker(query: string): Map<string, number> | null {
		return scoreMap(searchBeans(beanLibrary.beans, beanLibrary.roasters, query));
	}

	/** Profile-upload sync chip for the header, or null when idle. */
	const profileSyncLabel = $derived(
		ui.profileUploadProgress
		? `Uploading… ${ui.profileUploadProgress.acksReceived}/${ui.profileUploadProgress.totalAcks}`
			: null
	);
	const profileSyncTitle = $derived(
		ui.profileUploadProgress
		? `Uploading ${ui.profileUploadProgress.title} (${ui.profileUploadProgress.acksReceived}/${ui.profileUploadProgress.totalAcks})`
			: ''
	);

	function editActiveProfile(): void {
		const id = profileStore.activeId;
		if (id) void goto(resolve(`profiles/${encodeURIComponent(id)}/edit?from=brew`));
	}
	// ── Grinder (#488) ────────────────────────────────────────────────────
	/** What Brew shows about the grind: the value with its unit, and the unsaved marker. */
	const grinderFollow = getGrinderFollow();
	/**
	 * Follow mode (a connected grinder, spec grinder-ble §5): the core's view
	 * in words, with the Grind cell's actions. `null` when it has nothing to
	 * show, so the cell and the header lines are as without a grinder.
	 */
	const followCell = $derived.by<FollowCell | null>(() => {
		const d = followDisplay({
			view: grinderFollow.view,
			staleSince: grinderFollow.staleSince,
			liveValue: ui.grinder.reading?.setting?.value ?? null,
			variableSpeed: hasVariableSpeed(beanLibrary.activeGrinder),
			nameOf: (id) => {
				const g = beanLibrary.getGrinder(id);
				return g && isLiveGrinder(g) ? g.name : null;
			}
		});
		if (!d.following && !d.note && !d.suggest) return null;
		return {
			...d,
			onPause: () => void app?.setGrinderFollowPaused(true),
			onResume: () => void app?.setGrinderFollowPaused(false),
			onUse: (id) => void selectGrinder(id),
			onDevices: openDevicesGrinder
		};
	});
	const grindInfo = $derived.by(() => {
		const v = grindView({ bag: beanLibrary.activeBean, grinder: beanLibrary.activeGrinder, brewGrind: brewGrind.value });
		// "Grind 480 μm · from grinder" in the header and the strip.
		const label = followCell?.following && v.recorded !== null ? `${v.label} · from grinder` : v.label;
		return { ...v, label, follow: followCell, apply: applyNote };
	});
	/** An automatic grinder apply's note (GW3), while it is the selected bag's and grinder's. */
	const applyNote = $derived(
		grinderApplyNote(
			ui.grinderApply,
			app?.grinderApplyFor ?? null,
			{ beanId: beanLibrary.activeBeanId, grinderId: beanLibrary.activeGrinderId, recipeId: selection.runnerRecipe?.id ?? null },
			() => void app?.undoGrinderApply()
		)
	);
	/** The selected bag's newest grind per grinder, for the picker rows. */
	const bagLastGrinds = getHistoryReads().watch(
		() => (beanLibrary.activeBeanId ? lastGrinds(beanLibrary.activeBeanId) : null),
		[] as LastGrind[]
	);
	const grinderRows = $derived<GrinderPickRow[]>(
		grinderRowViews(beanLibrary.grinders, beanLibrary.activeBean, bagLastGrinds.value)
	);
	const activeGrinderStarred = $derived(grinderRows.some((r) => r.starred && r.id === beanLibrary.activeGrinder?.id));
	function pickGrinder(id: string | null): void {
		void selectGrinder(id);
	}
	/**
	 * The picker's Add: the grinder it names becomes Brew's. A model already
	 * owned picks that one and offers "Add another" (a second Niche Zero), as
	 * Devices does and as Android's Brew picker does (#46, the core's
	 * `add_another_grinder`); the new one becomes Brew's only when none is.
	 */
	function addGrinderChoice(choice: GrinderChoice): void {
		const name = choice.kind === 'create' ? choice.name : '';
		const catalogueId = choice.kind === 'catalogue' ? choice.id : '';
		const owned =
			(choice.kind === 'create' || choice.kind === 'catalogue') &&
			beanLibrary.grinderAddKind(name, catalogueId) === 'existing';
		const g = beanLibrary.takeGrinderChoice(choice);
		if (!g) return;
		void selectGrinder(g.id);
		if (owned) {
			toast.action(`${g.name} is already one of your grinders`, 'Add another', () => {
				const another = beanLibrary.addAnotherGrinder(name, catalogueId);
				if (another && another.id !== g.id) toast.success(`Added ${another.name}`);
			});
		}
	}
	function openDevicesGrinder(): void {
		void goto(devicesHref('grinder'));
	}

	function editActiveBean(): void {
		const id = beanLibrary.activeBeanId;
		void goto(id ? resolve(beanEditPath(id, '?from=brew')) : resolve('beans'));
	}
	/**
	 * Water-tank volume (ml) for the foot readout — the DE1's `WaterLevel`
	 * depth (mm) mapped through the de1app tank-geometry table, or `null`
	 * before the first reading.
	 */
	const waterMl = $derived(waterTankMl(ui.waterLevel));
	/** The water-tank volume formatted in the chosen volume unit. */
	const convertVolumeText = (ml: number | null): string => {
		const m = convertVolume(ml, prefs.volumeUnit);
		return m.unit ? `${m.value} ${m.unit}` : m.value;
	};
	/** The Tank readout in the chosen style — volume, or percent of a
	 *  typical full fill (Settings → Display → Water tank). */
	const tankText = $derived.by(() => {
		if (prefs.waterLevelUnit === 'percent') {
			const pct = waterTankPercent(ui.waterLevel);
			return pct == null ? '—' : `${pct}%`;
		}
		return convertVolumeText(waterMl);
	});
	/** Whether the tank is near the DE1's refill threshold — the E2 cue. */
	const refillSoon = $derived(
		waterRefillSoon(ui.waterLevel, ui.waterRefillThreshold)
	);

	// ── The phone layout (≤ 600 px) ──────────────────────────────────────
	let overflowOpen = $state(false);

	/** The strip's bottom row (#488, board PhoneBrew2): "Grind 480 μm · Motto 80". */
	const stripSpecLine = $derived.by(() => {
		const g = beanLibrary.activeGrinder;
		return [grindInfo.recorded !== null ? grindInfo.label : null, g?.name ?? null].filter(Boolean).join(' · ') || null;
	});
	/** The swap dropdown's rows: the loaded item leads, then favourites. */
	/**
	 * Every profile as a dropdown row: the loaded one, then pinned, then the
	 * rest, each group most recently used first (the core's picker ranking,
	 * #623, as on Android and the wide picker).
	 */
	const allStripProfiles = $derived.by<StripProfileRow[]>(() => {
		const recent = [...profileStore.all].sort((a, b) => (b.lastUsed ?? '').localeCompare(a.lastUsed ?? ''));
		return rankProfilesForPicker(recent, profileStore.activeId).map((pr) => ({
			id: pr.id,
			name: pr.name,
			meta: `${formatRatio(pr.dose, pr.yieldOut)} · ${formatWeight(pr.dose, prefs.weightUnit)} · ${formatTemp(pr.brewTemp, prefs.tempUnit)}`,
			segments: pr.segments
		}));
	});
	/** The dropdown's Profiles: the first three of that ranking (brew modes §2). */
	const stripProfiles = $derived(allStripProfiles.slice(0, 3));
	/** Every recipe as a dropdown row: the selected one, then the library's order (core §5.1: pinned, then last made). */
	const allStripRecipes = $derived.by<StripRecipeRow[]>(() => {
		const list: BrewRecipe[] = [...recipeStore.all, ...recipeStore.visibleBuiltins];
		const sel = selection.recipe;
		if (sel && !list.some((r) => r.id === sel.id)) list.push(sel);
		const rows = list
			.map((r): StripRecipeRow => {
				const method = methodLabel(r.method);
				const temp = r.tempC != null ? (prefs.tempUnit === 'C' ? `${Math.round(r.tempC)} °C` : formatTemp(r.tempC, prefs.tempUnit)) : null;
				return {
					id: r.id,
					name: r.name,
					meta: [method, recipeWeight(r.doseG), recipeWeight(r.waterG), temp].filter(Boolean).join(' · '),
					method: r.method,
					search: method.toLowerCase()
				};
			})
			.concat(
				// On the recipe boot, the recipes only its runner brews (Android #1066).
				selection.docRecipes.map((d) => {
					const row = docPickerRow(d);
					return { id: row.id, name: row.name, meta: row.line, method: row.method, icon: row.icon, search: row.search };
				})
			);
		return recipeStore
			.inLibraryOrder(rows)
			.sort((a, b) => Number(b.id === selection.runnerRecipe?.id) - Number(a.id === selection.runnerRecipe?.id));
	});
	/** The core's phone picker (§5.2): pinned, then recent; collapsed with neither. */
	const stripPicker = $derived(recipeStore.pickerView(PickerLayout.Phone));
	/**
	 * The dropdown's Recipes: the selected one, then the core's phone picker
	 * rows, three in all. Collapsed, only the selected one (the "+ New recipe"
	 * line follows); with no answer from the core, the library's first three.
	 */
	const stripRecipes = $derived.by<StripRecipeRow[]>(() => {
		if (!stripPicker) return allStripRecipes.slice(0, 3);
		const picked = new Set(stripPicker.ids);
		const sel = selection.runnerRecipe?.id;
		return allStripRecipes.filter((r) => r.id === sel || picked.has(r.id)).slice(0, 3);
	});
	/** Every live bag as a dropdown row, ranked as the bean picker ranks them. */
	const allStripBeans = $derived.by<StripBeanRow[]>(() =>
		rankForPicker(beanLibrary.beans.filter((b) => b.archivedAt == null), beanLibrary.activeBeanId)
			.map((b) => {
				const r = b.roasterId ? (beanLibrary.roasters.find((x) => x.id === b.roasterId) ?? null) : null;
				const { mark, tone } = roasterMarkTone(r);
				const days = beanDaysOffRoast(b);
				const meta = [
					days != null ? `${days}d off roast` : null,
					b.bagSize > 0 ? `${formatWeight(b.remaining, prefs.weightUnit)} left` : null
				];
				return {
					id: b.id,
					name: [r?.name?.trim(), b.name.trim()].filter(Boolean).join(' · '),
					meta: meta.filter(Boolean).join(' · ') || '—',
					mark,
					tone
				};
			})
	);
	const stripBeans = $derived(allStripBeans.slice(0, 3));

	const notReady = $derived(wasmMachineNotReady(ui.machineSubstate ?? undefined));
	const readiness = $derived(brewReadiness(modeReady, ui.machineStateName, ui.machineSubstate, notReady));
	/**
	 * The time to ready (#671) at rest, while the DE1 heats after a wake and
	 * for a while after Ready: the core's view, which the card words and
	 * counts down.
	 */
	const ttrView = $derived(
		modeReady && !ui.shotInProgress && modeState === 'idle' && ui.timeToReady?.status !== TtrStatus.Inactive
			? ui.timeToReady
			: null
	);
	/** Live, never the pinned chart moment: these describe the machine now. */
	const liveTel = $derived(ui.latestTelemetry);
	const liveHeadM = $derived(convertTemp(liveTel?.temp, prefs.tempUnit));
	const liveSteamM = $derived(convertTemp(liveTel?.steamTemp, prefs.tempUnit));
	const readyPeak = $derived(peakPressureBar(activeProfile?.segments));
	const readyPressure = $derived(
		readyPeak != null ? convertPressure(readyPeak, prefs.pressureUnit) : null
	);
	/** The tiles' values, unit tight against the number: `72.5°C`, `940ml`. */
	const tileMeasure = (m: { value: string; unit: string }): string =>
		m.unit ? `${m.value}${m.unit}` : m.value;

	/** The running mode's name, its counter and its temperature. */
	const modeBanner = $derived.by(() => {
		if (modeState === 'idle') return null;
		const label = { steaming: 'Steaming', dispensing: 'Hot water', flushing: 'Flushing' }[modeState];
		const temp = modeState === 'steaming' ? liveSteamM : liveHeadM;
		const counter = modeState === 'steaming' ? phoneChipSubs.steam
			: modeState === 'dispensing' ? phoneChipSubs.water
				: phoneChipSubs.flush;
		const reading = temp.unit ? ` · ${temp.value} ${temp.unit}` : '';
		return { label, color: modeCardView.color, meta: pour ? pour.side : `${counter}${reading}` };
	});

	/** `now / target g`; a cup lifted mid-drip reads 0, not a negative weight. */
	const yieldLine = $derived(
		`${convertWeight(Math.max(0, weight ?? 0), prefs.weightUnit).value} / ${yieldTarget.value} ${yieldTarget.unit}`
	);
	const barPct = $derived(Number.isFinite(yieldPct) ? Math.max(0, yieldPct) : 0);

	const hasBrewOverrides = $derived(Object.keys(effectiveOverrides()).length > 0);
	const asleep = $derived(ui.machineStateName === MachineState.Sleep);
	/** Android's Brew overflow, on the web's own handlers. */
	const overflowItems = $derived.by<OverflowItem[]>(() => {
		const hasProfile = !!profileStore.activeId;
		const items: OverflowItem[] = [
			{
				id: 'edit',
				icon: PencilSimpleIcon,
				label: 'Edit profile',
				onclick: hasProfile ? editActiveProfile : () => void goto(resolve('profiles/new'))
			},
			{
				id: 'library',
				icon: ShapesIcon,
				label: 'Browse profile library',
				onclick: () => void goto(resolve('profiles'))
			}
		];
		if (hasBrewOverrides) {
			items.push({
				id: 'reset',
				icon: ArrowCounterClockwiseIcon,
				label: 'Reset changes to saved',
				sub: 'Clear the Quick Controls override',
				onclick: () => params.reset()
			});
		}
		items.push({
			id: 'power',
			icon: !modeReady ? PlugsIcon : asleep ? SunIcon : MoonIcon,
			label: modeReady && asleep ? 'Wake machine' : 'Sleep machine',
			sub: modeReady ? undefined : 'Connect the DE1 first',
			disabled: !modeReady,
			dividerAbove: true,
			onclick: () => void (asleep ? app?.wakeMachine() : app?.requestMachineState(MachineState.Sleep))
		});
		return items;
	});

	// ── Quick Sheet callbacks ────────────────────────────────────────────
	function toggleAutoTare(v: boolean): void {
		settings.set('autoTareOnShotStart', v);
		void app?.applyAutoTare(v);
	}
	function toggleStopOnWeight(v: boolean): void {
		settings.set('stopOnWeight', v);
		void app?.applyStopOnWeight(v);
	}
	function toggleSteamEco(v: boolean): void {
		settings.set('steamEcoMode', v);
		void app?.applySteamEcoMode(v);
	}

	/**
	 * Pick a favorite profile — mark it active in the library store. The active
	 * profile feeds {@link paramSeed}, so the header, the ratio readout and the
	 * steppers re-seed reactively; there is no imperative pre-set to keep in
	 * sync. Refused with the lock's note while a shot or a guided brew holds
	 * the profile, as the picker is (the core's `profile_load_verdict`, #650).
	 */
	function selectFavorite(profile: CremaProfile): void {
		const verdict = profileLoadVerdict(lockInput);
		if (!verdict.load) {
			toast.info(verdict.message ?? "Couldn't load the profile");
			return;
		}
		if (!pickBrewProfile(profile.id)) return;
		// Picking a profile resolves the "Select a profile first" blocker
		// (and any sync-failed banner — the user's natural next move is
		// to tap Coffee again, which retries the upload).
		shotStartError = null;
	}

	/**
	 * Shot-start blocker shown when the user taps Coffee in an invalid state —
	 * the most common case being "no active profile selected". Shown in the
	 * status card (`brewStatus`, after a machine fault) in the danger
	 * palette, but **transient** rather than substate-driven: the user clears
	 * it by selecting a profile or by tapping the card's `✕`.
	 *
	 * `null` means "no shot-start blocker active". A non-null string is
	 * shown as the card's detail; the title is always "Can't start shot".
	 */
	let shotStartError = $state<string | null>(null);

	// ── Maintenance advisory ─────────────────────────────────────────────
	// The maintenance store (`#lib/maintenance/index.js`) integrates flow into a
	// litre counter and flags filter / descale / clean as `Ok = false`
	// once the configured intervals are exceeded. Surface that as a warning
	// status card on the brew page so the user sees it without digging into
	// Settings → Water; click routes them to the maintenance cards.
	const maintenance = getMaintenanceStore();
	const maintReadout = $derived(maintenance.readout);
	/**
	 * In-memory dismissed-keys set — a maintenance category the user
	 * dismissed *for this session*. Re-shown on page reload so the user
	 * cannot permanently silence a real maintenance need by tapping ✕.
	 * Re-derives the visible banner from the live readout minus this
	 * set so a re-tripped counter after dismiss still surfaces.
	 */
	let maintDismissed = $state(new Set<'filter' | 'descale' | 'clean' | 'screen' | 'burrs'>());
	/** Some tracked grinder's burrs are past their life. */
	const burrsDue = $derived(maintReadout.burrs.some((b) => !b.ok));
	/**
	 * The subset of due categories the user has not dismissed this
	 * session — joined into a comma-separated banner body. Empty string
	 * when everything is on schedule (or fully dismissed); the template
	 * branches on `!== ''` to decide whether to render.
	 */
	const maintVisibleText = $derived.by<string>(() => {
		const parts: string[] = [];
		if (!maintReadout.filterOk && !maintDismissed.has('filter')) parts.push('Filter due');
		if (!maintReadout.descaleOk && !maintDismissed.has('descale')) parts.push('Descale due');
		if (!maintReadout.cleanOk && !maintDismissed.has('clean'))
			parts.push('Clean due');
		if (!maintReadout.screenOk && !maintDismissed.has('screen')) parts.push('Shower screen due');
		if (burrsDue && !maintDismissed.has('burrs')) parts.push('Burrs due');
		return parts.join(', ');
	});
	/** Dismiss every currently-due maintenance category for this session. */
	function dismissMaintenance(): void {
		const next = new Set(maintDismissed);
		if (!maintReadout.filterOk) next.add('filter');
		if (!maintReadout.descaleOk) next.add('descale');
		if (!maintReadout.cleanOk) next.add('clean');
		if (!maintReadout.screenOk) next.add('screen');
		if (burrsDue) next.add('burrs');
		maintDismissed = next;
	}
	/** Route to Settings → Water & maintenance — the cards' canonical home. */
	function openMaintenance(): void {
		void goto(resolve('settings#water'));
	}

	const flowCal = getFlowCalStore();
	/** The props of the one {@link BrewStatusCard} Brew shows. */
	type BrewStatus = {
		title: string;
		text: string;
		variant: 'error' | 'warning';
		onClick?: () => void;
		linkLabel?: string;
		action?: { label: string; onClick: () => void };
		onDismiss?: () => void;
	};
	/**
	 * The condition Brew's status card shows, or `null`. One at a time, in
	 * this order: machine fault (the firmware clears it, so no ✕), shot-start
	 * blocker, maintenance due, empty bag. Shown at rest only
	 * ({@link showStatusCard}).
	 */
	const brewStatus = $derived.by<BrewStatus | null>(() => {
		if (ui.machineError != null) {
			return { title: 'Machine error', text: ui.machineError, variant: 'error' };
		}
		if (shotStartError != null) {
			return {
				title: "Can't start shot",
				text: shotStartError,
				variant: 'error',
				onDismiss: () => (shotStartError = null)
			};
		}
		if (maintVisibleText !== '') {
			return {
				title: 'Maintenance due',
				text: maintVisibleText,
				variant: 'warning',
				onClick: openMaintenance,
				linkLabel: 'Water & maintenance →',
				onDismiss: dismissMaintenance
			};
		}
		const fc = flowCal.view;
		if (fc?.copy?.statusCard && fc.activeProfileId) {
			const id = fc.activeProfileId;
			return {
				title: 'Flow calibration',
				text: fc.copy.statusCard,
				variant: 'warning',
				action: { label: 'Review', onClick: () => flowCal.open(id) }
			};
		}
		if (showEmptyBag && beanLibrary.activeBean) {
			return {
				title: 'Bag empty',
				text: emptyBagBannerText(beanLibrary.activeBean.name),
				variant: 'warning',
				action: { label: 'Switch bag', onClick: () => (bagPickerOpen = true) }
			};
		}
		return null;
	});
	/**
	 * At rest only: no shot and no steam / water / flush running, so the wide
	 * left column (which also holds the Phase or Mode card) never overflows.
	 */
	const showStatusCard = $derived(
		brewStatus !== null && !ui.shotInProgress && modeState === 'idle'
	);

	/**
	 * Whether a profile-sync upload is in flight — drives the "Syncing to
	 * DE1…" pip + spinner glyph on the Coffee button while the lazy
	 * re-upload's 1-2 s window is open. Reads the snapshot's
	 * `profileUploadProgress` (set by `ProfileUploadStarted` and cleared
	 * by `ProfileUploadCompleted` / `ProfileUploadFailed`) so any upload
	 * surface — connect-time defensive sync, shot-start lazy sync, or a
	 * manual Profiles-page Load on Brew — paints the indicator
	 * uniformly without per-surface bookkeeping.
	 */
	const profileSyncing = $derived(ui.profileUploadProgress !== null);

	/**
	 * Start / stop a shot via the real DE1 control surface (real, not stub).
	 *
	 * The orchestrator's `startShot(qc)` first verifies an active profile
	 * is selected, then waits until the DE1 holds the effective profile (the
	 * core's profile sync uploads it unless this connection already pushed
	 * it), then interposes a
	 * `HotWaterRinse` if `prefs.groupFlushBeforeShot` is on, then
	 * requests `Espresso`. `stopShot()` requests `Idle` which the
	 * firmware honours from any session state. We treat any non-Idle DE1
	 * state as "running" so a shot the user kicked off via the on-machine
	 * touch button can be stopped from the dashboard.
	 *
	 * Two error classes flow back as banners: {@link NoActiveProfileError}
	 * (the user hasn't picked a profile) and {@link ProfileSyncFailedError}
	 * (the lazy re-upload failed). Both clear themselves when the user
	 * picks a profile / taps Coffee again.
	 */
	// ── Tap-to-tare (issue #37) ──────────────────────────────────────────
	/** Copper pulse on the weight card after a tap-tare (scale-page parity). */
	let tarePulse = $state(false);
	let tarePulseTimer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => () => clearTimeout(tarePulseTimer));
	function pulseTare(): void {
		tarePulse = true;
		clearTimeout(tarePulseTimer);
		tarePulseTimer = setTimeout(() => (tarePulse = false), 600);
	}
	// ── The dose scale on Brew (#666) ─────────────────────────────────────
	const doseScale = $derived(ui.doseScale ?? NO_DOSE_SCALE);
	const doseName = $derived(doseScale.name ?? 'Dose scale');
	/** A 1 s clock, so the weight tile's 30 s after-shot edge lands without a reading. */
	let chipNow = $state(0);
	$effect(() => {
		const t = setInterval(() => (chipNow = performance.now()), 1000);
		return () => clearInterval(t);
	});
	/** Which scale the one weight tile follows (the core's `weight_chip`, display only). */
	const chipShows = $derived.by(() => {
		void ui;
		void chipNow;
		return app?.weightChip(recipeRun.live) ?? WeightChipShows.Scale;
	});
	const doseVessel = $derived(vesselReadout(ScaleRole.Dose, ui, beanLibrary.allContainers, prefs.weightUnit));
	const chip = $derived(
		weightChipDisplay(chipShows, { follow: doseScale.follow, doseName, ratio, noTare: doseVessel?.doseLine != null })
	);
	let vesselSheet = $state.raw<VesselSheet>(null);
	const scaleUp = (role: ScaleRole): boolean => (role === ScaleRole.Dose ? doseScale.state === 'ready' : scaleConnected);
	// Sheets close when a shot or hot water starts (never over Stop), and the
	// picker when its scale drops: what's on it when it's back isn't known.
	const openVesselSheet = $derived(
		cupScaleBusy(ui) || (vesselSheet?.kind === 'picker' && !scaleUp(vesselSheet.role)) ? null : vesselSheet
	);
	$effect(() => {
		// Closed, not hidden: it doesn't come back by itself.
		if (vesselSheet && !openVesselSheet) vesselSheet = null;
	});
	/** What a tap on Brew's weight depends on, besides the scale. */
	const tapNow = $derived({
		shot: running,
		hotWater: ui.machineStateName === MachineState.HotWater,
		recipe: recipeRun.live ? WeightTileRecipe.Live : manual ? WeightTileRecipe.Before : WeightTileRecipe.Profile,
		weighsOn: recipeRun.live ? runWeighsOn(recipeRun.view) : DeviceRole.CupScale,
		// Asked for here, before the core says so.
		starting: recipeRun.view?.starting ?? (recipeShot && !running ? MachineSession.Shot : undefined),
		waterCounting: waterCountingDown(recipeRun.view),
		handStep: recipeRun.current?.group === StepGroup.Hand
	});
	const tapOn = (role: ScaleRole) => weightTileTap({ ...tapNow, scale: role, connected: scaleUp(role) });
	/** A tap on Brew's weight, in a profile and a recipe: what the core's one rule says now. */
	function tapWeight(role: ScaleRole): void {
		if (!app) return;
		const { act, message } = tapOn(role);
		if (act === WeightTileAct.Tare) {
			void (role === ScaleRole.Dose ? app.tareDoseScale() : app.tareScale());
			pulseTare();
		} else if (act === WeightTileAct.Shot || act === WeightTileAct.HotWater) app.sayTareRefused(act === WeightTileAct.HotWater);
		else if (message) toast.info(message);
	}
	/**
	 * The wide page's picker already tares the brew scale before a recipe's
	 * Start, where the tile takes no tap yet (shared-brew-tiles.md, Q2).
	 */
	const pickerTares = (role: ScaleRole): boolean =>
		role === ScaleRole.Cup && !phoneLayout.current && scaleConnected && tapNow.recipe === WeightTileRecipe.Before && tapOn(role).act === WeightTileAct.Nothing;
	function tareNow(role: ScaleRole): void {
		if (!pickerTares(role)) return tapWeight(role);
		void app?.tareScale();
		pulseTare();
	}
	/** The Dose stepper's dose-scale extras (badge, line, action). */
	const doseInfo = $derived(
		doseStepperView({
			follow: doseScale.follow,
			doseName,
			unit: prefs.weightUnit,
			ratio,
			vesselLine: doseVessel?.doseLine ?? null
		})
	);
	function onDoseAction(kind: DoseAction): void {
		if (!app) return;
		if (kind === 'pause' || kind === 'resume') void app.setDoseFollowPaused(kind === 'pause');
		else if (kind === 'offer') void app.useCupWeightAsDose();
	}
	/**
	 * A recipe's milk is on the dose scale: the core weighs the jug on either.
	 * The jug weighed, else any jug; the cup scale's wins while it stands there.
	 */
	const milkOnDose = $derived.by(() => {
		if (!scaleConnected && doseScale.state === 'ready') return true;
		const weighed = steam.view?.containerId ?? steam.view?.step?.containerId;
		const jugOn = (role: ScaleRole) => {
			const id = ui.vessels[role].containerId;
			return id !== null && (weighed ? id === weighed : beanLibrary.allContainers.find((c) => c.id === id)?.shape === ContainerShape.Jug);
		};
		return jugOn(ScaleRole.Dose) && (!jugOn(ScaleRole.Cup) || cupVessel?.muted === true);
	});
	/** Brew's one weight tile, for a profile and a recipe. */
	const tile = $derived.by(() => {
		const quiet = (role: ScaleRole) => vesselReadout(role, ui, beanLibrary.allContainers, prefs.weightUnit, true);
		const steamStep = recipeRun.current?.detail?.type === 'steam';
		const step = recipeRun.current;
		const set = steam.view?.step?.stepId === step?.id ? steam.view?.step : undefined;
		const stepTarget = step?.target;
		const stepMilkG = step?.detail?.type === 'steam' ? (set?.setMilkG ?? step.detail.content.milkG ?? null) : null;
		return weightTile({
			chip,
			unit: prefs.weightUnit,
			now: tapNow,
			cup: { connected: scaleConnected, g: ui.scaleWeight, flow: ui.scaleFlow, vessel: cupVessel, quiet: quiet(ScaleRole.Cup) },
			dose: { connected: doseScale.state === 'ready', g: doseScale.weight, flow: doseScale.flow, vessel: doseVessel, quiet: quiet(ScaleRole.Dose) },
			page: { weight: weightM, flow: weightFlowVal, pinned: pinnedSample !== null },
			ownWeight: running || ui.shotInProgress || pinnedSample !== null,
			// A recipe with no shot has no yield, whatever profile was last picked.
			target: recipeShot || running || !manual ? yieldTarget.value : recipePreview ? convertWeight(recipePreview.cup.yieldG.value, prefs.weightUnit).value : null,
			// Its shot has the cup's tile, as a profile's.
			run:
				recipeRun.live && !recipeShot && !running
					? {
							onDose: steamStep ? milkOnDose : runWeighsOn(recipeRun.view) === DeviceRole.DoseScale,
							steam: steamStep ? { milkG: steamRun?.milkG ?? set?.milkG ?? null } : null,
							targetG: steamStep ? stepMilkG : stepTarget?.mode === TargetMode.Total ? stepTarget.g : null
						}
					: null
		});
	});
	const openPicker = $derived(tile.picks && scaleUp(tile.role) ? () => (vesselSheet = { kind: 'picker', role: tile.role }) : undefined);
	/** A long press opens it too, but not on the brew scale before a recipe's Start: its "Tare now" there is the chip's alone until Q2 is answered. */
	const holdPicker = $derived(tapNow.recipe === WeightTileRecipe.Before && tile.role === ScaleRole.Cup ? undefined : openPicker);
	const onTileTap = $derived(tile.tap.act === WeightTileAct.Nothing ? undefined : () => tapWeight(tile.role));
	const onTileChip = $derived(tile.picks ? tapVesselChip : undefined);
	function tapVesselChip(): void {
		const other = ui.vessels?.[tile.role].others[0];
		if (!scaleUp(tile.role)) return;
		if (tile.vessel?.chipTap === VesselChipTap.Switch && other) void app?.pickContainer(tile.role, other);
		else openPicker?.();
	}
	/** The recipe's Steam step the Steam card sets for this cup (#1207); null without one. */
	const steamCup = $derived(cupSteam(recipeRun.view, steam.view?.step, setCupSteam));
	function setCupSteam(runId: string, stepId: string, to: SteamSetTo | null): void {
		void app?.setSteamStep(runId, stepId, to).then(
			(refused) => refused && toast.info(refused),
			() => toast.info('That wasn’t set. Try again.')
		);
	}
	/** The same for the picked recipe with one shot, before Start arms it (#1494). */
	const steamWaits = $derived.by(() => {
		const r = selection.runnerRecipe;
		return r && !runOnBrew && shotCup ? readyCupSteam(recipeRun.ready(r.id), previewSteps(r.id), setCupSteam) : null;
	});
	/** What the milk sheet sets: the armed run's step, else the picked recipe's. */
	const milkCup = $derived(steamCup ?? steamWaits);
	// ── This cup's shot and milk, from their steps' rows (#1494, X91) ──
	/** The steps whose row opens an editor now: nothing runs on the DE1 but the count to the water, which opening one ends. */
	const cupEdits = $derived.by(() => {
		const free = !steamRun && recipeRun.view?.starting == null && (!footStops || waterCountingDown(recipeRun.view));
		return {
			shot: free && shotCup?.shot.open ? shotCup.shot.stepId : null,
			// A recipe with one shot; the others keep their milk in Quick Controls.
			milk: free && shotCup ? (milkCup?.step.stepId ?? null) : null,
			steam: milkCup?.step ?? null,
			openShot: openQuickOnDose,
			openMilk: () => void openMilkSheet()
		};
	});
	/**
	 * A recipe has Quick Controls while its one shot can change (X91), or while
	 * it has a Steam step to come: the Steam card sets that for this cup (#1207).
	 */
	const quickOffered = $derived(!manual || steamCup !== null || cupEdits.shot !== null);
	/** The phone sheet's section. */
	let quickTab = $state<'dial' | 'chart' | 'shot'>('dial');
	function openQuickOnDose(): void {
		quickTab = 'dial';
		params.set('doseGrindMode', 'dose');
		quickSheetOpen = true;
	}
	/** What the sheet has of the recipe with one shot. */
	const quickRecipe = $derived.by<RecipeSheet | null>(() => {
		if (!manual || !shotCup) return null;
		const { recipeId, shot } = shotCup;
		const at = { recipeId, stepId: shot.stepId };
		return {
			shot,
			onBack: () => void setRecipeShot({ ...at, field: CupField.Dose, value: null }),
			onKeep: (keepYield) => void setRecipeShot({ ...at, keepYield })
		};
	});
	// Opened on the shot, it goes when the shot starts or something else runs:
	// never over a Stop. Opened later, for the milk to come, it stays.
	let shotWasOpen = false;
	$effect(() => {
		const open = cupEdits.shot !== null;
		if (shotWasOpen && !open) quickSheetOpen = false;
		shotWasOpen = open;
	});
	let milkSheet = $state.raw<{ recipeId: string; stepId: string } | null>(null);
	const milkSheetAt = () => {
		const stepId = cupEdits.milk;
		const recipeId = shotCup?.recipeId;
		return stepId && recipeId ? { recipeId, stepId } : null;
	};
	/** Never over a Stop, and only on the step it was opened for. */
	const milkSheetOpen = $derived.by(() => {
		if (!milkSheet || footStops) return false;
		const at = milkSheetAt();
		return at?.recipeId === milkSheet.recipeId && at.stepId === milkSheet.stepId;
	});
	$effect(() => {
		// Closed, not hidden: it doesn't come back by itself.
		if (milkSheet && !milkSheetOpen) milkSheet = null;
	});
	async function openMilkSheet(): Promise<void> {
		// Water about to start by itself waits first: its Stop is under the sheet.
		await app?.recipeEditorOpened();
		milkSheet = milkSheetAt();
	}
	const quickOpen = $derived(quickSheetOpen && quickOffered);
	// Quick Controls edits them too.
	$effect(() => {
		if (quickOpen) untrack(() => void app?.recipeEditorOpened());
	});
	/** Any sheet or dialog up: a tap on it may close it, and the next may land on the page's buttons. */
	function onOverlayClick(): void {
		if (document.querySelector('[aria-modal="true"]')) pressGuard.uncovered();
	}
	/** These close by themselves too. */
	const covered = $derived(milkSheetOpen || quickOpen);
	let wasCovered = false;
	$effect.pre(() => {
		if (wasCovered && !covered) pressGuard.uncovered();
		wasCovered = covered;
	});
	// Withdrawn while open, the sheet must not come back by itself later.
	$effect(() => {
		if (!quickOffered) quickSheetOpen = false;
	});
	/** Android's top-bar actions, around the bar's Devices and Settings. */
	usePhoneBar(() => ({
		actions: [
			...(!quickOffered
				? []
				: [
						{
							id: 'quick',
							label: 'Quick Controls',
							icon: SlidersHorizontalIcon,
							haspopup: 'dialog' as const,
							onclick: () => (quickSheetOpen = true)
						}
					]),
			'devices',
			'settings',
			{
				id: 'more',
				label: 'More actions',
				icon: DotsThreeVerticalIcon,
				haspopup: 'dialog',
				onclick: () => (overflowOpen = true)
			}
		]
	}));
	/** What the recipe runner needs of Brew for a Steam step (#856). */
	const runnerSteam = $derived({
		run: ui.shotInProgress ? null : steamRun,
		rest: modeState === 'idle' && !ui.shotInProgress,
		elapsedSec: modeElapsedSec,
		heater: ui.latestTelemetry && !steamHot ? { c: ui.latestTelemetry.steamTemp, targetC: modeTargets.steamTempC } : null,
		groupHead: ui.startPolicy === StartPolicy.GroupHeadOnly,
		onStart: tapSteam
	});
	/** The hot water running, for a recipe's lead card. */
	const runnerWater = $derived({ pour: waterView, elapsedSec: modeElapsedSec, tempC: modeTargets.hotWaterTempC, startsAfterShot: machine.waterStartsAfterShot });
	/** The DE1's own readings, for a recipe's tiles. */
	const runnerMachine = $derived({
		group: {
			...liveHeadM,
			value: liveTel ? liveHeadM.value : UNKNOWN_VALUE,
			unit: liveTel ? liveHeadM.unit : '',
			ok: modeReady && !!liveTel && (manual ? groupHot : !!activeProfile && liveTel.temp >= activeProfile.brewTemp - 2)
		},
		steam: { ...liveSteamM, value: liveTel ? liveSteamM.value : UNKNOWN_VALUE, unit: liveTel ? liveSteamM.unit : '', ok: modeReady && steamHot },
		tank: { value: ui.waterLevel != null ? tankText.replace(' ', '') : UNKNOWN_VALUE, ok: modeReady && ui.waterLevel != null && !refillSoon },
		flow: fmt(liveTel?.flow)
	});
	/** "Hot water after the shot: Off · Change", where Settings has that switch and the recipe has such water. */
	const runnerWaterSetting = $derived.by(() => {
		const { steps } = recipeSteps;
		const follows = steps.some((s, i) => s.kind === StepKindName.Shot && steps[i + 1]?.kind === StepKindName.Water);
		if (!follows || prefs.waterAfterShot || !app?.waterFollowSetting?.shown) return null;
		return { onChange: () => void goto(resolve('settings#brew')) };
	});
	/** The dose scale as the recipe runner shows it, for a recipe that weighs on it (#877). */
	const runnerDose = $derived({
		connected: doseScale.state === 'ready',
		weightG: doseScale.weight,
		flowGs: doseScale.flow,
		shown: tile.dose,
		onTare: () => tapWeight(ScaleRole.Dose)
	});

	async function stopShot(): Promise<void> {
		shotStartError = null;
		await app?.stopShot();
	}

	/** The Wake button's words. It still takes a tap while the DE1 wakes. */
	const wakeLabel = $derived(ui.wakePending ? 'Waking…' : 'Wake');
	/** What the Coffee button shows (#1299): Stop, then Wake while the DE1 sleeps. */
	const coffeeShows = $derived(
		stoppable ? CoffeeButton.Stop : ui.machineStateName === MachineState.Sleep ? CoffeeButton.Wake : CoffeeButton.Coffee
	);
	const coffeePress = new PressShown(() => coffeeShows);
	const coffeeControl = $derived<Control>({ id: `coffee|${coffeeShows}`, starts: coffeeShows === CoffeeButton.Coffee, hand: false });
	$effect.pre(() => pressGuard.shows(manual ? footControl : coffeeControl));

	/**
	 * The Coffee button's tap (#1299): it does what it showed when touched.
	 * The core's `coffee_tap` decides: a sleeping DE1 is only woken, so no
	 * start check (a missing scale, say) gets in the way.
	 */
	async function tapCoffee(showed: CoffeeButton): Promise<void> {
		if (!app) return;
		const input: CoffeeTapInput = { showed, asleep: ui.machineStateName === MachineState.Sleep };
		let tap: CoffeeTap;
		try {
			tap = JSON.parse(coffeeTapJson(JSON.stringify(input))) as CoffeeTap;
		} catch {
			tap = showed === CoffeeButton.Stop ? CoffeeTap.Stop : CoffeeTap.Nothing;
		}
		if (tap === CoffeeTap.Stop) return stopShot();
		if (tap === CoffeeTap.Wake) return void app.wakeMachine();
		if (tap === CoffeeTap.Start) return startShot();
	}

	async function startShot(): Promise<void> {
		if (!app) return;
		// `startShot` claims the start synchronously, so the button reads Stop
		// before this returns; the orchestrator refuses a second start anyway.
		shotStartError = null;
		try {
			// Freeze the live Quick Sheet snapshot onto the orchestrator
			// so the next `ShotCompleted` can persist it onto the
			// `StoredShot` (yield target, brew temp, pre-infuse, stop-
			// on-weight, auto-tare). Mirrors the bean / grinder-model
			// snapshot pattern — capture-time-frozen, not live-read at
			// export, so a later dial change cannot rewrite history.
			const live = params.current;
			// The brew temp and pre-infusion the shot actually runs with
			// (after the core's clamp), so history records what was sent.
			app.setBrewParamsSnapshot({
				yieldTarget: paramSeed.yield,
				brewTemp: paramSeed.brewTemp,
				preinfuseTarget: paramSeed.preinf,
				stopOnWeight: live.stopOnWeight,
				autoTare: live.autoTare
			});
			// The fingerprint compare + lazy re-upload happens inside
			// `startShot()`; when no upload is needed the call returns
			// promptly. `profileUploadProgress` (above) is the visible
			// indicator during a genuine upload window.
			await app.startShot();
		} catch (e) {
			if (
				e instanceof NoActiveProfileError ||
				e instanceof ProfileSyncFailedError ||
				e instanceof ScaleRequiredError
			) {
				shotStartError = e.message;
			} else {
				throw e;
			}
		}
	}

	/**
	 * Document-level click handler: any click that lands outside the chart
	 * unpins. The LiveChart's own `onPin` callback fires *before* this for
	 * in-chart clicks, so it always wins; we only see clicks that bubbled
	 * up through the document without being absorbed by the chart's
	 * overlay div. Listener installed only while pinned to keep the page
	 * quiet otherwise.
	 */
	function onDocClick(e: MouseEvent): void {
		if (pinnedTimeSec === null) return;
		const target = e.target as Element | null;
		if (target?.closest('.crema-chart')) return;
		pinnedTimeSec = null;
	}
</script>

<svelte:window onkeydown={onKeydown} onclick={onDocClick} onclickcapture={onOverlayClick}></svelte:window>

{#snippet cupChip(place?: 'start' | 'end')}
	<CupChip
		{place}
		view={cupChipShown ? (app?.cupView ?? null) : null}
		saveLabel={quickSave.label}
		saveEnabled={quickSave.enabled}
		onReset={resetCupItem}
		onResetBrew={resetBrewDose}
		onResetMilk={(stepId) => void resetCupMilk(stepId)}
		onResetAll={resetAllCup}
		onSave={() => void runSave()}
		onSaveGrind={saveBrewGrind}
	/>
{/snippet}
{#snippet headerChip()}{@render cupChip('start')}{/snippet}
{#snippet doseChip()}{@render cupChip('end')}{/snippet}
{#snippet cupLines()}
	<CupLines lines={app?.cupView?.lines ?? []} onAction={(line) => void cupLineAction(line)} />
{/snippet}
{#snippet vesselLine()}
	{#if tile.line}
		<VesselLine vessel={tile.line} lead={tile.lead} onLedger={running || !tile.picks ? undefined : () => (vesselSheet = { kind: 'ledger', role: tile.role })} />
	{/if}
{/snippet}

<!-- Brew's weight tile among a wide page's readouts, a profile's and a recipe's. -->
{#snippet weightReadout()}
	<ChannelReadout
		icon="scales"
		label={tile.label.toUpperCase()}
		value={tile.value}
		unit={tile.unit}
		color="var(--tel-weight)"
		target={tile.target ?? undefined}
		note={tile.note}
		secondaryLabel={tile.flow === null ? undefined : 'FLOW'}
		secondaryValue={tile.flow ?? undefined}
		secondaryUnit="g/s"
		secondaryColor="var(--tel-weight-2)"
		onclick={onTileTap}
		onhold={holdPicker}
		dimmed={tile.dimmed}
		flash={tarePulse}
		line={tile.line ? vesselLine : undefined}
	>
		{#snippet labelExtra()}
			{#if tile.vessel}<VesselChip vessel={tile.vessel} onTap={onTileChip} />{/if}
			{#if tile.weighed}<span class="dose-weighed-tag">weighed</span>{/if}
		{/snippet}
	</ChannelReadout>
{/snippet}
<!-- The phone's tiles, a profile's and a recipe's. -->
{#snippet machineStats()}
	<PhoneMachineStats
		group={{ value: tileMeasure(runnerMachine.group), ok: runnerMachine.group.ok }}
		steam={{ value: tileMeasure(runnerMachine.steam), ok: runnerMachine.steam.ok }}
		tank={runnerMachine.tank}
		scale={{ value: tile.phoneValue, ok: tile.ok }}
		scaleLabel={tile.phoneLabel}
		scaleNote={tile.phoneNote}
		vessel={tile.vessel}
		onChip={onTileChip}
		onHold={holdPicker}
		onTare={onTileTap}
		{tarePulse}
	/>
{/snippet}

{#snippet liveChart()}
	<LiveChart
		compact={phoneLayout.current}
		series={ui.shotTelemetry}
		behind={behindShot}
		goalSegments={activeProfile?.segments}
		showPressure={prefs.showPressure}
		showResistance={prefs.showResistance}
		showFlow={prefs.showFlow}
		showVolume={prefs.showVolume}
		showHeadTemp={prefs.showHeadTemp}
		showMixTemp={prefs.showMixTemp}
		showWeight={prefs.showWeight}
		showWeightFlow={prefs.showWeightFlow}
		smoothPressure={prefs.smoothPressure}
		pinnedTimeSec={pinnedTimeSec}
		stopMarkSec={getScaleButtonFeedback().stopMarkSec}
		onPin={(t) => pinnedTimeSec = t}
	/>
{/snippet}
{#snippet chartPanel()}
	<div class="crema-chart">
		<!-- Always mounted: an empty series renders bare axes + grid (the
		     "ready" state); a finished shot's curve stays until the next
		     shot starts. The same snippet renders in the enlarge modal
		     (issue #11), so the live chart isn't re-mounted mid-shot. -->
		{#if behindShot}<div class="crema-chart-behind"><BehindLabel shot={behindShot} /></div>{/if}
		<div class="crema-chart-plot">{@render liveChart()}</div>
		<button
			type="button"
			class="crema-chart-expand"
			onclick={() => chartExpanded = true}
			aria-label="Enlarge chart"
			title="Enlarge chart"
		>
			{#if phoneLayout.current}
			<ArrowsOutIcon aria-hidden="true" />
		{:else}
			<Icon cls="ph ph-arrows-out" aria-hidden="true" />
		{/if}
		</button>
	</div>
	{#if chartExpanded}
		<ChartModal onclose={() => chartExpanded = false}>{@render liveChart()}</ChartModal>
	{/if}
{/snippet}
{#snippet channelReadouts()}
	<!--
		Cards group by channel, as the chart's colour pairs and legend
		toggles do: FLOW carries machine flow plus dispensed volume (the
		flow colours), WEIGHT carries scale weight plus scale flow (the
		weight colours). This replaces #92's flow-beside-flow pairing.
	-->
	<div class="crema-readouts">
		<ChannelReadout
			icon="gauge"
			label="PRESSURE"
			value={pressureM.value}
			unit={pressureM.unit}
			color="var(--tel-pressure)"
			secondaryLabel="RESISTANCE"
			secondaryValue={resistanceVal}
			secondaryUnit={resistanceUnit}
			secondaryColor="var(--tel-pressure-2)"
		/>
		<ChannelReadout
			icon="drop"
			label="FLOW"
			value={fmt(tel?.flow)}
			unit="ml/s"
			color="var(--tel-flow)"
			secondaryLabel="VOLUME"
			secondaryValue={dispensedVolumeVal}
			secondaryUnit={dispensedVolumeUnit}
			secondaryColor="var(--tel-flow-2)"
		>
			{#snippet labelExtra()}<FlowCalChip />{/snippet}
		</ChannelReadout>
		<ChannelReadout
			icon={tempChannel.icon}
			label={tempChannel.label}
			value={tempChannel.value}
			unit={tempChannel.unit}
			color={tempChannel.color}
			target={recipePreview && !recipeShot ? convertTemp(recipePreview.cup.brewTemp.value, prefs.tempUnit).value : tempChannel.target}
			secondaryLabel={tempChannel.secondaryLabel}
			secondaryValue={tempChannel.secondaryValue}
			secondaryUnit={tempChannel.secondaryUnit}
			secondaryColor="var(--tel-temp-2)"
		/>
		{@render weightReadout()}
	</div>
{/snippet}
<!-- What the next shot is planned to do: a recipe has no curve of its own yet. -->
{#snippet planPanel()}
	{#if recipePlan}<div class="crema-chart is-plan" role="img" aria-label="Planned curve of {recipePlan.name}"><ProfilePreview segments={recipePlan.segments} preinf={preinfusionDial(recipePlan).seconds} plan /></div>{/if}
{/snippet}
<!-- Once the recipe's shot has started, when this cup changed it (#1494). -->
{#snippet shotLocked()}
	{#if shotCup?.shot.lockedLine}<p class="crema-dose-line" data-testid="shot-dose-locked">{shotCup.shot.lockedLine}</p>{/if}
{/snippet}
<!-- A recipe's ready card: the profile page's, on the profile and the numbers its own shot starts with. -->
{#snippet recipeReadyCard(shotLine?: Snippet)}
	{@const shot = recipePreview}
	{@const dose = shot ? shot.cup.dose.value : 0}
	{@const peak = peakPressureBar(shot?.profile.segments)}
	{#if shot || recipeAmount}
		<PhoneReadyCard
			{readiness}
			{notReady}
			ttr={ttrView}
			ttrFromWallMs={ui.timeToReadyFromWallMs}
			tempUnit={prefs.tempUnit}
			group={liveTel ? `Group ${formatTemp(liveTel.temp, prefs.tempUnit)}` : 'Group —'}
			dose={convertWeight(dose, prefs.weightUnit)}
			yieldOut={convertWeight(shot?.cup.yieldG.value, prefs.weightUnit)}
			ratio={formatRatio(dose, shot?.cup.yieldG.value ?? null)}
			doseFollow={shot && (doseInfo.line || doseInfo.badge) ? { badge: shotLine ? null : doseInfo.badge, line: doseInfo.line } : null}
			segments={shot?.profile.segments}
			preinf={shot ? preinfusionDial(shot.profile).seconds : undefined}
			temp={convertTemp(shot?.cup.brewTemp.value, prefs.tempUnit)}
			preinfSeconds={shot?.cup.preinf.value ?? 0}
			pressure={peak != null ? convertPressure(peak, prefs.pressureUnit) : null}
			estTime={estimatedShotSeconds(shot?.profile)}
			amount={shot ? null : recipeAmount}
			{shotLine}
		/>
	{/if}
	{#if shot}{@render cupLines()}{/if}
{/snippet}
<!-- The same on a wide page: the timer and the ratio, in their own cards. A recipe with one shot says it over its steps. -->
{#snippet recipeReadyWide()}
	{#if ttrView}
		<TimeToReadyTimer view={ttrView} fromWallMs={ui.timeToReadyFromWallMs} tempUnit={prefs.tempUnit} />
	{:else}
		<ExtractionTimer seconds={0} step={readinessLabel(readiness, notReady)} />
	{/if}
	{#if recipePreview}
		{#if !shotCup}
			{@const { dose, yieldG } = recipePreview.cup}
			<div class="crema-target">
				<div class="t-eyebrow">Ratio</div>
				<div class="crema-target-val">
					<span>{formatRatio(dose.value, yieldG.value)}</span>
					<span class="crema-target-unit">{targetText(dose.value, prefs.weightUnit)} → {targetText(yieldG.value, prefs.weightUnit)}</span>
				</div>
			</div>
		{/if}
		{@render cupLines()}
	{:else if recipeAmount}
		<div class="crema-target">
			<div class="t-eyebrow">{recipeAmount.label}</div>
			<div class="crema-target-val">
				<span>{recipeAmount.value} {recipeAmount.unit}</span>
				<span class="crema-target-unit">{recipeAmount.of}</span>
			</div>
		</div>
	{/if}
{/snippet}
<!-- The shot before this cup (designs/recipe-brew): this session's, else the newest in History. -->
{#snippet recipeLastShot()}
	{#if previousShot}
		<LastShotCard
			shot={previousShot.shot}
			dose={previousShot.dose}
			stopReason={previousShot.stopReason}
			stored={previousShot.stored}
			series={previousShot.series}
			onOpen={(id) => void goto(resolve(`history?shot=${encodeURIComponent(id)}`))}
			onRate={(id, n) => historyStore.setRating(id, n)}
		/>
	{/if}
{/snippet}
{#snippet modeChips()}
	{#if !manual}
	<ModeChip
		kind="steam"
		active={modeState === 'steaming'}
		ready={modeReady}
		atTemperature={steamHot}
		icon="cloud"
		label="Steam"
		sub={probeChipSub ?? (phoneLayout.current ? phoneChipSubs.steam : steamChipSub)}
		onTap={(stop, at) => modeTap(MachineState.Steam, stop, at)}
	/>
	{/if}
	{#if !manual || !phoneLayout.current}
	<ModeChip
		kind="water"
		active={modeState === 'dispensing'}
		ready={modeReady}
		atTemperature={groupHot}
		icon="drop"
		label={phoneLayout.current ? 'Water' : 'Hot water'}
		sub={phoneLayout.current ? phoneChipSubs.water : waterChipSub}
		onTap={(stop, at) => modeTap(MachineState.HotWater, stop, at)}
	/>
	{/if}
	{#if !manual}
	<ModeChip
		kind="flush"
		active={modeState === 'flushing'}
		ready={modeReady}
		atTemperature={groupHot}
		icon="sparkle"
		label="Flush"
		sub={phoneLayout.current ? phoneChipSubs.flush : flushChipSub}
		onTap={(stop, at) => modeTap(MachineState.HotWaterRinse, stop, at)}
	/>
	{/if}
{/snippet}
{#snippet manualStartButton()}
	<!-- A recipe's Coffee: one button throughout, so the focus stays on it. What
	     a press does is what it showed when it began (`pressGuard`). -->
	{#if recipeRun.foot !== 'none'}
	<div class="foot-main">
	{#if recipeRun.foot === 'stop' && !stoppable && steamRun?.appStop && !steamRun.puffing}
		<button type="button" class="sm-btn" disabled={!steamRun.canStopSooner} onclick={steam.stopSooner}>−5 s</button>
	{/if}
	<button
		class="crema-bigbtn"
		class:running={footStops}
		disabled={manualDisabled}
		aria-disabled={footWaits || undefined}
		onpointerdown={(e) => pressGuard.down(footControl, e)}
		onkeydown={(e) => pressGuard.key(e, footControl)}
		onblur={pressGuard.blur}
		onclick={footClick}
	>
		{#if footStops}<StopIcon weight="fill" aria-hidden="true" />
		{:else if recipeRun.foot === 'wake'}<SunIcon weight="fill" aria-hidden="true" />
		{:else if STARTS.has(recipeRun.foot)}<CoffeeIcon weight="fill" aria-hidden="true" />
		{:else if recipeRun.foot === 'resume'}<PlayIcon weight="fill" aria-hidden="true" />{/if}
		<span>{manualButton}</span>
	</button>
	</div>
	{/if}
{/snippet}
{#snippet shotButton()}
	<button
		class="crema-bigbtn"
		class:running={stoppable}
		class:is-syncing={profileSyncing && coffeeShows === CoffeeButton.Coffee}
		disabled={!modeReady}
		onpointerdown={(e) => {
			coffeePress.down(e);
			pressGuard.down(coffeeControl, e);
		}}
		onpointercancel={coffeePress.forget}
		onkeydown={(e) => pressGuard.key(e, coffeeControl)}
		onblur={(e) => {
			coffeePress.forget();
			pressGuard.blur(e);
		}}
		onclick={coffeeClick}
	>
		{#if profileSyncing && coffeeShows === CoffeeButton.Coffee}
			<!-- Sync pip — visible only while a profile upload
			     is in flight on the Coffee leg (not while the
			     shot is already running). Spinner glyph + the
			     "Syncing to DE1…" caption replaces the usual
			     coffee icon + label for the 1-2 s upload
			     window. -->
			<ArrowsClockwiseIcon class="crema-bigbtn-spinner" aria-hidden="true" />
			<span>Syncing to DE1…</span>
		{:else}
			{#if !phoneLayout.current}
				<Icon cls={'ph-fill ph-' + (stoppable ? 'stop' : coffeeShows === CoffeeButton.Wake ? 'sun' : 'coffee')} aria-hidden="true" />
			{:else if stoppable}
				<StopIcon aria-hidden="true" />
			{:else if coffeeShows === CoffeeButton.Wake}
				<SunIcon weight="fill" aria-hidden="true" />
			{:else}
				<CoffeeIcon aria-hidden="true" />
			{/if}
			<span>{stoppable ? 'Stop' : coffeeShows === CoffeeButton.Wake ? wakeLabel : 'Coffee'}</span>
		{/if}
	</button>
{/snippet}

{#if bagPickerOpen && !ui.shotInProgress}
	<BeanPicker
		currentBeanId={beanLibrary.activeBeanId}
		allowArchived={false}
		clearLabel="No bean"
		onPick={(bean) => switchBag(bean.id)}
		onClear={() => switchBag(null)}
		onClose={() => (bagPickerOpen = false)}
	/>
{/if}

<VesselSheets
	app={app ?? null}
	sheet={openVesselSheet}
	readout={openVesselSheet?.role === ScaleRole.Dose ? doseVessel : cupVessel}
	canTare={openVesselSheet != null && (tapOn(openVesselSheet.role).act !== WeightTileAct.Nothing || pickerTares(openVesselSheet.role))}
	onTare={tareNow}
	onClose={() => (vesselSheet = null)}
/>

<CupSheet
	open={milkSheetOpen}
	steam={milkCup}
	steamParams={params}
	resets={milkCup?.step.setMilkG != null || milkCup?.step.setS != null}
	onReset={() => milkCup?.set(null)}
	onClose={() => (milkSheet = null)}
/>

{#snippet steamRestCard()}
	{#if steamRest}
		<SteamRestCard
			view={steamRest}
			lastStop={steam.lastStop}
			unit={prefs.weightUnit}
			phone={phoneLayout.current}
			onTopUp={steam.topUp}
			onCalibrate={steam.openSheet}
		/>
	{/if}
{/snippet}

<div class="qcontain">
	{#if phoneLayout.current}
		<div class="pbrew">
			<PhoneBrewStrip
				title={manual && selection.recipe
					? `${selection.recipe.name} · ${methodLabel(selection.recipe.method)}`
					: manual && selection.runnerRecipe
						? [selection.runnerRecipe.name, selection.runnerRecipe.method ? methodLabel(selection.runnerRecipe.method) : null].filter(Boolean).join(' · ')
						: profileName}
				beanLine={noBeans ? 'No beans needed' : headerBeanName}
				specLine={noBeans ? null : stripSpecLine}
				specMarker={grindInfo.marker}
				specMarkerTitle={grindInfo.markerTitle}
				grinders={grinderRows}
				activeGrinderId={beanLibrary.activeGrinder?.id ?? null}
				onSelectGrinder={pickGrinder}
				onManageGrinders={openDevicesGrinder}
				freshLabel={noBeans ? null : headerFreshLabel}
				freshColor={headerFreshColor}
				syncLabel={profileSyncLabel}
				profiles={stripProfiles}
				beans={stripBeans}
				recipes={stripRecipes}
				allProfiles={allStripProfiles}
				allRecipes={allStripRecipes}
				allBeans={allStripBeans}
				activeRecipeId={manual ? (selection.recipe?.id ?? selection.runnerRecipe?.id ?? null) : null}
				onSelectRecipe={(id) => {
					if (!pickLock?.recipesLocked) pickBrewRecipe(id, { kind: 'favourite' });
				}}
				onAllRecipes={() => void goto(`${resolve('/profiles')}?filter=recipes`)}
				recipesCollapsed={stripPicker?.collapsed ?? false}
				onNewRecipe={() => openRecipeEditor(newRecipeFor(selection.recipe?.method ?? 'pourover'), true)}
				profilesLocked={pickLock ? pickLock.note : null}
				recipesLocked={pickLock?.recipesLocked ? pickLock.note : null}
				activeProfileId={profileStore.activeId}
				activeBeanId={beanLibrary.activeBeanId}
				onSelectProfile={(id) => {
					if (pickLock || !pickBrewProfile(id)) return;
					shotStartError = null;
				}}
				onSelectBean={(id) => activateBean(id)}
				onAllProfiles={() => void goto(resolve('profiles'))}
				onAllBeans={() => void goto(resolve('beans'))}
			/>
			{#if !doseRow}{@render cupChip()}{/if}
			{#if manual && !recipeShot}
				<div class="pbrew-body">
						{#if recipesOff}<p class="crema-recipes-off is-phone" role="status" data-testid="recipes-off">{recipesOff}</p>{/if}
						<RecipeRunner
							{doseChip}
							run={recipeRun}
							recipe={selection.runnerRecipe}
							doneRow={recipeDoneRow.value}
							onRate={(id, n) => historyStore.setRating(id, n)}
							onNotes={openRecipeNotes}
							guard={pressGuard}
							connected={scaleConnected}
							weightG={ui.scaleWeight}
							flowGs={ui.scaleFlow}
							dose={runnerDose}
							steam={runnerSteam}
							water={runnerWater}
							shotS={ui.shotInProgress ? elapsedSec : null}
							shot={recipeMade}
							tiles={machineStats}
							waterSetting={runnerWaterSetting}
							onBrewDose={(id, g, keep) => void setBrewDose(id, g, keep)}
							onEditor={() => void app?.recipeEditorOpened()}
							edits={cupEdits}
							backTo={doneBackTo}
							onSaveDone={(line) => void cupLineAction(line)}
							phone
						>
							{#snippet ready(shotLine)}{@render recipeReadyCard(shotLine)}{/snippet}
							{#snippet last()}{@render recipeLastShot()}{/snippet}
						</RecipeRunner>
				</div>
			{:else}
			{#if steamRun && !ui.shotInProgress}
				<SteamRunCard
					run={steamRun}
					elapsedSec={modeElapsedSec}
					unit={prefs.weightUnit}
					phone
					onSooner={steam.stopSooner}
					onStop={cancelMode}
				/>
			{:else if steamRest && !recipeShot}
				{@render steamRestCard()}
			{:else if modeBanner && !ui.shotInProgress}
				<PhoneModeBanner
					label={modeBanner.label}
					meta={modeBanner.meta}
					color={modeBanner.color}
					pct={pour ? pour.pct : modeProgressPct}
					{pour}
					onStop={cancelMode}
				/>
			{/if}
			<div class="pbrew-body">
				{#if ui.shotInProgress || recipeShot}
					<PhoneShotTimer
						seconds={elapsedSec}
						phase={phaseLabel}
						ratio={formatRatio(p.dose, Math.max(0, weight ?? 0))}
						yieldText={yieldLine}
						yieldPct={barPct}
					/>
					<div class="pbrew-chips">
						<PhoneDualChip
							label="Pressure"
							value={pressureM.value}
							unit={pressureM.unit}
							color="var(--tel-pressure)"
							secondaryLabel="Resistance"
							secondaryValue={resistanceVal}
							secondaryUnit=""
							secondaryColor="var(--tel-pressure-2)"
						/>
						<PhoneDualChip
							label="Flow"
							value={fmt(tel?.flow)}
							unit="ml/s"
							color="var(--tel-flow)"
							secondaryLabel="Volume"
							secondaryValue={dispensedVolumeVal}
							secondaryUnit={dispensedVolumeUnit}
							secondaryColor="var(--tel-flow-2)"
						>
							{#snippet labelExtra()}<FlowCalChip compact />{/snippet}
						</PhoneDualChip>
						<PhoneDualChip
							label={tempChannel.label}
							value={tempChannel.value}
							unit={tempChannel.unit}
							color={tempChannel.color}
							secondaryLabel={tempChannel.secondaryLabel}
							secondaryValue={tempChannel.secondaryValue}
							secondaryUnit={tempChannel.secondaryUnit}
							secondaryColor="var(--tel-temp-2)"
						/>
						<PhoneDualChip
							label="Weight"
							value={weightM.value}
							unit={weightM.unit}
							color="var(--tel-weight)"
							secondaryLabel="Flow"
							secondaryValue={weightFlowVal}
							secondaryUnit="g/s"
							secondaryColor="var(--tel-weight-2)"
						/>
					</div>
					{#if recipeShot}<RecipeShotSteps view={recipeSteps} phone />{@render shotLocked()}{/if}
					{@render chartPanel()}
				{:else}
					<PhoneReadyCard
						{readiness}
						{notReady}
						ttr={ttrView}
						ttrFromWallMs={ui.timeToReadyFromWallMs}
						tempUnit={prefs.tempUnit}
						group={liveTel ? `Group ${formatTemp(liveTel.temp, prefs.tempUnit)}` : 'Group —'}
						dose={convertWeight(p.dose, prefs.weightUnit)}
						yieldOut={yieldTarget}
						{ratio}
						doseFollow={doseInfo.line || doseInfo.badge
							? { badge: doseInfo.badge, line: doseInfo.line }
							: null}
						segments={activeProfile?.segments}
						preinf={activePreinfusionDial?.seconds}
						temp={brewTempTarget}
						preinfSeconds={p.preinf}
						pressure={readyPressure}
						estTime={estimatedShotSeconds(activeProfile)}
					/>
					{@render cupLines()}
					{#if showLastShot && lastShot}
						<LastShotCard
							shot={lastShot}
							dose={p.dose}
							stopReason={ui.lastStopReason}
							stored={lastStoredShot}
							series={ui.shotTelemetry}
							onOpen={(id) => void goto(resolve(`history?shot=${encodeURIComponent(id)}`))}
							onRate={(id, n) => historyStore.setRating(id, n)}
						/>
					{:else if showDialIn && lastBeanShot}
						<DialInCard
							shot={lastBeanShot}
							onStart={(s) => void applyDialIn(s)}
							onOpen={(s) => void goto(resolve(`history?shot=${encodeURIComponent(s.id)}`))}
						/>
					{/if}
					{@render machineStats()}
					{#if showStatusCard && brewStatus}<BrewStatusCard {...brewStatus} />{/if}
					{#if saverPhotos}<SaverAllowChip />{/if}
				{/if}
			</div>
			{/if}
			<div class="pbrew-foot" {@attach keepToastsAbove}>
				<div class="pbrew-modes">{@render modeChips()}</div>
				{#if manual}{@render manualStartButton()}{:else}{@render shotButton()}{/if}
			</div>
		</div>
		<PhoneQuickSheet
			{params}
			open={quickSheetOpen && quickOffered}
			onClose={() => (quickSheetOpen = false)}
			{yieldTargetOn}
			{onToggleYieldTarget}
			onToggleStopOnWeight={toggleStopOnWeight}
			onToggleAutoTare={toggleAutoTare}
			onToggleSteamEco={toggleSteamEco}
			steamCup={quickRecipe ? milkCup : steamCup}
			recipe={quickRecipe}
			bind:tab={quickTab}
			onSave={() => void runSave()}
			saveEnabled={quickSave.enabled}
				saveIncludesGrind={quickSave.includesGrind}
				saveLabel={quickSave.label}
				grindInfo={grindInfo}
				{doseInfo}
				{onDoseAction}
			onSaveAsNew={quickSave.offersSaveAsNew ? () => void runSave('new') : undefined}
			onSaveToProfile={quickSave.offersSaveToProfile ? () => void runSave('profile') : undefined}
		/>
		<PhoneOverflowSheet
			open={overflowOpen}
			title={profileName}
			items={overflowItems}
			onClose={() => (overflowOpen = false)}
		/>
	{:else}
		<div class="crema-dash">
			<!-- Profile header strip -->
			<BrewHeader
				profileName={profileName}
				profileMeta={`Pre-inf ${p.preinf}s · ${ratio} · ${formatWeight(p.yield, prefs.weightUnit)} · ${formatTemp(p.brewTemp, prefs.tempUnit)}`}
				profileSpec={profileIdentity}
				profileTags={profileTags}
				loadedSubline={loadedShapeSubline}
				syncLabel={profileSyncLabel}
				syncTitle={profileSyncTitle}
				canEditProfile={!!profileStore.activeId}
				profileItems={profilePickerItems}
				activeProfileId={profileStore.activeId}
				beanName={headerBeanName}
				beanMeta={headerBeanMeta}
				beanPrep={headerBeanPrep}
				beanTags={headerBeanTags}
				freshLabel={headerFreshLabel}
				freshColor={headerFreshColor}
				beanItems={beanPickerItems}
				activeBeanId={beanLibrary.activeBeanId}
				beanRank={rankBeansForPicker}
				grinderName={beanLibrary.activeGrinder?.name ?? 'No grinder'}
				grinderStarred={activeGrinderStarred}
				grindLabel={grindInfo.label}
				grindMarker={grindInfo.marker}
				grindMarkerTitle={grindInfo.markerTitle}
				{grinderRows}
				activeGrinderId={beanLibrary.activeGrinder?.id ?? null}
				allGrinders={beanLibrary.allGrinders}
				onSelectGrinder={pickGrinder}
				onAddGrinder={addGrinderChoice}
				onEditBagGrinds={editActiveBean}
				onDevices={openDevicesGrinder}
				quickSheetOpen={quickSheetOpen}
				onEditProfile={editActiveProfile}
				onSelectProfile={(id) => {
					if (pickLock || !pickBrewProfile(id)) return;
					shotStartError = null;
				}}
				recipe={recipeHeader}
				chip={cupChipShown && app?.cupView?.chip ? headerChip : null}
				recipeQuick={quickOffered}
				{recipeItems}
				activeRecipeId={manual ? (selection.recipe?.id ?? selection.runnerRecipe?.id ?? null) : null}
				{pickLock}
				onSelectRecipe={(id) => pickBrewRecipe(id)}
				onAddRecipe={() => openRecipeEditor(newRecipeFor(selection.recipe?.method ?? 'pourover'), true)}
				onRecipeLibrary={() => void goto(`${resolve('/profiles')}?filter=recipes`)}
				onEditRecipe={pickLock?.recipesLocked ? undefined : editSelectedRecipe}
				onAddProfile={() => void goto(resolve('profiles/new'))}
				onProfileLibrary={() => void goto(resolve('profiles'))}
				onEditBean={editActiveBean}
				onSelectBean={(id) => activateBean(id)}
				onAddBean={() => void goto(resolve('beans/new'))}
				onBeanLibrary={() => void goto(resolve('beans'))}
				onOpenQuick={() => quickSheetOpen = true}
			/>
			{#if !recipeHeader && cupChipShown && app?.cupView?.chip}
				<div class="cup-chip-row">{@render cupChip()}</div>
			{/if}

			{#if manual && !recipeShot}
				<!-- Manual (brew modes §3): the recipe in the dashboard's frame. -->
				{#if recipesOff}<p class="crema-recipes-off" role="status" data-testid="recipes-off">{recipesOff}</p>{/if}
				<RecipeRunner
					run={recipeRun}
					recipe={selection.runnerRecipe}
					doneRow={recipeDoneRow.value}
					onRate={(id, n) => historyStore.setRating(id, n)}
					onNotes={openRecipeNotes}
					guard={pressGuard}
					connected={scaleConnected}
					weightG={ui.scaleWeight}
					flowGs={ui.scaleFlow}
					dose={runnerDose}
					steam={runnerSteam}
					water={runnerWater}
					shotS={ui.shotInProgress ? elapsedSec : null}
					machine={runnerMachine}
					weight={weightReadout}
					waterSetting={runnerWaterSetting}
					onBrewDose={(id, g, keep) => void setBrewDose(id, g, keep)}
					onEditor={() => void app?.recipeEditorOpened()}
					edits={cupEdits}
					backTo={doneBackTo}
					onSaveDone={(line) => void cupLineAction(line)}
					channels={channelReadouts}
					chart={shotOfRun ? chartPanel : recipePlan ? planPanel : undefined}
				>
					{#snippet ready()}{@render recipeReadyWide()}{/snippet}
					{#snippet last()}{@render recipeLastShot()}{/snippet}
				</RecipeRunner>
			{:else}
			<!-- Main grid: timer + targets | readouts + chart -->
			<div class="crema-dash-main">
				<div class="crema-dash-timercol">
					{#if ttrView}
						<TimeToReadyTimer view={ttrView} fromWallMs={ui.timeToReadyFromWallMs} tempUnit={prefs.tempUnit} />
					{:else}
						<ExtractionTimer
							seconds={steamClock ? modeElapsedSec : elapsedSec}
							step={steamClock ? 'Steaming' : phaseLabel}
						/>
					{/if}
					<div class="crema-dash-targets">
						<!-- Stop-conditions (Yield / Volume / Time) — renders nothing when none apply.
						     They end a shot, never a steam, hot water or flush, whose water would
						     count toward the shot's volume here. -->
						{#if modeState === 'idle'}
							<MaxStopConditionsCard rows={stopConditionRows} none={noStopCondition} />
						{/if}
						<!-- Brew ratio — live during a shot, then the last shot's, vs target. -->
						<div class="crema-target">
							<div class="t-eyebrow">Ratio</div>
							<div class="crema-target-val">
								<span>{formatRatio(p.dose, shotWeight)}</span>
								<span class="crema-target-unit"> · target {ratio}</span>
							</div>
							{#if recipeShot}{@render shotLocked()}{/if}
						</div>
						<!-- Phase + Last-shot only fit the left column when the Quick Sheet is
						     closed; the open sheet would overlap them. The Phase card flex-grows
						     to fill the column's remaining height. -->
						{#if recipeShot}
							<RecipeShotSteps view={recipeSteps} />
						{:else if !quickSheetOpen}
							{#if steamRun}
								<SteamRunCard
									run={steamRun}
									elapsedSec={modeElapsedSec}
									unit={prefs.weightUnit}
									onSooner={steam.stopSooner}
									onStop={cancelMode}
								/>
							{:else if steamRest}
								{@render steamRestCard()}
							{:else if modeState !== 'idle'}
								<ModeCard
									label={modeCardView.label}
									icon={modeCardView.icon}
									color={modeCardView.color}
									elapsedSec={modeElapsedSec}
									targetSec={modeTargetSec}
									pct={pour ? pour.pct : modeProgressPct}
									{pour}
									targetValue={modeCardView.target.value}
									targetUnit={modeCardView.target.unit}
								/>
							{:else}
								<PhaseIndicatorCard
									running={ui.shotInProgress}
									seconds={elapsedSec}
									frame={ui.shotFrame}
									segments={activeProfile?.segments}
									steps={ui.shotSteps}
								/>
							{/if}
							<!-- The status card takes the Last shot / Dial-in slot while it
							     shows; dismissing it brings that card back. -->
							{@render cupLines()}
							<!-- The screensaver folder waits for a click (SS3, #841). -->
							{#if saverPhotos}<SaverAllowChip />{/if}
							{#if showStatusCard && brewStatus}
								<BrewStatusCard {...brewStatus} />
							{:else if showLastShot && lastShot}
								<LastShotCard shot={lastShot} dose={p.dose} stopReason={ui.lastStopReason} />
							{:else if showDialIn && lastBeanShot}
								<DialInCard
									shot={lastBeanShot}
									onStart={(s) => void applyDialIn(s)}
									onOpen={(s) => void goto(resolve(`history?shot=${encodeURIComponent(s.id)}`))}
								/>
							{/if}
						{/if}
					</div>
				</div>
				<div class="crema-dash-chartcol">
					{@render channelReadouts()}
					{@render chartPanel()}
				</div>
			</div>
			{/if}

			<!-- Foot: meta cluster on the left, service-mode chips in the middle,
			     big Start / Stop button on the right. Stays visible even with
			     the Quick Sheet open — the docked sheet sits just above it
			     (`bottom: 96px`).
			     The chips share the foot with Start because they're all
			     primary "what do I want the DE1 to do?" controls; espresso
			     just gets the prominent copper pill. A subtle vertical hairline
			     separates the chip cluster from Start so they don't read as
			     one row of buttons. -->
			<!-- `keepToastsAbove`: the toast stack sits above this band, so a
			     pinned toast never covers Start / Flush (final review 07 N1). -->
			<div class="crema-dash-foot is-split" {@attach keepToastsAbove}>
				<div class="crema-foot-meta">
					<!-- Sleep / wake the DE1 — rendered inline as the leftmost
					     foot-meta item. Moved here from the layout's fixed
					     top-right corner, which was overlapping the
					     profile-switcher dropdown in the dashboard header. -->
					<PowerButton app={app} />
					<!-- Machine: the formatted "State / Substate" string from the
					     last `MachineStateChanged` event (e.g. "Sleep / Ready",
					     "Espresso / Pouring", "Idle / HeatWaterTank"). `—` until
					     the first notification arrives. -->
					<span class="t-eyebrow">Machine</span>
					<span>{ui.machineState ?? '—'}</span>
					<span class="crema-foot-divider"></span>
					<span class="t-eyebrow">Scale</span>
					<span>{scaleConnected ? scaleName : '—'}</span>
					<span class="crema-foot-divider"></span>
					<!-- Coffee / water-tank temperatures: the in-card COFFEE
					     readout above the chart already covers the group-head
					     thermocouple; the footer's job is the *other* live
					     references — steam-heater temperature and water-tank
					     volume — so the user has them at a glance without
					     duplicating the card. -->
					<span class="t-eyebrow">Steam</span><span
						>{steamTempM.value}{steamTempM.unit ? ` ${steamTempM.unit}` : ''}</span
					>
					<!-- Water tank: real `WaterLevel` telemetry, the tank depth
					     (core already added the 5 mm sensor offset) converted to a tank volume in ml (see `waterTankMl`), then
					     to the Settings volume unit (D1). A "refill soon" cue (E2)
					     shows when the level nears the DE1's refill threshold. -->
					<span class="t-eyebrow">Tank</span>
					<span style:color={refillSoon ? 'var(--warning)' : undefined}>
						{tankText}{#if refillSoon}
							· refill soon{/if}
					</span>
					<!-- Announce the threshold crossing once (cohort review 07 #16):
					     the region is empty until the tank runs low. -->
					<span class="sr-only" role="status">{refillSoon ? 'Water tank low, refill soon' : ''}</span>
				</div>
				<!-- Right cluster: three service-mode chips + a subtle vertical
				     hairline + the big Start button. Wrapped in one element so
				     the foot's `1fr auto` grid keeps a single right column
				     (without this wrapper the extra children wrap to a new row
				     above Start). Chip labels are single-line per the design;
				     active state still shows the inline ✕ cancel. -->
				<div class={['crema-foot-actions', { 'is-manual': manual }]}>
					<div class="mc-foot-chips">
						{@render modeChips()}
					</div>
					<span class="mc-foot-rule" aria-hidden="true"></span>
					{#if manual}{@render manualStartButton()}{:else}{@render shotButton()}{/if}
				</div>
			</div>

			<!-- Docked Quick Sheet, variant G -->
			<QuickSheet
				params={params}
				pinnedProfiles={pinnedProfiles}
				selectedProfileId={profileStore.activeId}
				pinnedBeans={pinnedBeans}
				roasters={beanLibrary.roasters}
				activeBeanId={beanLibrary.activeBeanId}
				open={quickSheetOpen && quickOffered}
				onSelectFavorite={selectFavorite}
				profileLock={pickLock?.note ?? null}
				onSelectBean={selectBean}
				onClose={() => quickSheetOpen = false}
				onToggleAutoTare={toggleAutoTare}
				onToggleStopOnWeight={toggleStopOnWeight}
				yieldTargetOn={yieldTargetOn}
				onToggleYieldTarget={onToggleYieldTarget}
				onSave={() => void runSave()}
				saveEnabled={quickSave.enabled}
				saveIncludesGrind={quickSave.includesGrind}
				saveLabel={quickSave.label}
				grindInfo={grindInfo}
				{doseInfo}
				{onDoseAction}
				onSaveAsNew={quickSave.offersSaveAsNew ? () => void runSave('new') : undefined}
				onSaveToProfile={quickSave.offersSaveToProfile ? () => void runSave('profile') : undefined}
				onToggleSteamEco={toggleSteamEco}
				steamCup={quickRecipe ? milkCup : steamCup}
				recipe={quickRecipe}
			/>
		</div>
	{/if}
</div>

{#if docEditing}
	{#key docEditing.id}
		<RecipeDocEditor doc={docEditing} isNew={false} onClose={() => (docEditing = null)} />
	{/key}
{/if}

{#if recipeEditing}
	<RecipeEditor
		recipe={recipeEditing}
		heading={recipeEditingNew ? 'New recipe' : 'Edit recipe'}
		reseedOnMethodChange={recipeEditingNew}
		onSave={saveRecipe}
		onClose={() => {
			recipeEditing = null;
			recipeEditingNew = false;
		}}
	/>
{/if}

<style>
	.crema-dose-line {
		margin: 8px 0 0;
		font: 13px/1.45 var(--font-sans);
		color: var(--fg-3);
	}
	.cup-chip-row {
		padding: 12px 28px 0;
	}
	.crema-recipes-off {
		margin: 12px 28px 0;
		color: var(--fg-2);
		font-size: 14px;
	}
	.crema-recipes-off.is-phone {
		margin: 0 0 10px;
	}
	/* The phone screen (Android `PhoneBrewScreen`): the strip on top, the foot
	   pinned above the tab bar, and the cards scroll between them. */
	/* The weight tile's "weighed" tag (#666): a dose the dose scale held steady. */
	.dose-weighed-tag {
		padding: 1px 6px;
		border-radius: 999px;
		background: rgba(var(--copper-rgb), 0.16);
		color: var(--fg-accent);
		font-size: 10px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
	}
	.pbrew {
		flex: 1 1 auto;
		display: flex;
		flex-direction: column;
		gap: 9px;
		min-height: 0;
		padding: 2px 16px 10px;
	}
	.pbrew-body {
		flex: 1 1 auto;
		display: flex;
		flex-direction: column;
		gap: 10px;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		margin: 0 -16px;
		padding: 0 16px;
	}
	.pbrew-body > :global(*) {
		flex: none;
	}
	.pbrew-chips {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 10px;
	}
	/* −5 s beside a recipe's Stop, which keeps the larger share. */
	.foot-main {
		display: flex;
		align-items: stretch;
		gap: 8px;
		min-width: 0;
	}
	.foot-main > .sm-btn {
		flex: 1 1 0;
	}
	.foot-main > .crema-bigbtn {
		flex: 2 1 0;
		min-width: 0;
	}
	.crema-chart.is-plan {
		display: block;
		cursor: default;
	}
	.pbrew-foot {
		flex: none;
		display: flex;
		flex-direction: column;
		gap: 9px;
	}
	.pbrew-modes {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 8px;
	}
	/* The running chart takes what the cards leave, at a size it can be read at. */
	.pbrew-body > .crema-chart {
		flex: 1 0 120px;
		min-height: 120px;
		overflow: hidden;
		padding: 8px 8px 2px 2px;
	}
	/* Clear of the right axis' labels. */
	.pbrew-body .crema-chart-expand {
		top: 0;
		right: 30px;
		width: 44px;
		height: 44px;
		border: 0;
		background: transparent;
	}

	/* The pinned moment renders as a vertical line on the chart itself
	   (drawn by LiveChart's marker plugin); no chrome on the wrapper. */
	.crema-chart {
		position: relative;
		display: flex;
		flex-direction: column;
		cursor: crosshair;
	}
	.crema-chart-plot {
		flex: 1;
		min-height: 0;
	}
	/* Clear of the enlarge button. */
	.crema-chart-behind {
		flex: none;
		padding: 0 32px 6px 4px;
	}
	.pbrew-body .crema-chart-behind {
		padding: 0 72px 6px 8px;
	}
	/* Tap-to-enlarge affordance (issue #11) — corner button over the chart. */
	.crema-chart-expand {
		position: absolute;
		top: 6px;
		right: 6px;
		z-index: 2;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 28px;
		height: 28px;
		border: 1px solid var(--hairline, rgba(128, 128, 128, 0.25));
		border-radius: 8px;
		background: var(--bg-surface, rgba(20, 20, 20, 0.66));
		color: var(--text-muted, rgba(160, 160, 160, 0.95));
		cursor: pointer;
		opacity: 0.65;
		transition: opacity 120ms ease;
	}
	.crema-chart-expand:hover {
		opacity: 1;
	}
/* Coffee-button sync state — visually mirrors the profile-sync chip
	   in the header (subtle copper hue, spinning icon) so the same
	   sync event reads identically wherever it appears. The button
	   keeps its copper hue to remain "the shot control"; only the
	   inner content swaps. */
	:global(.crema-bigbtn.is-syncing) {
		background: var(--copper-500);
		box-shadow: 0 8px 24px rgba(var(--copper-rgb), 0.22);
	}
	:global(.crema-bigbtn-spinner) {
		animation: bigbtn-spin 1.2s linear infinite;
		font-size: 18px;
	}
	@keyframes bigbtn-spin {
		from {
			transform: rotate(0deg);
		}
		to {
			transform: rotate(360deg);
		}
	}
</style>
