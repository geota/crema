<script lang="ts" module>
	/** Set once the chart's "Tap to expand" hint has shown this session. */
	let expandHintShown = false;
</script>

<script lang="ts">
	import { uploadMenuEntry, viewableTargets, type UploadTarget } from '#lib/history/upload-targets.js';
	import Icon from '#lib/icons/Icon.svelte';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import DropIcon from 'phosphor-svelte/lib/DropIcon';
	import GaugeIcon from 'phosphor-svelte/lib/GaugeIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import ScalesIcon from 'phosphor-svelte/lib/ScalesIcon';
	import ThermometerIcon from 'phosphor-svelte/lib/ThermometerIcon';
	/**
	 * `ShotDetail` — the History page's right pane, ported from `ShotDetail` in
	 * `history-page.jsx`. Header, the stored-curve chart, a metric strip and an
	 * editable tasting-notes / star-rating block.
	 *
	 * The curve chart is the **real** stored telemetry, redrawn by
	 * {@link StaticShotChart}. Tasting notes and the star rating are editable
	 * and persisted to the `lib/history` store. Save-as-profile is a stub
	 * (`// TODO`).
	 */
	import type { AnyShot, ManualBrewPatch, StoredShot } from '#lib/history/index.js';
	import {
		brewSampleCountOf,
		getHistoryStore,
		hasSamples,
		isShotRow,
		sampleCountOf,
		ratioLabel,
		shotFilename,
		exportStoredShotAsV2Json,
		peaksOf,
		pourAveragesOf,
		shotStamp,
		yieldOf,
		estimatedYieldOf,
		flowMultiplierLine,
		flatSamplesOf,
		effectiveGrindSetting,
		grindLabel,
		grinderObservationText,
		isBrewLog,
		isManualLog,
		brewDateError,
		fromLocalInput,
		toLocalInput,
		methodOf,
	} from '#lib/history/index.js';
	import { LatestShotLoader } from '#lib/history/shot-loader.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import MethodMark from '#lib/components/brewlog/MethodMark.svelte';
	import BrewSessionChart from './BrewSessionChart.svelte';
	import { loadCore, type ShotQualityReport } from '#lib/core/index.js';
	import { getCaptureStore, captureJsonl } from '#lib/capture/index.js';
	import { daysOffRoast, roastBand, roastFreshness, freshnessColor, type Bean, type Roaster } from '#lib/bean/index.js';
	import { getSettingsStore, convertWeight, convertTemp, convertPressure } from '#lib/settings/index.js';
	import { getProfileStore } from '#lib/profiles/index.js';
	import { onSyncConfigChange, readSyncConfig } from '#lib/visualizer/index.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { downloadBlob } from '#lib/utils/download.js';
	import { getBeanStore } from '#lib/bean/index.js';
	import {
		formatGrind,
		grindInputMode,
		grindNumber,
		grindStartFromBlank,
		grindText,
		hasVariableSpeed,
		sameGrind,
		shotGrindScale
	} from '#lib/bean/grinder.js';
	import { getHistoryContext } from '#lib/state/index.js';
	import TagInput from '#lib/components/profiles/TagInput.svelte';
	import SplitButton from '#lib/components/shared/SplitButton.svelte';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import InspectableShotChart from './InspectableShotChart.svelte';
	import { CHANNEL_META, drawnChannels, type ChartChannel } from '#lib/history/chart-readout.js';
	import ChartModal from '#lib/components/shared/ChartModal.svelte';
	import BeanPicker from './BeanPicker.svelte';
	import HeaderBlock from '#lib/components/brew/HeaderBlock.svelte';
	import QuickStepper from '#lib/components/brew/QuickStepper.svelte';
	import { doseProvenanceLine, editedShotDose } from '#lib/history/dose-edit.js';
	import { guardUnsavedChanges } from '#lib/beans/unsaved-guard.js';
	import { quickControlBounds } from '#lib/core/bounds.js';
	import { requestDialIn } from '#lib/components/brew/dial-in.svelte.js';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { untrack } from 'svelte';
	import { fade } from 'svelte/transition';
	import type { Attachment } from 'svelte/attachments';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import PhoneOverflowSheet, { type OverflowItem } from '#lib/shell/PhoneOverflowSheet.svelte';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import ArrowSquareOutIcon from 'phosphor-svelte/lib/ArrowSquareOutIcon';
	import ArrowsOutIcon from 'phosphor-svelte/lib/ArrowsOutIcon';
	import CaretDownIcon from 'phosphor-svelte/lib/CaretDownIcon';
	import CheckCircleIcon from 'phosphor-svelte/lib/CheckCircleIcon';
	import CloudArrowUpIcon from 'phosphor-svelte/lib/CloudArrowUpIcon';
	import CloudSlashIcon from 'phosphor-svelte/lib/CloudSlashIcon';
	import CoffeeIcon from 'phosphor-svelte/lib/CoffeeIcon';
	import DownloadSimpleIcon from 'phosphor-svelte/lib/DownloadSimpleIcon';
	import FileCodeIcon from 'phosphor-svelte/lib/FileCodeIcon';
	import ShareNetworkIcon from 'phosphor-svelte/lib/ShareNetworkIcon';
	import TrashIcon from 'phosphor-svelte/lib/TrashIcon';
	import PushPinIcon from 'phosphor-svelte/lib/PushPinIcon';
	import { loadProfile } from '#lib/brew/load-verdict.js';
	import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
	import { FlowCalMachine } from '#lib/core/crema-core.js';


	let {
		shot: shotProp,
		onNotesChange,
		onNextPlanChange,
		onRatingChange,
		onPrivacyChange,
		onGrinderModelChange,
		onPersonChange,
		baristaSuggestions = [],
		drinkerSuggestions = [],
		onTagsChange,
		onGrindChange,
		onGrindRpmChange,
		onBeanChange,
		onDelete,
		canDeleteRemote = false,
		uploadTargets = [],
		onUpload = null,
		onLogAgain = null,
		onManualBrewEdit = null,
		onShotDoseEdit = null,
		onUnsavedChange = null,
		onPinnedChange = null,
		phoneMenuOpen = $bindable(false),
		loadShot = (id: string) => getHistoryStore().loadShot(id)
	}: {
		/**
		 * The selected history row (a whole shot also works). See {@link shot}
		 * for why it isn't read directly. A row carries no samples (#310
		 * P4w): the detail loads the whole shot to draw it.
		 */
		shot: AnyShot | null;
		/** Load the whole shot; the history's `loadShot` by default. */
		loadShot?: (id: string) => Promise<StoredShot | undefined>;
		/** Persist edited tasting notes. */
		onNotesChange: (id: string, notes: string) => void;
		/** Persist the edited forward-looking "next time" plan. */
		onNextPlanChange: (id: string, nextPlan: string) => void;
		/** Persist an edited star rating. */
		onRatingChange: (id: string, rating: number) => void;
		/**
		 * Persist a per-shot Visualizer privacy override; `null` reverts to
		 * the `Settings.visualizerPrivacy` default.
		 */
		onPrivacyChange: (id: string, privacy: 'public' | 'unlisted' | 'private' | null) => void;
		/**
		 * Persist an edited grinder name. `null` clears it (the shot then has
		 * no grinder), a string sets it.
		 */
		onGrinderModelChange: (id: string, grinderModel: string | null) => void;
		/**
		 * Persist who made (`barista`) or drank (`drinker`) the shot. `null`
		 * clears it.
		 */
		onPersonChange: (id: string, field: 'barista' | 'drinker', name: string | null) => void;
		/** Barista names used before, most recent first. */
		baristaSuggestions?: readonly string[];
		/** Drinker names used before, most recent first. */
		drinkerSuggestions?: readonly string[];
		/** Persist edited shot-level tags. */
		onTagsChange: (id: string, tags: string[]) => void;
		/**
		 * Persist the grind THIS shot was pulled at (issue #16) — the
		 * detail's grind stepper. Writes the per-shot value; display and
		 * the Visualizer wire fall back to the bean snapshot when unset.
		 */
		onGrindChange: (id: string, grinderSetting: string | null) => void;
		/**
		 * Persist the shot's grinding speed (rpm; `null` clears it) — the RPM
		 * field for a variable-speed grinder (spec grinder-ble §4.2). Optional:
		 * without it the field is read-only.
		 */
		onGrindRpmChange?: (id: string, grindRpm: number | null) => void;
		/**
		 * Retroactively (re)bind the shot to a live bean — caller wraps
		 * `HistoryStore.setBeanFromLive` so the shared `snapshotFromBean`
		 * helper handles the live → snapshot mapping. Passing `null`
		 * clears the binding (shot becomes bean-less).
		 */
		onBeanChange: (id: string, bean: Bean | null, roaster: Roaster | null) => void;
		/**
		 * Delete this shot. `remote: false` removes it from the local
		 * history only; `remote: true` also pushes a DELETE to Visualizer.
		 * Optional — the delete control is hidden when not supplied.
		 */
		onDelete?: (id: string, opts: { remote: boolean }) => void;
		/**
		 * Whether the "delete on Visualizer too" option is available — the
		 * shot is uploaded (`visualizerId` set) and Visualizer push is on.
		 * Gates the menu item; the local delete is always available.
		 */
		canDeleteRemote?: boolean;
		/**
		 * The cloud destinations (Visualizer, Decent account) with their
		 * enabled / uploaded state for this shot. Folded into ONE "Upload"
		 * menu row by `uploadMenuEntry` plus a "View on X" per destination
		 * that holds the shot — adding a destination never adds a row.
		 */
		uploadTargets?: readonly UploadTarget[];
		/**
		 * Push this shot to the given destinations — the manual per-shot
		 * upload (issue #44 follow-up). For a destination that already has
		 * the shot this is a RE-upload (Visualizer de-dupes by telemetry
		 * SHA; Decent replaces its copy). `null` = nothing to upload with.
		 */
		onUpload?: ((id: string, targets: UploadTarget[]) => void) | null;
		/**
		 * Re-open the Log-brew form seeded from this brew, dated now —
		 * the Brew Log's sibling of "Start from this shot" (issue #10).
		 * Only rendered for brew rows.
		 */
		onLogAgain?: ((id: string) => void) | null;
		/**
		 * Pin or unpin the shot (#311): a pinned shot keeps its raw capture past
		 * the limit and is exempt from cleanup.
		 */
		onPinnedChange?: ((id: string, pinned: boolean) => void) | null;
		/**
		 * Persist an edited user-entered fact of a MANUAL brew row
		 * (dose / water / temp / time). The caller re-settles bean
		 * inventory on dose changes. `null` (or a non-manual row)
		 * renders the facts read-only.
		 */
		onManualBrewEdit?: ((id: string, patch: ManualBrewPatch) => void) | null;
		/**
		 * A machine shot's dose Save (#666, X43): the stepper holds the new
		 * dose here until Save, which calls this once; the page saves it
		 * through the core's `edit_shot_dose` (the source becomes typed, the
		 * weighed capture stays) and re-settles the bag. `null` keeps it
		 * read-only.
		 */
		onShotDoseEdit?: ((id: string, doseG: number) => void) | null;
		/**
		 * Told whether the detail holds unsaved edits (the stepped dose), so
		 * the page asks "Discard unsaved changes?" before showing another
		 * shot. Told `false` when the detail goes.
		 */
		onUnsavedChange?: ((unsaved: boolean) => void) | null;
		/** The phone arrangement's ⋮ sheet. The top bar's button opens it. */
		phoneMenuOpen?: boolean;
	} = $props();

	/**
	 * The shot this instance is for, fixed at mount. The parent keys the detail
	 * on the shot, but a focused field commits as it leaves the page, after
	 * the parent's selection has moved on or gone: Back, a filter change, a
	 * rotation. So every edit below reports this id, and {@link shot} stays on
	 * this shot's last known record rather than following the prop to another.
	 */
	const shotId = untrack(() => (shotProp as AnyShot).id);
	let lastShot = untrack(() => shotProp as AnyShot);
	const shot = $derived.by(() => {
		if (shotProp?.id === shotId) lastShot = shotProp;
		return lastShot;
	});

	// ── The whole shot (#310 P4w) ────────────────────────────────────────
	/**
	 * The row has no samples, profile or brew series: the detail loads them,
	 * and again when the row's summary changes (a backfill gave it a curve).
	 * Only the latest load's answer lands, so a slow read never puts another
	 * shot's curve here. Until it lands the chart shows that it's loading;
	 * nothing reads the row as a shot with no telemetry.
	 */
	const loader = new LatestShotLoader((id) => loadShot(id));
	let loadedWhole = $state.raw<StoredShot | null>(null);
	let loadFailed = $state(false);
	$effect(() => {
		const row = shot;
		if (!isShotRow(row)) return;
		void row.summary;
		loadFailed = false;
		void loader.request(row.id).then((r) => {
			if (r.kind === 'stale') return;
			if (r.kind === 'failed') loadFailed = true;
			else loadedWhole = r.shot ?? null;
		});
		return () => loader.cancel();
	});
	/** The shot whole: the row's fields as they are now, with the loaded heavy parts. */
	const full = $derived.by<StoredShot | null>(() => {
		if (!isShotRow(shot)) return shot;
		const w = loadedWhole;
		if (!w || w.id !== shot.id) return null;
		const { summary: _s, ...fields } = shot;
		return {
			...fields,
			profile: w.profile ?? null,
			record: { duration: shot.record.duration, samples: w.record.samples },
			...(w.brewSeries ? { brewSeries: w.brewSeries } : {})
		};
	});
	/** The curve is on its way, or couldn't be read. */
	const curveWaiting = $derived(full === null);

	const pinned = $derived(shot.pinned === true);
	const pinItem = $derived<OverflowItem[]>(
		onPinnedChange
			? [
					{
						id: 'pin',
						icon: PushPinIcon,
						label: pinned ? 'Unpin' : 'Pin',
						sub: pinned
							? 'Its raw capture then counts toward the limit again.'
							: 'Keeps its raw capture past the limit, and spares it from cleanup.',
						onclick: () => onPinnedChange?.(shotId, !pinned)
					}
				]
			: []
	);

	const uploadEntry = $derived(uploadMenuEntry(uploadTargets, { replay: shot.replay === true }));
	const viewRows = $derived(viewableTargets(uploadTargets));
	const shareableCount = $derived(viewRows.filter((t) => t.shareable).length);

	// ── Brew Log rows (issue #10) ────────────────────────────────────────
	/** The row's brew method — `null` for machine espresso. */
	const method = $derived(methodOf(shot));
	/**
	 * Any Brew Log row (manual log OR guided session) — `isBrewLog`, the one
	 * gate that also keeps the upload menu / Share / View rows away (brews
	 * are local-only).
	 */
	const isBrew = $derived(isBrewLog(shot));
	/** Manually logged: user-entered facts stay editable. */
	const manual = $derived(isManualLog(shot));
	const factsEditable = $derived(manual && onManualBrewEdit != null);
	/** Why the date just entered was refused; the field keeps it to correct. */
	let dateError = $state<string | null>(null);
	function commitDate(value: string): void {
		const at = fromLocalInput(value, shot.completedAt);
		dateError = brewDateError(at, Date.now());
		if (dateError || value === toLocalInput(shot.completedAt)) return;
		onManualBrewEdit?.(shotId, { completedAt: at });
	}

	/** "0:27" / "3:05" — one duration format for shots and pourovers. */
	function fmtDuration(ms: number): string {
		const total = Math.round(ms / 1000);
		if (total < 90) return `${total} s`;
		return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
	}

	/** The read-only "Water"/"Yield" tile value for a brew row. */
	const brewOutValue = $derived.by(() => {
		const v = method === 'espresso' ? shot.metadata.yieldOut : shot.metadata.waterG;
		return v != null && v > 0 ? String(Math.round(v)) : '—';
	});

	/** Whether the notes block is in edit mode. */
	let editing = $state(false);
	/** Tap-to-enlarge: the shot chart in a full-viewport modal (issue #11). */
	let chartExpanded = $state(false);
	/** The draft notes text while editing. */
	let draft = $state('');
	/** Whether the bean-picker modal is open. */
	let pickerOpen = $state(false);

	const library = getBeanStore();

	/**
	 * Tag suggestions for the inline TagInput — every other shot's
	 * tag, plus every live bean's tag. Mirrors how `/profiles` and
	 * `/beans` populate the same input (library-wide suggestions
	 * minus the current entity's own tags, dedup'd).
	 */
	const tagSuggestions = $derived.by(() => {
		const set = new Set<string>();
		// `library.beans` is the in-memory live list — reading it for a
		// suggestion list is safe (no persistence side effect, no
		// snapshot rewrite).
		for (const b of library.beans) for (const t of b.tags ?? []) set.add(t);
		return [...set].sort();
	});

	const history = getHistoryContext();
	const view = $derived(history.viewFor(shot));
	/** The currently-bound live bean (if any), for the roaster name etc. */
	const boundLiveBean = $derived(view.liveBean);
	const boundRoasterName = $derived.by(() => {
		// Snapshot roaster wins (history is content-snapshot-authoritative);
		// fall back to the live row's roaster only when the snapshot string
		// is empty (typical for shots imported with the legacy "roaster · type"
		// label split, which sometimes left roaster blank).
		const fromSnap = shot.bean?.roasterName?.trim();
		if (fromSnap) return fromSnap;
		const liveRoasterId = boundLiveBean?.roasterId ?? null;
		if (!liveRoasterId) return null;
		return library.getRoaster(liveRoasterId)?.name.trim() ?? null;
	});

	/** Date + time caption, e.g. `May 18 · 14:36`. */
	const stamp = $derived(shotStamp(shot.completedAt));

	/** Derived peaks — `peakWeight` / `finalWeight` / `peakPressure` / `peakTemp`. */
	const peaks = $derived(peaksOf(shot));
	/** Flat chart-friendly samples, from the whole shot once loaded. */
	const flatSeries = $derived(full ? flatSamplesOf(full) : []);
	/** The phone legend's labels, Android's `PhoneShotDetail` copy. */
	const PHONE_LEGEND: Readonly<Record<ChartChannel, string>> = {
		pressure: 'Press',
		flow: 'Flow',
		temp: 'Temp',
		weight: 'Weight',
		scaleFlow: 'Scale flow',
		water: 'Water',
		resistance: 'Resistance'
	};
	/** Settled yield, grams — recorded `yieldOut` (post-drip) else peak (#64). */
	const yieldOut = $derived(yieldOf(shot, peaks));

	// ── Shot quality ─────────────────────────────────────────────────────
	/**
	 * The core's shot-quality report — the Decenza-port analysis
	 * (`analyzeShotQuality`) run over the stored curves. `null` while the
	 * analysis is in flight, when the shot is too short to analyze
	 * (the core returns `null` under 10 samples), or when
	 * the core rejects the input; the quality card simply doesn't render
	 * in any of those cases. Recomputed on every shot view — nothing is
	 * persisted. Same stale-resolve guard discipline as `hasCapture`.
	 */
	let quality = $state.raw<ShotQualityReport | null>(null);
	$effect(() => {
		const id = shot.id;
		const whole = full;
		quality = null;
		// Over the whole shot only: a row has no samples to analyse.
		if (!whole) return;
		void loadCore()
			.then((core) => core.analyzeStoredShotQuality(whole))
			.then((report) => {
				// Guard against a stale resolve landing after the shot changed.
				if (shot.id === id) quality = report;
			})
			.catch(() => {
				if (shot.id === id) quality = null;
			});
	});
	/**
	 * Badge chips projected from the report's four booleans; when none
	 * fire, one green all-clear chip stands in.
	 */
	const qualityChips = $derived.by(() => {
		if (!quality) return [];
		const chips: { label: string; tone: 'danger' | 'warning' | 'success' }[] = [];
		if (quality.badges.channeling) chips.push({ label: 'Channeling', tone: 'danger' });
		if (quality.badges.grindIssue) chips.push({ label: 'Grind issue', tone: 'warning' });
		if (quality.badges.pourTruncated) chips.push({ label: 'Puck failed', tone: 'danger' });
		if (quality.badges.skipFirstFrame)
			chips.push({ label: 'First step skipped', tone: 'danger' });
		if (chips.length === 0) chips.push({ label: 'Clean extraction', tone: 'success' });
		return chips;
	});
	/** The emphasized verdict line — the report's last word on the shot. */
	const qualityVerdict = $derived(
		quality?.lines.find((l) => l.lineType === 'verdict') ?? null
	);
	/** Every non-verdict prose line, rendered with a severity dot. */
	const qualityLines = $derived(quality?.lines.filter((l) => l.lineType !== 'verdict') ?? []);
	/** Severity dot color per line type; `observation` stays neutral. */
	function qualityDotColor(lineType: string): string {
		switch (lineType) {
			case 'good':
				return 'var(--success)';
			case 'caution':
				return 'var(--warning)';
			case 'warning':
				return 'var(--danger)';
			default:
				return 'rgba(var(--tint-rgb), 0.35)';
		}
	}

	// Unit-aware metric readouts — driven by the Settings unit prefs (D1).
	const settings = getSettingsStore();
	/** The solid lines this shot draws; the legends and the readout follow it. */
	const chartChannels = $derived(
		drawnChannels(flatSeries, { showResistance: settings.current.showResistance })
	);
	// Default upload privacy now lives in the Visualizer sync-config; mirror it
	// reactively so the "Default · …" chip tracks a Settings → Sharing change.
	let defaultPrivacy = $state(readSyncConfig().privacy);
	$effect(() => onSyncConfigChange((c) => (defaultPrivacy = c.privacy)));
	/** Yield in the chosen weight unit. */
	const yieldM = $derived(convertWeight(yieldOut, settings.current.weightUnit));
	/** No scale weighed it: the flow estimate, marked as one, never the yield. */
	const estimateM = $derived.by(() => {
		const est = estimatedYieldOf(shot, peaks);
		return est == null ? null : convertWeight(est, settings.current.weightUnit);
	});
	/** Peak weight in the chosen weight unit. */
	const peakWeightM = $derived(convertWeight(peaks.peakWeight, settings.current.weightUnit));

	// ── The dose and where it came from (#666) ─────────────────────────
	/** The dose stepper is open. */
	let editingDose = $state(false);
	/**
	 * The stepped dose, held until Save (X43): nothing is written, re-settled
	 * or synced while stepping. `null` until the first step.
	 */
	let pendingDose = $state<number | null>(null);
	/** The shot has an unsaved dose: stepped away from the saved one. */
	const doseUnsaved = $derived(pendingDose !== null && pendingDose !== (shot.metadata.dose ?? null));
	/**
	 * "18.1 g · weighed on Lunar", "18.4 g · typed (weighed 18.1 g)", or null
	 * with no dose. An unsaved dose reads as the core's edit would save it.
	 */
	const doseLine = $derived(
		doseProvenanceLine(
			doseUnsaved && pendingDose !== null
				? { ...shot.metadata, ...editedShotDose(shot, pendingDose) }
				: shot.metadata,
			settings.current.weightUnit
		)
	);
	const doseBounds = quickControlBounds().doseG;
	/** Leave the dose as saved and close the stepper. */
	function discardDose(): void {
		pendingDose = null;
		editingDose = false;
	}
	/** Save the stepped dose: one call, and only when it changed. */
	function saveDose(): void {
		if (doseUnsaved && pendingDose !== null) onShotDoseEdit?.(shotId, pendingDose);
		discardDose();
	}
	// Leaving with an unsaved dose asks first, as the editors do: Back, a tab,
	// a link (the page asks before showing another shot).
	guardUnsavedChanges(() => doseUnsaved, discardDose);
	$effect(() => {
		onUnsavedChange?.(doseUnsaved);
	});
	$effect(() => () => onUnsavedChange?.(false));
	/** Peak pressure in the chosen pressure unit. */
	const peakPressureM = $derived(convertPressure(peaks.peakPressure, settings.current.pressureUnit));
	/** Peak temperature in the chosen temperature unit. */
	const peakTempM = $derived(convertTemp(peaks.peakTemp, settings.current.tempUnit));
	/**
	 * The pour's averages (#299), first flow to last, as one line in the
	 * chosen units — or null with no pour in the samples, so nothing shows.
	 */
	/** The flow multiplier the shot ran with (#673), on shots that recorded it. */
	const flowLine = $derived(full ? flowMultiplierLine(full) : null);
	const flowCal = getFlowCalStore();
	/** " · learned from 12 weighed shots" when a learned retention made the
	 *  estimate (#675), from the core. */
	let estimateSuffix = $state('');
	$effect(() => {
		const n = full?.estimateModelShots ?? shot.estimateModelShots ?? null;
		let live = true;
		estimateSuffix = '';
		if (n != null) void flowCal.estimateSuffix(n).then((s) => live && (estimateSuffix = s));
		return () => {
			live = false;
		};
	});
	/** The shot's profile, when flow calibration can open its sheet (#674). */
	const flowProfileId = $derived(
		flowCal.view?.machine === FlowCalMachine.Ready ? (full?.profileId ?? null) : null
	);
	/** What flow calibration made of this shot (§9.6.6), read once per shot. */
	let flowSuffix = $state('');
	$effect(() => {
		const id = full?.id;
		const profileId = full?.profileId ?? null;
		void flowCal.view;
		let live = true;
		flowSuffix = '';
		if (id) void flowCal.shotLine(id, profileId).then((s) => live && (flowSuffix = s));
		return () => {
			live = false;
		};
	});
	/** The flow line with what calibration made of the shot. */
	const flowLineFull = $derived(flowLine ? flowLine + flowSuffix : null);
	/** The suggestion card this shot carries (§9.6.6), if any. */
	const flowCard = $derived.by(() => {
		const id = full?.id;
		const p = id ? flowCal.view?.profiles.find((x) => x.cardShotId === id) : undefined;
		return p?.copy?.suggestionCard ? p : null;
	});
	const pourAverageLine = $derived.by(() => {
		if (!full) return null;
		const a = pourAveragesOf(full);
		if (a === null) return null;
		const p = convertPressure(a.pressure, settings.current.pressureUnit);
		const parts = [`${p.value} ${p.unit}`, `${a.flow.toFixed(1)} ml/s`];
		if (a.headTemp != null) {
			const t = convertTemp(a.headTemp, settings.current.tempUnit);
			parts.push(`${t.value}${t.unit}`);
		}
		return parts.join(' · ');
	});

	// ── Grinder model override (#81) ─────────────────────────────────────
	// The shot's grinder name; empty input clears it, and the upload then
	// sends no grinder (no settings fallback, REVIEW-FINAL S3).
	const detailUid = $props.id();
	const grinderInputId = `${detailUid}-grinder`;
	function commitGrinderModel(raw: string): void {
		const trimmed = raw.trim();
		const next = trimmed.length > 0 ? trimmed : null;
		// Only persist on real changes so a click-and-blur doesn't churn.
		if ((shot.grinderModel ?? null) === next) return;
		onGrinderModelChange(shotId, next);
	}

	// ── Barista / drinker (dye2 audit #1) ─────────────────────────────────
	// Free text with the names used before offered as suggestions. Blank
	// clears; only real changes persist, like the grinder model.
	function commitPerson(field: 'barista' | 'drinker', raw: string): void {
		const next = raw.trim() || null;
		if ((shot.metadata[field] ?? null) === next) return;
		onPersonChange(shotId, field, next);
	}

	// ── Header blocks (issue #16 round 4) — the Brew page's profile/bean
	// blocks over the shot's frozen snapshot, via the SAME shared
	// HeaderBlock component. The pull timestamp rides the profile block's
	// eyebrow row (the one deliberate difference from Brew), and the
	// freshness chip is STATIC: the bean's age at PULL time, derived from
	// the shot's own `completedAt` — a shot pulled at 7 days says 7d forever.
	const profileMetaLine = $derived.by(() => {
		if (isBrew) {
			const parts: string[] = [];
			if (shot.record.duration > 0) parts.push(fmtDuration(shot.record.duration));
			const water = shot.metadata.waterG;
			if (water != null && water > 0) parts.push(`${Math.round(water)} g water`);
			else if (yieldOut != null) parts.push(`${yieldM.value} ${yieldM.unit}`);
			parts.push(ratioLabel(shot));
			return parts.join(' · ');
		}
		const parts: string[] = [`${(shot.record.duration / 1000).toFixed(0)} s`];
		if (yieldOut != null) parts.push(`${yieldM.value} ${yieldM.unit}`, ratioLabel(shot));
		else if (estimateM) parts.push(`≈ ${estimateM.value} ${estimateM.unit} est.${estimateSuffix}`);
		return parts.join(' · ');
	});
	const beanTitle = $derived.by(() => {
		const bean = shot.bean;
		if (!bean) return 'No bean';
		const name = bean.name?.trim();
		const roasterName = bean.roasterName?.trim() || boundRoasterName || '';
		if (roasterName && name) return `${roasterName} · ${name}`;
		return name || roasterName || 'Bean';
	});
	/** Bean age at pull time — static; `null` without a roast date. */
	const daysAtPull = $derived(
		shot.bean ? daysOffRoast(shot.bean.roastedOn ?? null, shot.completedAt) : null
	);
	const freshAtPullLabel = $derived(daysAtPull != null ? `${daysAtPull}d off roast` : null);
	const freshAtPullColor = $derived.by(() => {
		if (daysAtPull == null) return 'rgba(var(--tint-rgb), 0.4)';
		return freshnessColor(
			roastFreshness(roastBand(shot.bean?.roastLevel ?? null) ?? 'medium', daysAtPull)
		);
	});
	/** Roast band · Grind N (the shot's) · grinder — the Brew prep line. */
	const beanPrepLine = $derived.by(() => {
		const parts: string[] = [];
		const band = roastBand(shot.bean?.roastLevel ?? null);
		if (band) parts.push(band[0].toUpperCase() + band.slice(1));
		const setting = effectiveGrindSetting(shot);
		if (setting) parts.push(`Grind ${setting}`);
		const grinder = shot.bean?.grinder?.trim();
		if (grinder) parts.push(grinder);
		return parts.join(' · ');
	});
	const beanTagsLine = $derived((shot.bean?.tags ?? []).filter((x) => x.trim()).join(' · '));

	// ── Grind stepper (issue #16) — edits the shot's own recorded grind.
	// On the shot's grinder's scale (#488): its number as the core reads it
	// ("4⅓" on a Fellow Ode), blank when it isn't one ("6 + a tooth" shows as
	// recorded), each step written as the core's grind text.
	const grindScale = $derived(shotGrindScale(shot, library.allGrinders));
	const grindRecorded = $derived(effectiveGrindSetting(shot));
	const grindValue = $derived(grindNumber(grindRecorded));
	const grindStart = $derived(grindStartFromBlank(grindScale));
	const grindFmt = (v: number): string => grindText(v, grindScale);
	function commitGrind(v: number): void {
		onGrindChange(shotId, grindText(v, grindScale));
	}

	// ── The connected grinder (spec grinder-ble §4.2, §7) ─────────────────
	/** What the grinder reported for this shot, and whether the grind was edited since. */
	const observed = $derived(
		grinderObservationText(shot, (g) => formatGrind(g, grindScale), sameGrind)
	);
	/** The shot's grinder, when it is one of the owned records. */
	const shotGrinder = $derived(shot.grinderId ? library.getGrinder(shot.grinderId) : null);
	/** The RPM field: a variable-speed grinder, or a shot that already has a speed. */
	const showRpm = $derived(shot.grindRpm != null || hasVariableSpeed(shotGrinder));
	const rpmInputId = `${detailUid}-rpm`;
	function commitRpm(raw: string): void {
		const t = raw.trim();
		const n = t === '' ? null : Math.round(Number(t));
		if (n !== null && (!Number.isFinite(n) || n <= 0)) return;
		if ((shot.grindRpm ?? null) === n) return;
		onGrindRpmChange?.(shotId, n);
	}

	/** Open the notes editor, seeding the draft from the current notes. */
	function startEdit(): void {
		draft = shot.metadata.notes ?? '';
		editing = true;
	}
	/** Save the draft notes and leave edit mode. */
	function saveNotes(): void {
		onNotesChange(shotId, draft);
		editing = false;
	}

	// ── "Next time" plan — same edit pattern as the notes block.
	/** Whether the plan block is in edit mode. */
	let planEditing = $state(false);
	/** The draft plan text while editing. */
	let planDraft = $state('');
	/** Open the plan editor, seeding the draft from the current plan. */
	function startPlanEdit(): void {
		planDraft = shot.metadata.nextPlan ?? '';
		planEditing = true;
	}
	/** Save the draft plan and leave edit mode. */
	function savePlan(): void {
		onNextPlanChange(shotId, planDraft);
		planEditing = false;
	}

	/** Current star rating (0..5); coerce undefined/null to 0. */
	const rating = $derived(shot.metadata.rating ?? 0);
	/** Set the star rating (clicking the same star again clears it). */
	function setStar(n: number): void {
		onRatingChange(shotId, rating === n ? 0 : n);
	}

	/**
	 * Whether a raw BLE capture exists for this shot in IndexedDB.
	 * `null` while the lookup is in flight (treat as "unknown — leave
	 * enabled"). Re-runs whenever `shot.id` changes — the parent keys
	 * `ShotDetail` on the shot, but the local capture cache should still
	 * stay correct if the props somehow swap without remount.
	 */
	let hasCapture = $state<boolean | null>(null);
	$effect(() => {
		const id = shot.id;
		hasCapture = null;
		void getCaptureStore()
			.has(id)
			.then((present) => {
				// Guard against a stale resolve landing after the shot changed.
				if (shot.id === id) hasCapture = present;
			})
			.catch(() => {
				if (shot.id === id) hasCapture = null;
			});
	});

	/**
	 * Download this shot in the community v2 `.shot.json` format —
	 * portable across reaprime / Visualizer / de1app, pre-decoded
	 * telemetry, user-readable. The default action on the Download
	 * split-button.
	 */
	async function downloadCommunity(): Promise<void> {
		try {
			// The whole shot, so the file never goes out without its curve.
			const whole = full ?? (await loadShot(shotId));
			if (!whole) throw new Error('This shot could not be read.');
			const json = exportStoredShotAsV2Json(whole);
			const blob = new Blob([json], { type: 'application/json' });
			downloadBlob(shotFilename(shot), blob);
		} catch (err) {
			console.error('Shot export failed', err);
			toast.error(`Export failed: ${err instanceof Error ? err.message : String(err)}`);
		}
	}

	/**
	 * Download this shot's raw BLE capture (`.jsonl`) — every wire
	 * byte preserved, bit-exact playback via Crema's Replay tool.
	 * Crema-only; right for bug reports + development. Surfaces a
	 * clear alert (and bails) when the shot has no IndexedDB
	 * capture (older shots from before the recorder shipped, or
	 * imported shots — neither has the wire bytes). Silent
	 * fall-through to community v2 was the prior behaviour, but
	 * that quietly hands the user the wrong file format; better to
	 * tell them explicitly.
	 */
	async function downloadReplayCapture(): Promise<void> {
		try {
			const store = getCaptureStore();
			const entries = await store.get(shot.id);
			if (entries && entries.length > 0) {
				const stamp = shotFilename(shot).replace(/\.shot\.json$/, '');
				const blob = new Blob([captureJsonl(entries)], {
					type: 'application/x-ndjson'
				});
				downloadBlob(`${stamp}.jsonl`, blob);
				return;
			}
			// Surface diagnostics as flat console lines so an unexpected
			// miss is debuggable without expanding any objects.
			// A capture goes when its shot row is removed; an ID mismatch
			// is the other way this branch can fire when the user expects
			// bytes.
			const keys = await store.keys().catch(() => [] as string[]);
			console.log('[replay download] miss — shotId:', shot.id);
			console.log('[replay download] capture key count:', keys.length);
			for (const k of keys) console.log('[replay download] key:', k);
			toast.error(
				'No raw BLE capture for this shot. See the console — the shot id and every capture key on file are logged there.'
			);
		} catch (err) {
			console.error('Replay capture download failed', err);
			toast.error(`Download failed: ${err instanceof Error ? err.message : String(err)}`);
		}
	}

	const ctx = getCremaAppContext();

	/**
	 * Reload the profile this shot was pulled against. Looks up the profile
	 * by name in the local store (`StoredShot.profileName` is the only
	 * identifying field we persist on shots) and routes through
	 * `app.setDesiredProfile`, same as the /profiles → Load on Brew flow. If
	 * the profile has since been deleted or renamed, surface a friendly
	 * message rather than a no-op. Refused with the lock's note while a shot
	 * or a guided brew runs, as Brew's picker is (#650).
	 */
	function loadOnBrew(): void {
		const app = ctx().app;
		if (!app) {
			toast.info('App is still loading — try again in a moment.');
			return;
		}
		if (!shot.profileName) {
			toast.info("This shot wasn't tagged with a profile name; nothing to load.");
			return;
		}
		const store = getProfileStore();
		const profile = store.all.find((p) => p.name === shot.profileName);
		if (!profile) {
			toast.info(
				`Profile "${shot.profileName}" was renamed or deleted since this shot. Open Profiles to load a current profile manually.`
			);
			return;
		}
		if (!loadProfile(profile.id)) return;
		// The core's desired profile; its profile sync uploads it unless the
		// DE1 already holds it.
		void app.setDesiredProfile(profile);
	}

	/**
	 * The full "clone this shot's setup" path: record the shot in the
	 * dial-in mailbox and land on Brew, where `BrewDashboard.applyDialIn`
	 * activates the shot's bag, reloads its profile, and prefills grind,
	 * dose and the persisted dial targets. Load-into-brew — no duplicate
	 * history record is created.
	 */
	function startFromShot(): void {
		requestDialIn(shot);
		void goto(resolve('/'));
	}

	/**
	 * Share = hand someone the link to an uploaded copy. Copies it and offers
	 * Open; falls back to opening when the clipboard is unavailable.
	 */
	async function shareLink(target: UploadTarget): Promise<void> {
		const url = target.viewUrl;
		if (!url || !target.shareable) return;
		try {
			await navigator.clipboard.writeText(url);
			toast.action(`${target.name} link copied`, 'Open', () => window.open(url, '_blank', 'noopener'));
		} catch {
			window.open(url, '_blank', 'noopener');
		}
	}

	/** Open an uploaded copy that has no public page (the owner's account view). */
	function openView(target: UploadTarget): void {
		if (target.viewUrl) window.open(target.viewUrl, '_blank', 'noopener');
	}

	/**
	 * Commit a text field on `change`, and as it leaves the page with text in
	 * it: Back or a rotation takes the field away mid-edit, and whether a removed
	 * element fires `change` is up to the browser. Each value commits once.
	 */
	function commitField(
		stored: () => string,
		commit: (value: string) => void
	): Attachment<HTMLInputElement | HTMLTextAreaElement> {
		return (node) => {
			/** Queued but not yet in the store, so `stored()` can't rule it out. */
			let pending: string | null = null;
			const flush = (): void => {
				const value = node.value;
				if (value === pending || value === stored()) return;
				pending = value;
				// In a microtask: removing a focused field fires `change` in the
				// middle of Svelte's teardown, where state writes are forbidden.
				queueMicrotask(() => {
					pending = null;
					commit(value);
				});
			};
			node.addEventListener('change', flush);
			return () => {
				node.removeEventListener('change', flush);
				flush();
			};
		};
	}

	// ── Phone arrangement ────────────────────────────────────────────────
	/**
	 * The ⋮ sheet's state lives in the page, which outlives this shot: close it
	 * with the arrangement, or the next shot would open on its Delete rows.
	 */
	function closePhoneMenuOnLeave(): () => void {
		return () => {
			// In a microtask: state writes are forbidden during Svelte's teardown.
			if (phoneMenuOpen) queueMicrotask(() => (phoneMenuOpen = false));
		};
	}
	const detailTitle = $derived(
		isBrew
			? (shot.recipeName ?? methodLabel(method, shot.brewMethodLabel)) + (manual ? ' · logged' : '')
			: (shot.profileName ?? 'Untitled shot') + (shot.replay ? ' · replay' : '')
	);
	/** The strip's bottom row: the grind this shot was pulled at + the grinder. */
	const specLine = $derived(
		[grindLabel(shot), shot.bean?.grinder?.trim()].filter(Boolean).join(' · ')
	);
	/** The "Tap to expand" hint: fades away, shown once per app session. */
	let expandHint = $state(!expandHintShown);
	$effect(() => {
		if (!expandHint) return;
		expandHintShown = true;
		const timer = setTimeout(() => (expandHint = false), 2800);
		return () => clearTimeout(timer);
	});
	/** The wide header's menus as Android's ⋮ sheet, on the same handlers. */
	const phoneMenuItems = $derived.by<OverflowItem[]>(() => {
		const del: OverflowItem[] = onDelete
			? [
					{
						id: 'delete',
						icon: TrashIcon,
						label: isBrew ? 'Delete brew' : 'Delete shot',
						sub: 'From this device. Anything uploaded stays there.',
						danger: true,
						dividerAbove: true,
						onclick: () => onDelete?.(shotId, { remote: false })
					},
					{
						id: 'delete-remote',
						icon: CloudSlashIcon,
						label: 'Delete here and on Visualizer',
						sub: canDeleteRemote
							? 'Removes it locally and deletes the uploaded copy from Visualizer too.'
							: 'Unavailable — this shot is not on Visualizer, or sync is off / signed out.',
						danger: true,
						disabled: !canDeleteRemote,
						onclick: () => onDelete?.(shotId, { remote: true })
					}
				]
			: [];
		if (isBrew) {
			return [
				{
					id: 'download',
					icon: DownloadSimpleIcon,
					label: 'Download brew',
					sub: 'Community v2 (.shot.json)',
					onclick: downloadCommunity
				},
				...pinItem,
				...del
			];
		}
		return [
			{
				id: 'load',
				icon: ArrowCounterClockwiseIcon,
				label: 'Load profile only',
				sub: "Reload this shot's profile, nothing else.",
				onclick: loadOnBrew
			},
			// No "Save as profile" until a core deriver exists; it then ships on
			// both shells together, maybe as "Save as recipe" (#642).
			{
				id: 'download',
				icon: DownloadSimpleIcon,
				label: 'Download shot',
				sub: 'Community v2 (.shot.json)',
				onclick: downloadCommunity
			},
			{
				id: 'replay',
				icon: FileCodeIcon,
				label: 'Download replayable capture',
				sub:
					hasCapture === false
						? 'No raw BLE bytes recorded for this shot.'
						: 'Raw BLE bytes (.jsonl). Crema-only; right for bug reports.',
				disabled: hasCapture === false,
				onclick: () => void downloadReplayCapture()
			},
			{
				id: 'upload',
				icon: CloudArrowUpIcon,
				label: uploadEntry.title,
				sub: uploadEntry.sub,
				disabled: !uploadEntry.enabled || !onUpload,
				onclick: () => onUpload?.(shotId, uploadEntry.targets)
			},
			...viewRows.map((t): OverflowItem =>
				t.shareable
					? {
							id: `share-${t.name}`,
							icon: ShareNetworkIcon,
							label: shareableCount === 1 ? 'Share link' : `Share ${t.name} link`,
							sub: `Copies the ${t.name} link — anyone with it can view the shot.`,
							onclick: () => void shareLink(t)
						}
					: {
							id: `view-${t.name}`,
							icon: ArrowSquareOutIcon,
							label: `View on ${t.name}`,
							sub: `Open your ${t.name} shot history in a new tab.`,
							onclick: () => openView(t)
						}
			),
			...pinItem,
			...del
		];
	});

	// ── Bean rebind (retroactive) ────────────────────────────────────────
	function openPicker(): void {
		pickerOpen = true;
	}
	function closePicker(): void {
		pickerOpen = false;
	}
	function pickBean(bean: Bean, roaster: Roaster | null): void {
		onBeanChange(shotId, bean, roaster);
		pickerOpen = false;
	}
	function clearBean(): void {
		onBeanChange(shotId, null, null);
		pickerOpen = false;
	}
</script>

{#snippet flowCalLine(cls: string)}
	{#if flowProfileId}
		{@const id = flowProfileId}
		<button type="button" class="{cls} fc-line-link" data-testid="flow-multiplier" onclick={() => flowCal.open(id)}
			>{flowLineFull}</button
		>
	{:else}
		<p class={cls} data-testid="flow-multiplier">{flowLineFull}</p>
	{/if}
	{#if flowCard}
		{@const card = flowCard}
		<div class="fc-suggest" data-testid="flow-cal-suggestion">
			<p>{card.copy?.suggestionCard}</p>
			<div class="fc-suggest-actions">
				<button type="button" class="st-btn st-btn-secondary" disabled={flowCal.view?.remote} onclick={() => flowCal.setSwitch(true)}
					>Turn on auto calibration</button
				>
				<button
					type="button"
					class="st-btn st-btn-secondary"
					disabled={flowCal.view?.remote}
					onclick={() => flowCal.dismissSuggestion(card.profileId)}>Not now</button
				>
			</div>
		</div>
	{/if}
{/snippet}

{#snippet qualityCard()}
	<!-- Shot quality — the core's Decenza-port analysis of the stored
	     curves: badge chips, the verdict line, then the prose
	     observations with severity dots. Recomputed on view, never
	     persisted; hidden while in flight, when the shot is too short
	     to analyze, or when the analysis rejects. -->
	{#if quality}
		<div class="hi-quality">
			<div class="hi-quality-head">
				<span class="t-eyebrow" style="color:var(--fg-3)">Shot quality</span>
				<div class="hi-quality-chips">
					{#each qualityChips as chip (chip.label)}
						<span class="hi-quality-chip is-{chip.tone}">
							{#if phoneLayout.current && chip.tone === 'success'}
								<CheckCircleIcon aria-hidden="true" />
							{/if}{chip.label}
						</span>
					{/each}
				</div>
			</div>
			{#if qualityVerdict}
				<div class="hi-quality-verdict">{qualityVerdict.text}</div>
			{/if}
			{#if qualityLines.length > 0}
				<ul class="hi-quality-lines">
					{#each qualityLines as line (line.kind + line.text)}
						<li class="hi-quality-line">
							<i
								class="hi-quality-dot"
								style="background:{qualityDotColor(line.lineType)}"
							></i>
							<span>{line.text}</span>
						</li>
					{/each}
				</ul>
			{/if}
		</div>
	{/if}
{/snippet}

{#snippet doseFact(cls: string)}
	<!-- A machine shot's dose and its source (#666); Save makes it typed (X43). -->
	<div class={['hi-dose', cls]} data-testid="dose-provenance">
		<span class="hi-dose-line">Dose {doseLine ?? '—'}</span>
		{#if onShotDoseEdit}
			{#if editingDose}
				<QuickStepper
					value={pendingDose ?? shot.metadata.dose ?? null}
					blankStart={shot.metadata.doseWeighed?.grams ?? 18}
					name="Dose"
					unit="g"
					min={doseBounds.min}
					max={doseBounds.max}
					step={doseBounds.step}
					onChange={(n) => (pendingDose = n)}
				/>
				<span class="hi-dose-actions">
					<button type="button" class="hi-dose-btn" onclick={discardDose}>Discard</button>
					<button
						type="button"
						class="hi-dose-btn is-primary"
						disabled={!doseUnsaved}
						onclick={saveDose}>Save</button
					>
				</span>
			{:else}
				<button type="button" class="hi-dose-btn" onclick={() => (editingDose = true)}>Edit dose</button>
			{/if}
		{/if}
	</div>
{/snippet}

{#snippet brewFacts()}
		<div class="hi-metrics hi-metrics-brew" class:is-editable={factsEditable}>
			<div class="hi-metric">
				<div class="hi-metric-l">Method</div>
				<div class="hi-metric-v hi-metric-method">
					<MethodMark {method} size={14} />
					<span>{methodLabel(method, shot.brewMethodLabel)}</span>
				</div>
			</div>
			<div class="hi-metric">
				<div class="hi-metric-l">Time</div>
				{#if factsEditable}
					<input
						class="hi-fact-input"
						value={shot.record.duration > 0 ? fmtDuration(shot.record.duration).replace(' s', '') : ''}
						placeholder="m:ss"
						aria-label="Brew time"
						onchange={(e) => {
							const raw = e.currentTarget.value.trim();
							const m = /^(\d+):([0-5]?\d)$/.exec(raw);
							const secs = m ? Number(m[1]) * 60 + Number(m[2]) : Number(raw);
							onManualBrewEdit?.(shotId, {
								durationMs:
									Number.isFinite(secs) && secs > 0 ? Math.round(secs * 1000) : null
							});
						}}
					/>
				{:else}
					<div class="hi-metric-v">
						{shot.record.duration > 0 ? fmtDuration(shot.record.duration) : '—'}
					</div>
				{/if}
			</div>
			<div class="hi-metric">
				<div class="hi-metric-l">Dose</div>
				{#if factsEditable}
					<QuickStepper
						value={shot.metadata.dose ?? 0}
						unit="g"
						min={0}
						max={200}
						step={0.5}
						onChange={(n) => onManualBrewEdit?.(shotId, { dose: n > 0 ? n : null })}
					/>
				{:else}
					<div class="hi-metric-v">
						{shot.metadata.dose != null ? `${shot.metadata.dose}` : '—'}<em>g</em>
					</div>
				{/if}
			</div>
			<div class="hi-metric">
				<div class="hi-metric-l">{method === 'espresso' ? 'Yield' : 'Water'}</div>
				{#if factsEditable}
					<QuickStepper
						value={(method === 'espresso' ? shot.metadata.yieldOut : shot.metadata.waterG) ?? 0}
						unit="g"
						min={0}
						max={2000}
						step={method === 'espresso' ? 1 : 10}
						onChange={(n) =>
							onManualBrewEdit?.(
								shotId,
								method === 'espresso'
									? { yieldOut: n > 0 ? n : null }
									: { waterG: n > 0 ? n : null }
							)}
					/>
				{:else}
					<div class="hi-metric-v">{brewOutValue}<em>g</em></div>
				{/if}
			</div>
			<div class="hi-metric">
				<div class="hi-metric-l">Ratio</div>
				<div class="hi-metric-v">{ratioLabel(shot)}</div>
			</div>
			<div class="hi-metric">
				<div class="hi-metric-l">Temp</div>
				{#if factsEditable}
					<QuickStepper
						value={shot.brewTempTarget ?? 0}
						unit="°C"
						min={0}
						max={100}
						step={1}
						onChange={(n) => onManualBrewEdit?.(shotId, { brewTempC: n > 0 ? n : null })}
					/>
				{:else}
					<div class="hi-metric-v">
						{shot.brewTempTarget != null ? Math.round(shot.brewTempTarget) : '—'}<em>°C</em>
					</div>
				{/if}
			</div>
			{#if factsEditable}
				<div class="hi-metric hi-metric-when">
					<div class="hi-metric-l">When</div>
					<input
						class="hi-fact-input"
						type="datetime-local"
						aria-label="Date and time brewed"
						aria-invalid={dateError != null}
						value={toLocalInput(shot.completedAt)}
						max={toLocalInput(Date.now())}
						onchange={(e) => commitDate(e.currentTarget.value)}
					/>
					{#if dateError}<div class="hi-fact-error" role="alert">{dateError}</div>{/if}
				</div>
			{/if}
		</div>
{/snippet}

{#snippet tagsField()}
	<div class="hi-tags">
		<span class="t-eyebrow" style="color:var(--fg-3)">Tags</span>
		<TagInput
			tags={shot.tags ?? []}
			suggestions={tagSuggestions}
			onChange={(tags) => onTagsChange(shotId, tags)}
		/>
	</div>
{/snippet}

{#snippet grinderField()}
	<div class="hi-grinder">
		<label class="t-eyebrow" style="color:var(--fg-3)" for={grinderInputId}>Grinder model</label>
		<input
			id={grinderInputId}
			class="hi-grinder-input"
			type="text"
			placeholder="No grinder"
			value={shot.grinderModel ?? ''}
			{@attach commitField(() => shot.grinderModel ?? '', commitGrinderModel)}
		/>
		<span class="hi-grinder-hint">
			{shot.grinderModel ? 'The grinder this shot names.' : 'No grinder recorded. Free text.'}
		</span>
	</div>
{/snippet}

{#snippet grinderObservedField()}
	{#if observed || showRpm}
		<div class="hi-grinder hi-grinder-obs">
			{#if showRpm}
				<label class="t-eyebrow" style="color:var(--fg-3)" for={rpmInputId}>Speed</label>
				<span class="hi-rpm">
					<input
						id={rpmInputId}
						class="hi-grinder-input hi-rpm-input"
						type="text"
						inputmode="numeric"
						placeholder="—"
						readonly={!onGrindRpmChange}
						value={shot.grindRpm != null ? String(shot.grindRpm) : ''}
						{@attach commitField(() => (shot.grindRpm != null ? String(shot.grindRpm) : ''), commitRpm)}
					/>
					<span class="hi-grinder-hint">rpm</span>
				</span>
			{/if}
			{#if observed}
				<span class="hi-grinder-hint" data-testid="grinder-observed">
					{observed.line}{#if observed.edited}<span class="hi-obs-edited"> · {observed.edited}</span>{/if}
				</span>
			{/if}
		</div>
	{/if}
{/snippet}

{#snippet peopleFields()}
	<div class="hi-people">
		{#each [{ field: 'barista', label: 'Barista', names: baristaSuggestions }, { field: 'drinker', label: 'Drinker', names: drinkerSuggestions }] as p (p.field)}
			{@const field = p.field as 'barista' | 'drinker'}
			<label class="hi-person">
				<span class="t-eyebrow" style="color:var(--fg-3)">{p.label}</span>
				<input
					class="hi-grinder-input"
					type="text"
					autocomplete="off"
					list={`hi-${field}-names`}
					placeholder={field === 'barista' ? 'Who made it' : 'Who drank it'}
					value={shot.metadata[field] ?? ''}
					{@attach commitField(
						() => shot.metadata[field] ?? '',
						(value) => commitPerson(field, value)
					)}
				/>
				<datalist id={`hi-${field}-names`}>
					{#each p.names as name (name)}
						<option value={name}></option>
					{/each}
				</datalist>
			</label>
		{/each}
	</div>
{/snippet}

{#snippet privacyChips()}
		<div class="hi-privacy-chips" role="group" aria-label="Visualizer privacy">
			{#each ['public', 'unlisted', 'private'] as const as p (p)}
				<button
					class="hi-privacy-chip"
					class:is-on={shot.privacy === p || (shot.privacy == null && defaultPrivacy === p)}
					aria-pressed={shot.privacy === p || (shot.privacy == null && defaultPrivacy === p)}
					onclick={() => onPrivacyChange(shotId, shot.privacy === p ? null : p)}
					title={shot.privacy == null && defaultPrivacy === p
						? 'Following the Settings → Sharing default'
						: undefined}
				>
					{p[0].toUpperCase() + p.slice(1)}
				</button>
			{/each}
		</div>
{/snippet}

{#snippet chartLegendDot(label: string, color: string)}
	<span class="pshot-leg" style:color><i></i>{label}</span>
{/snippet}

{#if phoneLayout.current}
	<!-- Android's `PhoneShotDetail`: the strip, the chart, the metrics, the
	     quality report, the journal, and the two foot actions. The rest of the
	     wide header's actions ride the bar's ⋮ sheet. Same handlers. -->
	<div class="pshot" {@attach closePhoneMenuOnLeave}>
		<div class="pshot-body">
			<button
				type="button"
				class="pshot-strip"
				aria-label="{shot.bean ? 'Change bean' : 'Assign bean'}: {beanTitle}"
				onclick={openPicker}
			>
				<span class="pshot-strip-text">
					<span class="pshot-strip-title">{detailTitle}</span>
					<span class="pshot-strip-bean">{beanTitle}</span>
					{#if specLine}<span class="pshot-strip-spec">{specLine}</span>{/if}
				</span>
				{#if freshAtPullLabel}
					<span class="pshot-fresh" style:color={freshAtPullColor}><i></i>{freshAtPullLabel}</span>
				{/if}
				<CaretDownIcon aria-hidden="true" />
			</button>

			{#if hasSamples(shot) && curveWaiting}
				<div class="pshot-chart pshot-chart-empty" aria-busy={!loadFailed} data-testid="curve-loading">
					{loadFailed ? 'This shot’s curve couldn’t be read.' : 'Loading the curve…'}
				</div>
			{:else if full && full.record.samples.length > 0}
				<div class="pshot-chart">
					<div class="pshot-legend">
						{#each chartChannels as channel (channel)}
							{@render chartLegendDot(PHONE_LEGEND[channel], CHANNEL_META[channel].color)}
						{/each}
					</div>
					<div class="pshot-plot">
						<InspectableShotChart
							series={flatSeries}
							channels={chartChannels}
							height={190}
							onexpand={() => (chartExpanded = true)}
						/>
						{#if expandHint}
							<span class="pshot-hint" transition:fade={{ duration: 450 }}>
								<ArrowsOutIcon aria-hidden="true" /> Tap to expand
							</span>
						{/if}
					</div>
				</div>
			{:else if brewSampleCountOf(shot) > 0 && curveWaiting}
				<div class="pshot-chart pshot-chart-empty" aria-busy={!loadFailed} data-testid="curve-loading">
					{loadFailed ? 'This brew’s curve couldn’t be read.' : 'Loading the curve…'}
				</div>
			{:else if full?.brewSeries && full.brewSeries.samples.length > 0}
				<div class="pshot-chart">
					<div class="pshot-legend">
						{@render chartLegendDot('Weight', 'var(--tel-weight)')}
						{@render chartLegendDot('Pour rate', 'var(--tel-flow)')}
					</div>
					<BrewSessionChart series={full.brewSeries} height={190} legend={false} />
				</div>
			{:else if !isBrew}
				<div class="pshot-chart pshot-chart-empty">No telemetry recorded for this shot.</div>
			{/if}

			{#if isBrew}
				{@render brewFacts()}
			{:else}
				<div class="pshot-tiles">
					<div class="pshot-tile">
						<span class="pshot-tile-v">{(shot.record.duration / 1000).toFixed(0)}s</span>
						<span class="pshot-tile-l">Time</span>
					</div>
					<div class="pshot-tile">
						<span class="pshot-tile-v" style:color="var(--tel-pressure)">{peakPressureM.value}</span>
						<span class="pshot-tile-l">Peak {peakPressureM.unit}</span>
					</div>
					<div class="pshot-tile">
						<span class="pshot-tile-v" style:color="var(--tel-temp)">{peakTempM.value}{peakTempM.unit}</span>
						<span class="pshot-tile-l">Peak temp</span>
					</div>
					<div class="pshot-tile">
						<span class="pshot-tile-v" style:color="var(--tel-weight)">{yieldOut != null ? `${yieldM.value}${yieldM.unit}` : estimateM ? `≈${estimateM.value}${estimateM.unit}` : '—'}</span>
						<span class="pshot-tile-l">{estimateM ? 'Yield est.' : 'Yield'}</span>
					</div>
				</div>
				{#if estimateM && estimateSuffix}
					<!-- The learned retention behind the estimate (#675). -->
					<p class="pshot-more" data-testid="estimate-model">
						≈ {estimateM.value} {estimateM.unit} est.{estimateSuffix}
					</p>
				{/if}
				<!-- Figures the wide strip shows and Android's four tiles don't. -->
				<p class="pshot-more">
					Peak weight {peakWeightM.value} {peakWeightM.unit} · Ratio {ratioLabel(shot)} · {sampleCountOf(shot) ?? '—'} samples
				</p>
				{@render doseFact('is-phone')}
				{#if pourAverageLine}
					<p class="pshot-more" data-testid="pour-averages">Pour average {pourAverageLine}</p>
				{/if}
				{#if flowLine}
					{@render flowCalLine('pshot-more')}
				{/if}
			{/if}

			{@render qualityCard()}

			<div class="pshot-journal">
				<div class="pshot-row">
					<span class="t-eyebrow pshot-eye" id={`${detailUid}-rating`}>Your rating</span>
					<StarRating
						{rating}
						interactive
						onRate={setStar}
						size={26}
						labelledby={`${detailUid}-rating`}
						emptyColor="var(--fg-3)"
					/>
				</div>
				<div class="pshot-row">
					<span class="t-eyebrow pshot-eye">Grind</span>
					<QuickStepper
						name="Grind"
						value={grindValue}
						blankStart={grindStart}
						blankText={grindValue === null ? (grindRecorded ?? '') : ''}
						unit={grindScale.unit}
						min={grindScale.min}
						max={grindScale.max}
						step={grindScale.step}
						precision={6}
						clampTyped={false}
						onChange={commitGrind}
						fmt={grindFmt}
						parse={grindNumber}
						inputmode={grindInputMode(grindScale)}
					/>
				</div>
				{@render peopleFields()}
				<label class="pshot-field">
					<span>Tasting notes</span>
					<textarea
						rows="3"
						placeholder="How did it taste?"
						value={shot.metadata.notes ?? ''}
						{@attach commitField(
							() => shot.metadata.notes ?? '',
							(value) => onNotesChange(shotId, value)
						)}
					></textarea>
				</label>
				<label class="pshot-field">
					<span>Next time</span>
					<textarea
						rows="2"
						placeholder={isBrew ? 'What will you change next time?' : 'What will you change next shot?'}
						value={shot.metadata.nextPlan ?? ''}
						{@attach commitField(
							() => shot.metadata.nextPlan ?? '',
							(value) => onNextPlanChange(shotId, value)
						)}
					></textarea>
				</label>
				{@render tagsField()}
				{@render grinderField()}
				{@render grinderObservedField()}
				{#if !isBrew}
					<div class="pshot-row">
						<span class="t-eyebrow pshot-eye">Privacy</span>
						{@render privacyChips()}
					</div>
				{/if}
			</div>
		</div>

		<div class="pshot-foot">
			{#if isBrew}
				{#if onLogAgain}
					<button type="button" class="pshot-btn" onclick={() => onLogAgain?.(shotId)}>
						<ArrowCounterClockwiseIcon aria-hidden="true" /> Log again
					</button>
				{/if}
			{:else}
				<button type="button" class="pshot-btn" onclick={startFromShot}>
					<CoffeeIcon aria-hidden="true" /> Start from shot
				</button>
			{/if}
			<button type="button" class="pshot-btn is-primary" onclick={downloadCommunity}>
				<DownloadSimpleIcon aria-hidden="true" /> {isBrew ? 'Export brew' : 'Export shot'}
			</button>
		</div>
	</div>
	<PhoneOverflowSheet
		open={phoneMenuOpen}
		title="{detailTitle} · {stamp}"
		items={phoneMenuItems}
		onClose={() => (phoneMenuOpen = false)}
	/>
{:else}
<div class="hi-detail">
	<div class="hi-detail-head">
		<div class="hi-head-blocks">
			<!-- The Brew page's header blocks, shared for real (issue #16
			     round 4). Profile: static (a shot's profile is history), the
			     pull timestamp on the eyebrow row. Bean: tap to re-attribute
			     (opens the BeanPicker), static at-pull freshness chip, and
			     the grind this shot was pulled at on the prep line. -->
			<HeaderBlock
				variant="profile"
				eyebrow={isBrew ? 'Method' : 'Profile'}
				{stamp}
				title={isBrew
					? (shot.recipeName ?? methodLabel(method, shot.brewMethodLabel)) +
						(manual ? ' · logged' : '')
					: (shot.profileName ?? 'Untitled shot') + (shot.replay ? ' · replay' : '')}
				meta={profileMetaLine}
				interactive={false}
			/>
			<HeaderBlock
				cls="bh-block-bean"
				variant="bean"
				eyebrow="Bean"
				freshLabel={freshAtPullLabel}
				freshColor={freshAtPullColor}
				title={beanTitle}
				spec={beanPrepLine}
				tags={beanTagsLine}
				open={pickerOpen}
				tapLabel={shot.bean ? 'Change bean' : 'Assign bean'}
				onTap={openPicker}
			/>
		</div>
		<div class="hi-detail-actions">
			<SplitButton
				icon="ph ph-download-simple"
				label="Download"
				title="Download as community v2 .shot.json — re-importable to Crema, reaprime, Visualizer or de1app"
				onPrimary={downloadCommunity}
				caretAriaLabel="Choose download format"
				menuHead="Download as"
				items={[
					{
						icon: 'ph-duotone ph-file-text',
						title: 'Community v2 (.shot.json)',
						sub: 'Portable across reaprime / Visualizer / de1app. Pre-decoded telemetry, user-readable.',
						onclick: downloadCommunity
					},
					{
						icon: 'ph-duotone ph-file-code',
						title: 'Replayable capture (.jsonl)',
						sub:
							hasCapture === false
								? 'No raw BLE bytes recorded for this shot.'
								: 'Raw BLE bytes — bit-exact playback via Replay. Crema-only; right for bug reports.',
						disabled: hasCapture === false,
						onclick: () => void downloadReplayCapture()
					}
				]}
			/>
			{#if isBrew}
				<!-- Brew rows: "Log again" is the dial-in loop's sibling —
				     re-open the form seeded from this brew, dated now
				     (issue #10). The machine actions don't apply. -->
				{#if onLogAgain}
					<button
						class="st-btn st-btn-primary"
						onclick={() => onLogAgain?.(shotId)}
						title="Log another brew with these settings — same method, bean, dose and water"
					>
						<Icon cls="ph ph-arrow-counter-clockwise" aria-hidden="true" />
						Log again
					</button>
				{/if}
			{:else}
			<!-- Start-from-this-shot leads (the full dial-in: profile + bean +
			     grind + targets); the profile-only reload and Save-as-profile /
			     the Visualizer actions ride its menu — the header blocks need
			     the room (issue #16 round 4). -->
			<SplitButton
				icon="ph ph-coffee"
				label="Start from this shot"
				title="Prefill the Brew page from this shot — profile, bean, grind and targets"
				onPrimary={startFromShot}
				caretAriaLabel="More shot actions"
				menuHead="Shot actions"
				items={[
					{
						icon: 'ph-duotone ph-arrow-counter-clockwise',
						title: 'Load profile only',
						sub: "Reload this shot's profile, nothing else.",
						onclick: loadOnBrew
					},
					// One "Upload" row for every cloud destination (Visualizer, Decent),
					// naming the ones still missing the shot; a "View on X" per
					// destination that holds it. Dimmed, not hidden, when nothing is
					// connected — a hidden action is undiscoverable.
					{
						icon: 'ph-duotone ph-cloud-arrow-up',
						title: uploadEntry.title,
						sub: uploadEntry.sub,
						disabled: !uploadEntry.enabled || !onUpload,
						onclick: () => onUpload?.(shotId, uploadEntry.targets)
					},
					// Share = the public link to an uploaded copy: one row when the
					// shot is on one destination, one per destination when on both.
					// A copy with no public page (a Decent upload whose serial or
					// server id is unknown) gets "View on X" — the owner's account
					// page — and never the "anyone can view" copy.
					...viewRows.map((t) =>
						t.shareable
							? {
									icon: 'ph-duotone ph-share-network',
									title: shareableCount === 1 ? 'Share link' : `Share ${t.name} link`,
									sub: `Copies the ${t.name} link — anyone with it can view the shot.`,
									onclick: () => void shareLink(t)
								}
							: {
									icon: 'ph-duotone ph-arrow-square-out',
									title: `View on ${t.name}`,
									sub: `Open your ${t.name} shot history in a new tab.`,
									onclick: () => openView(t)
								}
					)
				]}
			/>
			{/if}
			{#if onPinnedChange}
				<button
					type="button"
					class="st-btn st-btn-secondary"
					aria-pressed={pinned}
					onclick={() => onPinnedChange?.(shotId, !pinned)}
					title={pinned
						? 'Pinned: its raw capture stays past the limit, and cleanup spares it. Tap to unpin.'
						: 'Pin: keep its raw capture past the limit, and spare it from cleanup'}
				>
					<Icon cls={pinned ? 'ph-fill ph-push-pin' : 'ph ph-push-pin'} aria-hidden="true" />
					{pinned ? 'Pinned' : 'Pin'}
				</button>
			{/if}
			{#if onDelete}
				<SplitButton
					variant="danger"
					icon="ph ph-trash"
					label="Delete"
					title="Delete this shot from your local history"
					onPrimary={() => onDelete?.(shotId, { remote: false })}
					caretAriaLabel="Choose delete scope"
					menuHead="Delete shot"
					items={[
						{
							icon: 'ph-duotone ph-device-mobile',
							title: 'Delete from this device',
							sub: 'Removes the shot from your local history. Anything uploaded to Visualizer stays there.',
							onclick: () => onDelete?.(shotId, { remote: false })
						},
						{
							icon: 'ph-duotone ph-cloud-slash',
							title: 'Delete here and on Visualizer',
							sub: canDeleteRemote
								? 'Removes it locally and deletes the uploaded copy from Visualizer too.'
								: 'Unavailable — this shot is not on Visualizer, or sync is off / signed out.',
							disabled: !canDeleteRemote,
							onclick: () => onDelete?.(shotId, { remote: true })
						}
					]}
				/>
			{/if}
		</div>
	</div>

	<!-- Chart -->
	{#if (hasSamples(shot) || brewSampleCountOf(shot) > 0) && curveWaiting}
		<!-- The row has no samples (#310 P4w): the curve is loading. -->
		<div class="hi-chart hi-chart-loading" aria-busy={!loadFailed} data-testid="curve-loading">
			{loadFailed ? 'This shot’s curve couldn’t be read.' : 'Loading the curve…'}
		</div>
	{:else if !full || full.record.samples.length === 0}
		<!-- Brew rows: no DE1 telemetry. A guided session draws its
		     weight curve with stage bands; a manual log shows no chart
		     region at all — the pane simply tightens up (issue #10). -->
		{#if full?.brewSeries && full.brewSeries.samples.length > 0}
			<div class="hi-chart hi-chart-brew">
				<BrewSessionChart series={full.brewSeries} height={300} legend={false} />
				<div class="hi-chart-legend">
					<span class="hi-leg-group">
						<ScalesIcon class="hi-leg-icon" aria-hidden="true" />
						<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-weight)"></i>Weight</span>
						<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-flow)"></i>Pour rate</span>
						{#if full.brewSeries.stageMarks.some((m) => m.targetWaterG != null)}
							<!-- The recipe's snapshotted targets: dashed "planned"
							     under the solid "poured" weight curve. -->
							<span class="hi-leg-item"><i class="hi-leg-dash" aria-hidden="true"></i>Planned</span>
						{/if}
					</span>
				</div>
			</div>
		{/if}
	{:else}
	<div class="hi-chart">
		<InspectableShotChart
			series={flatSeries}
			channels={chartChannels}
			height={380}
			onexpand={() => (chartExpanded = true)}
			externalExpand
		/>
		<button
			type="button"
			class="hi-chart-expand"
			onclick={() => (chartExpanded = true)}
			aria-label="Enlarge chart"
			title="Enlarge chart"
		>
			<Icon cls="ph ph-arrows-out" aria-hidden="true" />
		</button>
		<!--
			Legend grouped into 4 channel families — mirrors the brew
			dashboard's Quick Controls "Chart" toggle layout. Each group
			carries the channel's icon and names the lines this shot draws,
			so a shot with no scale has no scale group.
		-->
		<div class="hi-chart-legend">
			<span class="hi-leg-group">
				<GaugeIcon class="hi-leg-icon" aria-hidden="true" />
				<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-pressure)"></i>Pressure</span>
				{#if chartChannels.includes('resistance')}
					<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-resistance)"></i>Resistance</span>
				{/if}
			</span>
			<span class="hi-leg-rule" aria-hidden="true"></span>
			<span class="hi-leg-group">
				<DropIcon class="hi-leg-icon" aria-hidden="true" />
				<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-flow)"></i>Flow</span>
				{#if chartChannels.includes('water')}
					<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-flow-2)"></i>Water</span>
				{/if}
			</span>
			<span class="hi-leg-rule" aria-hidden="true"></span>
			<span class="hi-leg-group">
				<ThermometerIcon class="hi-leg-icon" aria-hidden="true" />
				<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-temp)"></i>Coffee</span>
			</span>
			{#if chartChannels.includes('weight') || chartChannels.includes('scaleFlow')}
				<span class="hi-leg-rule" aria-hidden="true"></span>
				<span class="hi-leg-group">
					<ScalesIcon class="hi-leg-icon" aria-hidden="true" />
					{#if chartChannels.includes('weight')}
						<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-weight)"></i>Weight</span>
					{/if}
					{#if chartChannels.includes('scaleFlow')}
						<span class="hi-leg-item"><i class="hi-leg" style="background:var(--tel-weight-2)"></i>Scale flow</span>
					{/if}
				</span>
			{/if}
		</div>
	</div>
	{/if}

	{@render qualityCard()}

	<!-- Metric strip -->
	{#if isBrew}
		<!-- Brew rows: five method-shaped tiles. On a MANUAL log the
		     facts are user-entered, so they stay editable (steppers /
		     time field); measured (guided) rows render read-only. -->
		{@render brewFacts()}
	{:else}
	<div class="hi-metrics">
		<div class="hi-metric">
			<div class="hi-metric-l">Time</div>
			<div class="hi-metric-v">{(shot.record.duration / 1000).toFixed(0)}<em>s</em></div>
		</div>
		<div class="hi-metric">
			<div class="hi-metric-l">Peak pressure</div>
			<div class="hi-metric-v">{peakPressureM.value}<em>{peakPressureM.unit}</em></div>
		</div>
		<div class="hi-metric">
			<div class="hi-metric-l">Peak temp</div>
			<div class="hi-metric-v">{peakTempM.value}<em>{peakTempM.unit}</em></div>
		</div>
		<div class="hi-metric">
			<div class="hi-metric-l">Peak wt</div>
			<div class="hi-metric-v">{peakWeightM.value}<em>{peakWeightM.unit}</em></div>
		</div>
		<div class="hi-metric">
			<div class="hi-metric-l">Yield</div>
			<div class="hi-metric-v">{yieldM.value}<em>{yieldM.unit}</em></div>
		</div>
		<div class="hi-metric">
			<div class="hi-metric-l">Ratio</div>
			<div class="hi-metric-v">{ratioLabel(shot)}</div>
		</div>
		<div class="hi-metric">
			<div class="hi-metric-l">Samples</div>
			<div class="hi-metric-v">{sampleCountOf(shot) ?? '—'}</div>
		</div>
	</div>
	{@render doseFact('')}
	{#if pourAverageLine}
		<!-- The pour's averages (#299), beside the peaks above. -->
		<p class="hi-pour-avg" data-testid="pour-averages">Pour average {pourAverageLine}</p>
	{/if}
	{#if flowLine}
		{@render flowCalLine('hi-pour-avg')}
	{/if}
	{/if}

	<!-- Rating (left) + the grind stepper (right) share one line (issue
	     #16 round 4, Android parity). The stepper edits the grind THIS
	     shot was pulled at; each click persists and the Visualizer PATCH
	     debounces behind it. -->
	<div class="hi-rating-row">
		<div class="hi-rating">
			<span class="t-eyebrow" style="color:var(--fg-3)">Rating</span>
			<div class="hi-stars">
				<StarRating rating={rating} interactive onRate={setStar} size={18} emptyColor="rgba(var(--tint-rgb), 0.3)" />
			</div>
		</div>
		<div class="hi-grind">
			<span class="t-eyebrow" style="color:var(--fg-3)">Grind</span>
			<QuickStepper
				value={grindValue}
				blankStart={grindStart}
				blankText={grindValue === null ? (grindRecorded ?? '') : ''}
				unit={grindScale.unit}
				min={grindScale.min}
				max={grindScale.max}
				step={grindScale.step}
				precision={6}
				clampTyped={false}
				onChange={commitGrind}
				fmt={grindFmt}
				parse={grindNumber}
				inputmode={grindInputMode(grindScale)}
			/>
		</div>
	</div>

	<!-- Shot-level tags — free-form, edited via the canonical TagInput.
	     Wires straight to `HistoryStore.setTags`; the upload-time
	     `resolveTagList` reads `shot.tags` and rides as Visualizer's
	     `tag_list` on the next PATCH. -->
	{@render tagsField()}

	<!-- Grinder model — the shot's grinder name. Empty saves as `null`: the
	     shot then has no grinder, and uploads none. -->
	{@render grinderField()}
	{@render grinderObservedField()}

	<!-- Barista / drinker — who made it and who drank it. Suggestions are
	     the names already in History, most recent first. -->
	{@render peopleFields()}

	<!-- Notes -->
	<div class="hi-notes">
		<div class="hi-notes-head">
			<span class="t-eyebrow" style="color:var(--fg-3)">Tasting notes</span>
			{#if editing}
				<button class="hi-notes-edit" onclick={saveNotes}>
					<CheckIcon aria-hidden="true" /> Save
				</button>
			{:else}
				<button class="hi-notes-edit" onclick={startEdit}>
					<PencilSimpleIcon aria-hidden="true" /> Edit
				</button>
			{/if}
		</div>
		{#if editing}
			<textarea
				class="hi-notes-input"
				bind:value={draft}
				placeholder="How did this shot taste?"
				rows="3"
			></textarea>
		{:else}
			<div class="hi-notes-body" class:is-empty={!shot.metadata.notes}>
				{shot.metadata.notes || 'No notes for this shot yet.'}
			</div>
		{/if}
	</div>

	<!-- Next time — the forward-looking dial-in plan. Same edit pattern
	     as the notes block; surfaces on the Brew dial-in card when this
	     bag is next selected. -->
	<div class="hi-notes">
		<div class="hi-notes-head">
			<span class="t-eyebrow" style="color:var(--fg-3)">Next time</span>
			{#if planEditing}
				<button class="hi-notes-edit" onclick={savePlan}>
					<CheckIcon aria-hidden="true" /> Save
				</button>
			{:else}
				<button class="hi-notes-edit" onclick={startPlanEdit}>
					<PencilSimpleIcon aria-hidden="true" /> Edit
				</button>
			{/if}
		</div>
		{#if planEditing}
			<textarea
				class="hi-notes-input"
				bind:value={planDraft}
				placeholder={isBrew
					? 'What will you change next time? (e.g. go finer, longer bloom)'
					: 'What will you change next shot? (e.g. go finer, +2 g yield)'}
				rows="3"
			></textarea>
		{:else}
			<div class="hi-notes-body" class:is-empty={!shot.metadata.nextPlan}>
				{shot.metadata.nextPlan || 'No plan yet — jot what to change next time.'}
			</div>
		{/if}
	</div>

	<!-- Privacy — below the notes with its label (issue #16 round 4,
	     Android parity). The per-shot Visualizer visibility override: with
	     no override the chip matching the Settings → Sharing default is
	     highlighted — no duplicated "Default · x" chip. Tapping a chip pins
	     this shot; tapping the pinned chip reverts to the default. -->
	<!-- Brew Log rows never upload (issue #10): no Visualizer privacy. -->
	{#if !isBrew}
	<div class="hi-privacy">
		<span class="t-eyebrow" style="color:var(--fg-3)">Privacy</span>
		{@render privacyChips()}
	</div>
	{/if}
</div>
{/if}

{#if chartExpanded}
	<ChartModal onclose={() => (chartExpanded = false)}>
		<InspectableShotChart series={flatSeries} channels={chartChannels} expanded />
	</ChartModal>
{/if}

{#if pickerOpen}
	<BeanPicker
		currentBeanId={shot.bean?.beanId ?? null}
		onPick={pickBean}
		onClear={clearBean}
		onClose={closePicker}
	/>
{/if}

<style>
	.fc-line-link {
		background: none;
		border: none;
		padding: 0;
		text-align: left;
		text-decoration: underline dotted;
		cursor: pointer;
		color: inherit;
		font: inherit;
	}
	.fc-suggest {
		margin: 8px 0;
		padding: 12px;
		border-radius: 8px;
		border: 1px solid rgba(var(--copper-rgb), 0.45);
		background: rgba(var(--copper-rgb), 0.08);
		font-size: 13px;
	}
	.fc-suggest p {
		margin: 0 0 8px;
	}
	.fc-suggest-actions {
		display: flex;
		gap: 8px;
		flex-wrap: wrap;
	}
	.hi-detail {
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.05);
		border-radius: var(--radius-lg, 14px);
		padding: 20px 24px 24px;
		display: flex;
		flex-direction: column;
		gap: 18px;
		align-self: start;
	}
	/* Blocks and actions wrap, by their content (#423): beside the actions in
	   a narrow detail (the 1280 px split, or large text) the blocks shrank to
	   a few px and their text drew over each other. Now the actions drop under
	   the blocks, and the bean block under the profile, when there's no room. */
	.hi-detail-head {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		justify-content: space-between;
		gap: 16px;
		padding-bottom: 16px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.05);
	}
	/* The Brew header blocks, side by side; the shared .bh-* CSS carries
	   the anatomy (web-kit.css) — only the layout shell lives here. */
	.hi-head-blocks {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		gap: 12px 28px;
		min-width: 0;
		flex: 1 1 auto;
	}
	/* Never squeezed beside the blocks (the head wraps first); on a line of
	   their own they shrink to it, and the buttons wrap. */
	.hi-detail-actions {
		display: flex;
		gap: 8px;
		flex: 0 1 auto;
		min-width: 0;
		flex-wrap: wrap;
	}

	/* .st-btn / .st-btn-secondary come from the global settings kit
	   (styles/settings-page.css) — no scoped re-declaration needed. */


	.hi-chart {
		--readout-inset-end: 30px;
		background: var(--bg-page);
		border-radius: var(--radius-md);
		padding: 14px 14px 10px;
		position: relative;
	}
	/* Tap-to-enlarge affordance (issue #11). */
	.hi-chart-expand {
		position: absolute;
		top: 8px;
		right: 8px;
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
	.hi-chart-expand:hover {
		opacity: 1;
	}
	.hi-chart-legend {
		display: flex;
		flex-wrap: wrap;
		gap: 8px 14px;
		padding-top: 8px;
		font-family: var(--font-sans);
		font-size: 11px;
		color: rgba(var(--tint-rgb), 0.65);
	}
	.hi-leg-group {
		display: inline-flex;
		align-items: center;
		gap: 10px;
	}
	:global(.hi-leg-icon) {
		font-size: 14px;
		color: var(--fg-muted);
	}
	.hi-leg-item {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}
	.hi-leg-rule {
		display: inline-block;
		width: 1px;
		height: 14px;
		background: rgba(var(--tint-rgb), 0.18);
		align-self: center;
	}
	.hi-leg {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		display: inline-block;
	}
	.hi-leg-dash {
		width: 14px;
		height: 0;
		border-top: 1.5px dashed rgba(var(--tint-rgb), 0.5);
		display: inline-block;
	}

	.hi-metrics {
		display: grid;
		grid-template-columns: repeat(7, minmax(0, 1fr));
		gap: 6px;
	}
	.hi-dose {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 12px;
		font-family: var(--font-mono);
		font-size: 12px;
		color: var(--fg-2, var(--fg-1));
	}
	.hi-dose.is-phone {
		justify-content: center;
	}
	.hi-dose-btn {
		min-height: 32px;
		padding: 0 12px;
		border: 1px solid rgba(var(--tint-rgb), 0.16);
		border-radius: 999px;
		background: transparent;
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 12px;
		cursor: pointer;
	}
	.hi-dose-actions {
		display: inline-flex;
		gap: 8px;
	}
	.hi-dose-btn.is-primary {
		border-color: transparent;
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.hi-dose-btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.hi-pour-avg {
		margin: -4px 0 0;
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--fg-muted);
	}
	/* Brew rows carry 6 method-shaped tiles (issue #10); editable ones
	   hold a QuickStepper, so give the row a touch more room. */
	.hi-metrics-brew {
		grid-template-columns: repeat(6, minmax(0, 1fr));
	}
	/* Editable facts hold steppers: 3×2 so a stepper never spills its tile. */
	.hi-metrics-brew.is-editable {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	.hi-metric-method {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-family: var(--font-sans);
		font-size: 12.5px;
		font-weight: 600;
	}
	.hi-metric-method :global(svg) {
		color: var(--fg-accent);
		flex: none;
	}
	.hi-fact-input {
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid var(--field-border);
		border-radius: var(--radius-xs);
		color: var(--fg-1);
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 13px;
		padding: 4px 8px;
		width: 100%;
		box-sizing: border-box;
		outline: 0;
	}
	.hi-fact-input:focus {
		border-color: var(--copper-400);
	}
	.hi-metric-when {
		grid-column: 1 / -1;
	}
	.hi-fact-error {
		color: var(--danger);
		font-size: 11px;
		line-height: 1.3;
	}
	.hi-metrics-brew .hi-metric :global(.qcs) {
		width: 100%;
	}
	.hi-metric {
		display: flex;
		flex-direction: column;
		gap: 4px;
		padding: 10px 12px;
		background: var(--bg-page);
		border-radius: var(--radius-sm);
	}
	.hi-metric-l {
		font-family: var(--font-sans);
		font-size: 9px;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		font-weight: 700;
		color: var(--fg-muted);
	}
	.hi-metric-v {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 15px;
		color: var(--fg-1);
	}
	.hi-metric-v em {
		font-style: normal;
		font-size: 10px;
		color: var(--fg-muted);
		margin-left: 2px;
	}

	/* Shot quality card — chips + verdict + dotted prose lines. Chips use
	   the semantic wash pattern (solid var() color over its `-rgb` tint)
	   the settings kit's danger buttons established. */
	.hi-quality {
		background: var(--bg-page);
		border-radius: var(--radius-md);
		padding: 12px 14px;
		display: flex;
		flex-direction: column;
		gap: 8px;
	}
	.hi-quality-head {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.hi-quality-chips {
		display: flex;
		gap: 6px;
		flex-wrap: wrap;
	}
	.hi-quality-chip {
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 600;
		border-radius: 999px;
		padding: 3px 10px;
		border: 1px solid transparent;
	}
	.hi-quality-chip.is-danger {
		color: var(--danger);
		border-color: rgba(var(--danger-rgb), 0.45);
		background: rgba(var(--danger-rgb), 0.1);
	}
	.hi-quality-chip.is-warning {
		color: var(--warning);
		border-color: rgba(var(--warning-rgb), 0.45);
		background: rgba(var(--warning-rgb), 0.1);
	}
	.hi-quality-chip.is-success {
		color: var(--success);
		border-color: rgba(var(--success-rgb), 0.45);
		background: rgba(var(--success-rgb), 0.1);
	}
	.hi-quality-verdict {
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.hi-quality-lines {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.hi-quality-line {
		display: flex;
		align-items: flex-start;
		gap: 8px;
		font-family: var(--font-sans);
		font-size: 12px;
		line-height: 1.5;
		color: rgba(var(--tint-rgb), 0.75);
	}
	.hi-quality-dot {
		width: 7px;
		height: 7px;
		border-radius: 50%;
		flex-shrink: 0;
		margin-top: 5px;
	}

	/* Rating (left) + grind stepper (right) on one line; wraps on narrow. */
	.hi-rating-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
		flex-wrap: wrap;
	}
	.hi-rating {
		display: flex;
		align-items: center;
		gap: 14px;
	}
	.hi-grind {
		display: flex;
		align-items: center;
		gap: 14px;
	}
	/* QuickStepper sizes itself for the Quick sheet; give it a lane here. */
	.hi-grind :global(.qcs) {
		min-width: 180px;
	}

	/* Privacy block — eyebrow + chip row (same rhythm as .hi-rating). */
	.hi-privacy {
		display: flex;
		align-items: center;
		gap: 14px;
	}
	.hi-privacy-chips {
		display: flex;
		gap: 6px;
		flex-wrap: wrap;
	}
	.hi-privacy-chip {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-3);
		background: transparent;
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: 999px;
		padding: 4px 12px;
		cursor: pointer;
		text-transform: capitalize;
	}
	.hi-privacy-chip.is-on {
		color: var(--fg-accent);
		border-color: rgba(193, 116, 75, 0.55);
		background: rgba(193, 116, 75, 0.1);
	}

	/* Shot-level tags block — wraps the canonical TagInput. */
	.hi-tags {
		display: flex;
		flex-direction: column;
		gap: 8px;
	}
	.hi-stars {
		display: flex;
		gap: 2px;
	}
	.hi-notes {
		background: var(--bg-page);
		border-radius: var(--radius-md);
		padding: 14px 16px;
		display: flex;
		flex-direction: column;
		gap: 8px;
	}
	/* Barista / drinker — two labelled inputs side by side, wrapping on
	   narrow panes. The inputs reuse the grinder field's look. */
	.hi-people {
		display: flex;
		gap: 14px;
		flex-wrap: wrap;
	}
	.hi-person {
		display: flex;
		align-items: center;
		gap: 10px;
		flex: 1 1 220px;
	}
	.hi-person .hi-grinder-input {
		min-width: 0;
	}
	/* Grinder-model override — same surface as the rating row, with
	   the text input sized so a "Eureka Mignon Specialita"-class string
	   fits comfortably. The hint is the cascade explainer. */
	.hi-grinder {
		display: flex;
		align-items: center;
		gap: 14px;
		flex-wrap: wrap;
	}
	.hi-grinder-input {
		flex: 1 1 220px;
		min-width: 220px;
		max-width: 360px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: var(--radius-sm);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 13px;
		padding: 6px 10px;
		outline: 0;
	}
	.hi-grinder-input:focus {
		border-color: rgba(var(--tint-rgb), 0.4);
	}
	.hi-grinder-input::placeholder {
		color: var(--fg-muted);
		font-style: italic;
	}
	.hi-grinder-hint {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-muted);
	}
	.hi-rpm {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.hi-grinder .hi-rpm-input {
		flex: 0 0 auto;
		min-width: 0;
		width: 7ch;
	}
	.hi-obs-edited {
		color: var(--fg-3);
		font-style: italic;
	}
	.hi-notes-head {
		display: flex;
		justify-content: space-between;
		align-items: center;
	}
	.hi-notes-edit {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-family: var(--font-sans);
		font-size: 11px;
		cursor: pointer;
		display: inline-flex;
		align-items: center;
		gap: 4px;
	}
	.hi-notes-edit:hover {
		color: var(--fg-1);
	}
	.hi-notes-body {
		font-family: var(--font-sans);
		font-size: 13px;
		line-height: 1.55;
		color: var(--fg-1);
	}
	.hi-notes-body.is-empty {
		color: var(--fg-muted);
		font-style: italic;
	}
	.hi-notes-input {
		width: 100%;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid var(--field-border);
		border-radius: var(--radius-sm);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 13px;
		line-height: 1.55;
		padding: 8px 10px;
		resize: vertical;
		outline: 0;
	}
	.hi-notes-input:focus {
		border-color: rgba(var(--tint-rgb), 0.25);
	}

	@media (max-width: 1100px) {
		.hi-metrics {
			grid-template-columns: repeat(4, minmax(0, 1fr));
		}
		/* The actions go under the blocks, and the blocks wrap: beside the
		   actions they had too little room and overprinted each other. */
		.hi-detail-head {
			flex-direction: column;
			align-items: stretch;
		}
		.hi-head-blocks {
			flex-wrap: wrap;
			gap: 12px 28px;
		}
		.hi-detail-actions {
			justify-content: flex-start;
		}
	}

	/* Phone (≤ 600 px): the detail is its own screen. The header blocks stack
	   (side by side they overprinted each other at 390 px), the actions wrap
	   under them, and the metric tiles go three-up. */
	@media (max-width: 600px) {
		.pshot {
			display: flex;
			flex-direction: column;
			min-height: 100%;
		}
		.pshot-body {
			flex: 1 1 auto;
			display: flex;
			flex-direction: column;
			gap: 12px;
			padding: 4px var(--page-pad-x) 16px;
		}
		.pshot-strip {
			display: flex;
			align-items: flex-start;
			gap: 8px;
			width: 100%;
			padding: 12px 14px 12px 16px;
			border: 0;
			border-radius: 16px;
			background: var(--bg-surface);
			color: var(--fg-1);
			font-family: var(--font-sans);
			text-align: left;
			cursor: pointer;
		}
		.pshot-strip > :global(svg) {
			flex: none;
			align-self: center;
			font-size: 18px;
			color: var(--fg-3);
		}
		.pshot-strip:focus-visible,
		.pshot-btn:focus-visible {
			outline: none;
			box-shadow: var(--shadow-focus);
		}
		.pshot-strip-text {
			flex: 1 1 auto;
			display: flex;
			flex-direction: column;
			min-width: 0;
		}
		.pshot-strip-title {
			overflow: hidden;
			font-size: 17px;
			font-weight: 500;
			line-height: 1.3;
			text-overflow: ellipsis;
			white-space: nowrap;
		}
		.pshot-strip-bean,
		.pshot-strip-spec {
			overflow: hidden;
			font-family: var(--font-mono);
			font-size: 12px;
			line-height: 1.4;
			text-overflow: ellipsis;
			white-space: nowrap;
			color: var(--fg-3);
		}
		.pshot-strip-spec {
			color: var(--fg-muted);
		}
		.pshot-fresh {
			flex: none;
			display: inline-flex;
			align-items: center;
			gap: 5px;
			padding-top: 3px;
			font-size: 12px;
			font-weight: 500;
		}
		.pshot-fresh i {
			width: 8px;
			height: 8px;
			border-radius: 50%;
			background: currentColor;
		}
		.pshot-chart {
			padding: 10px 10px 6px 6px;
			border-radius: 16px;
			background: var(--bg-surface);
		}
		.pshot-chart-empty {
			padding: 56px 16px;
			text-align: center;
			font-family: var(--font-sans);
			font-size: 14px;
			color: var(--fg-3);
		}
		.pshot-legend {
			display: flex;
			flex-wrap: wrap;
			gap: 2px 10px;
			padding: 0 0 4px 10px;
		}
		.pshot-leg {
			display: inline-flex;
			align-items: center;
			gap: 5px;
			font-family: var(--font-sans);
			font-size: 10.5px;
			font-weight: 500;
			letter-spacing: 0.05em;
			text-transform: uppercase;
		}
		.pshot-leg i {
			width: 12px;
			height: 2.5px;
			border-radius: 2px;
			background: currentColor;
		}
		.pshot-plot {
			position: relative;
		}
		.pshot-hint {
			position: absolute;
			left: 50%;
			bottom: 8px;
			display: inline-flex;
			align-items: center;
			gap: 5px;
			padding: 4px 10px;
			border-radius: 999px;
			background: color-mix(in srgb, var(--ph-highest) 90%, transparent);
			color: var(--fg-3);
			font-family: var(--font-sans);
			font-size: 11px;
			white-space: nowrap;
			pointer-events: none;
			transform: translateX(-50%);
		}
		/* Four to a row, wrapping by content (#423): a tile is never narrower
		   than its figure, so large text puts fewer on a row instead of
		   drawing one figure over the next. */
		.pshot-tiles {
			display: flex;
			flex-wrap: wrap;
			gap: 8px;
		}
		.pshot-tile {
			flex: 1 0 calc((100% - 24px) / 4);
			display: flex;
			flex-direction: column;
			align-items: center;
			gap: 2px;
			/* Its automatic minimum is its content, capped at the row. */
			max-width: 100%;
			padding: 11px 2px;
			border-radius: 12px;
			background: var(--bg-surface);
		}
		.pshot-tile-v {
			font-family: var(--font-mono);
			font-size: 16px;
			font-weight: 500;
			font-variant-numeric: tabular-nums;
			white-space: nowrap;
			color: var(--fg-1);
		}
		@media (max-width: 359px) {
			.pshot-tile-v {
				font-size: 14px;
			}
		}
		.pshot-tile-l {
			font-family: var(--font-sans);
			font-size: 11px;
			white-space: nowrap;
			color: var(--fg-3);
		}
		.pshot-more {
			margin: -4px 0 0;
			text-align: center;
			font-family: var(--font-mono);
			font-size: 11px;
			color: var(--fg-muted);
		}
		.hi-quality {
			padding: 14px;
			border-radius: 16px;
			background: var(--bg-surface);
		}
		.hi-quality-head {
			flex-direction: column;
			align-items: flex-start;
			gap: 8px;
		}
		.hi-quality-verdict {
			font-size: 14px;
		}
		.pshot-journal {
			display: flex;
			flex-direction: column;
			gap: 12px;
			padding: 14px;
			border-radius: 16px;
			background: var(--bg-surface);
		}
		.pshot-row {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: 12px;
			min-height: 44px;
		}
		.pshot-eye,
		.hi-quality :global(.t-eyebrow) {
			letter-spacing: 0.02em;
			color: var(--fg-3);
		}
		.hi-quality-chip {
			display: inline-flex;
			align-items: center;
			gap: 6px;
			min-height: 26px;
			font-size: 13px;
			font-weight: 400;
		}
		.hi-quality-chip :global(svg) {
			font-size: 15px;
		}
		.pshot-row :global([role='radio']) {
			width: min(44px, calc((100vw - 160px) / 5));
			height: 44px;
		}
		.pshot-row :global(.qcs-num-btn) {
			min-height: 44px;
		}
		.pshot-row :global(.qcs) {
			flex: none;
			width: 172px;
		}
		.pshot-row :global(.qcs-row) {
			gap: 8px;
			padding: 0;
			border: 0;
			background: transparent;
		}
		.pshot-row :global(.qcs-btn) {
			flex: 0 0 48px;
			width: 48px;
			height: 48px;
			border: 0;
			border-radius: 50%;
			background: var(--ph-tonal);
			color: var(--ph-on-tonal);
		}
		.pshot-row :global(.qcs-num) {
			font-size: 22px;
		}
		.pshot-field {
			display: flex;
			flex-direction: column;
			gap: 6px;
			font-family: var(--font-sans);
			font-size: 13px;
			color: var(--fg-3);
		}
		.pshot-field textarea {
			width: 100%;
			padding: 10px 12px;
			border: 1px solid var(--ph-outline);
			border-radius: 10px;
			outline: 0;
			background: rgba(var(--tint-rgb), 0.03);
			color: var(--fg-1);
			font-family: var(--font-sans);
			font-size: 16px;
			resize: vertical;
		}
		.pshot-field textarea:focus {
			border-color: var(--copper-500);
		}
		.pshot-field textarea::placeholder {
			color: var(--fg-muted);
		}
		.hi-people {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: 10px;
		}
		.hi-person {
			flex-direction: column;
			align-items: stretch;
			gap: 6px;
			min-width: 0;
		}
		.hi-person .t-eyebrow {
			font-family: var(--font-sans);
			font-size: 13px;
			font-weight: 400;
			letter-spacing: 0;
			text-transform: none;
		}
		.hi-grinder-input {
			flex: 1 1 auto;
			min-width: 0;
			max-width: none;
			min-height: 44px;
			padding: 8px 12px;
			border-color: var(--ph-outline);
			border-radius: 10px;
			font-size: 16px;
		}
		.hi-grinder {
			flex-direction: column;
			align-items: stretch;
			gap: 6px;
		}
		.hi-privacy-chip {
			min-height: 34px;
			padding: 4px 14px;
			font-size: 13px;
		}
		.hi-metrics-brew,
		.hi-metrics-brew.is-editable {
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: 8px;
		}
		/* Side by side while both labels fit; one above the other when large
		   text makes them too wide (#423). */
		.pshot-foot {
			position: sticky;
			bottom: 0;
			z-index: 2;
			display: flex;
			flex-wrap: wrap;
			gap: 10px;
			padding: 10px var(--page-pad-x);
			background: var(--bg-page);
		}
		.pshot-btn {
			flex: 1 0 0;
			display: inline-flex;
			align-items: center;
			justify-content: center;
			gap: 8px;
			/* Its automatic minimum is its content, capped at the row. */
			max-width: 100%;
			min-height: 48px;
			padding: 0 10px;
			border: 0;
			border-radius: 999px;
			background: var(--ph-tonal);
			color: var(--ph-on-tonal);
			font-family: var(--font-sans);
			font-size: 14px;
			font-weight: 500;
			white-space: nowrap;
			cursor: pointer;
		}
		.pshot-btn.is-primary {
			background: var(--copper-500);
			color: var(--fg-on-accent);
		}
		.pshot-btn :global(svg) {
			flex: none;
			font-size: 18px;
		}
	}
</style>
