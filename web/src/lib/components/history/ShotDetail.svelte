<script lang="ts" module>
	/** Set once the chart's "Tap to expand" hint has shown this session. */
	let expandHintShown = false;
</script>

<script lang="ts">
	import { uploadMenuEntry, viewableTargets, type UploadTarget } from '#lib/history/upload-targets.js';
	import Icon from '#lib/icons/Icon.svelte';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import DropIcon from 'phosphor-svelte/lib/DropIcon';
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import GaugeIcon from 'phosphor-svelte/lib/GaugeIcon';
	import ArrowUUpLeftIcon from 'phosphor-svelte/lib/ArrowUUpLeftIcon';
	import ScalesIcon from 'phosphor-svelte/lib/ScalesIcon';
	import ThermometerIcon from 'phosphor-svelte/lib/ThermometerIcon';
	/**
	 * `ShotDetail` — the History page's right pane, ported from `ShotDetail` in
	 * `history-page.jsx`. Header, the stored-curve chart, a metric strip and an
	 * editable tasting-notes / star-rating block.
	 *
	 * The curve chart is the **real** stored telemetry, redrawn by
	 * {@link StaticShotChart}. Every field edit (rating, notes, tags, grind,
	 * bean, grinder, people, privacy, dose, a manual log's facts) waits in one
	 * draft that the detail shows applied; one Save hands it to the page
	 * (X43, `#lib/history/shot-edits.js`), Discard drops it.
	 */
	import type { AnyShot, StoredShot } from '#lib/history/index.js';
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
		isLoggedByHand,
		brewDateError,
		fromLocalInput,
		toLocalInput,
		methodOf,
	} from '#lib/history/index.js';
	import { shotCoffee } from '#lib/history/search.js';
	import { LatestShotLoader } from '#lib/history/shot-loader.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import MethodMark from '#lib/components/brewlog/MethodMark.svelte';
	import BrewSessionChart from './BrewSessionChart.svelte';
	import { loadCore, type ShotQualityReport, type ShotStep } from '#lib/core/index.js';
	import { stepTint } from '#lib/components/charts/step-tint.js';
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
	import RunSection from './RunSection.svelte';
	import type { RunDetailView } from '#lib/core/crema-core.js';
	import HeaderBlock from '#lib/components/brew/HeaderBlock.svelte';
	import QuickStepper from '#lib/components/brew/QuickStepper.svelte';
	import { doseProvenance } from '#lib/history/dose-edit.js';
	import {
		applyShotEdits,
		changedFields,
		editDraftTags,
		pruneDraft,
		type ShotEditDraft,
		type ShotSaveOutcome
	} from '#lib/history/shot-edits.js';
	import { shotExtraction } from '#lib/history/extraction.js';
	import { confirmDiscardChanges, guardUnsavedChanges } from '#lib/beans/unsaved-guard.js';
	import { quickControlBounds } from '#lib/core/bounds.js';
	import { requestDialIn } from '#lib/components/brew/dial-in.svelte.js';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { untrack } from 'svelte';
	import { fade } from 'svelte/transition';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import PhoneOverflowSheet, { type OverflowItem } from '#lib/shell/PhoneOverflowSheet.svelte';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import ArrowSquareOutIcon from 'phosphor-svelte/lib/ArrowSquareOutIcon';
	import ArrowsOutIcon from 'phosphor-svelte/lib/ArrowsOutIcon';
	import CaretDownIcon from 'phosphor-svelte/lib/CaretDownIcon';
	import CheckCircleIcon from 'phosphor-svelte/lib/CheckCircleIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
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
	import { canMatch } from '#lib/wasm/de1_wasm.js';


	let {
		shot: shotProp,
		onSaveEdits = null,
		baristaSuggestions = [],
		drinkerSuggestions = [],
		onDelete,
		canDeleteRemote = false,
		uploadTargets = [],
		onUpload = null,
		onLogAgain = null,
		onSaveAsRecipe = null,
		updateRecipe = null,
		recipeRun = null,
		onUnsavedChange = null,
		onPinnedChange = null,
		inUse = false,
		onUseChange = null,
		liveCoffee = () => null,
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
		/**
		 * Shot detail's one Save (X43): every pending field edit at once, by
		 * the id this detail was mounted for. The page writes it once,
		 * settles the bag once and syncs once (`saveShotEdits`). `null` keeps
		 * the dose, a manual log's facts and the speed read-only; other edits
		 * then have nowhere to go.
		 */
		onSaveEdits?:
			| ((id: string, draft: ShotEditDraft, base: AnyShot) => ShotSaveOutcome | void)
			| null;
		/** Barista names used before, most recent first. */
		baristaSuggestions?: readonly string[];
		/** Drinker names used before, most recent first. */
		drinkerSuggestions?: readonly string[];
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
		 * Save as recipe (recipes-unified §6.1, R11): opens the Includes
		 * sheet for this shot, hand brew or run. `null` = not offered (the
		 * recipe boot is off).
		 */
		onSaveAsRecipe?: ((id: string) => void) | null;
		/**
		 * "Update … from this" (§4.6): opens the differences between this
		 * row's run and its recipe. `null` = not offered (no run was kept,
		 * or its recipe is gone or a built-in).
		 */
		updateRecipe?: { name: string; open: () => void } | null;
		/**
		 * The row's Recipe section (§4.6): what each step of its run asked and
		 * did. `null` = not in a run, or the run can't be read.
		 */
		recipeRun?: {
			view: RunDetailView;
			shotTime: (id: string) => string | null;
			openShot: (id: string) => void;
			/** Whether Make again may pick now; says what to finish when not. */
			mayMakeAgain: () => boolean;
			/** Picks the recipe in Brew. Never starts anything. */
			makeAgain: () => void;
			/** Opens the recipe in the editor; null = a built-in, or gone. */
			edit: { name: string; open: () => void } | null;
			/** "Not part of a recipe": this shot out of its run; null = it can't be. */
			takeOut: (() => void) | null;
		} | null;
		/**
		 * Pin or unpin the shot (#311): a pinned shot keeps its raw capture past
		 * the limit and is exempt from cleanup.
		 */
		onPinnedChange?: ((id: string, pinned: boolean) => void) | null;
		/** This is the shot to match for its coffee and profile. */
		inUse?: boolean;
		/**
		 * "Use this" as the shot to match, and its way back; settles once it is
		 * done or has said why not. `null` = this history keeps none.
		 */
		onUseChange?: ((id: string, on: boolean) => Promise<unknown>) | null;
		/** A library bag's name and roaster now: what the shot to match is for. */
		liveCoffee?: (beanId: string) => { name: string; roaster: string | null } | null;
		/**
		 * Told whether the detail holds unsaved edits, with the id it was
		 * mounted for, so the page asks "Discard unsaved changes?" before
		 * showing another shot and keeps this one meanwhile. Told `false` when
		 * the detail goes.
		 */
		onUnsavedChange?: ((unsaved: boolean, id: string, saveable: boolean) => void) | null;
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
	/** The shot as stored: what Save compares with, and Discard returns to. */
	const saved = $derived.by(() => {
		if (shotProp?.id === shotId) lastShot = shotProp;
		return lastShot;
	});

	// ── One save model (X43) ─────────────────────────────────────────────
	const library = getBeanStore();
	/** Every field edited and not yet saved; an absent field is untouched. */
	let edits = $state.raw<ShotEditDraft>({});
	/**
	 * The shot as stored when the draft began (PR #1014 review 6): a field
	 * edited back to it leaves the draft, and Save refuses a field whose
	 * stored value moved since rather than write over it.
	 */
	let base = $state.raw<AnyShot | null>(null);
	/**
	 * The shot as Save would store it, so a derived value (the ratio, the dose
	 * line, the grind label) reads the pending edits. The page reads this.
	 */
	const shot = $derived(applyShotEdits(saved, edits, { grinders: library.allGrinders }));
	/** Some field differs from the stored shot (edited and put back is not). */
	const unsaved = $derived(changedFields(saved, shot).size > 0);
	/** The draft as `next`, without the fields that leave its base as it was. */
	function setDraft(next: ShotEditDraft): void {
		const from = base ?? saved;
		const pruned = pruneDraft(from, next, { grinders: library.allGrinders }, { asTyped: true });
		const empty = Object.keys(pruned).length === 0;
		base = empty ? null : from;
		edits = pruned;
	}
	/** Put one field in the draft. */
	function edit<K extends keyof ShotEditDraft>(key: K, value: ShotEditDraft[K]): void {
		setDraft({ ...edits, [key]: value });
	}
	/**
	 * The tags as the field now shows them, edited from the tags it showed
	 * (a new bean's copied tags, a tag a pull brought in, review 10). Save
	 * applies the net change, so a tag a pull adds meanwhile stays (#626, #942).
	 */
	function editTags(tags: string[]): void {
		setDraft(editDraftTags(edits, shot.tags ?? [], tags));
	}
	/** Take one field back out of the draft. */
	function unedit(key: keyof ShotEditDraft): void {
		const { [key]: _gone, ...rest } = edits;
		setDraft(rest);
	}
	/** A text field's value: as typed while edited, else as stored. */
	function typed(key: 'notes' | 'nextPlan' | 'grinderModel' | 'barista' | 'drinker', stored: string | null | undefined): string {
		return key in edits ? (edits[key] ?? '') : (stored ?? '');
	}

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
		const row = saved;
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
		const row = saved;
		if (!isShotRow(row)) return row;
		const w = loadedWhole;
		if (!w || w.id !== row.id) return null;
		const { summary: _s, ...fields } = row;
		return {
			...fields,
			profile: w.profile ?? null,
			record: { duration: row.record.duration, samples: w.record.samples },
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

	// ── Shot to match ────────────────────────────────────────────────────
	/** The core takes the whole shot, as stored: a row can't say. */
	const usable = $derived(onUseChange !== null && (inUse || (full !== null && canMatch(JSON.stringify(full)))));
	let useBusy = $state(false);
	async function changeUse(): Promise<void> {
		if (useBusy) return;
		useBusy = true;
		try {
			await onUseChange?.(shotId, !inUse);
		} finally {
			useBusy = false;
		}
	}
	/** What it is used for: "For Example Roaster · Sample Lot, Adaptive v2". */
	const useFor = $derived.by(() => {
		const c = shotCoffee(saved, liveCoffee);
		const coffee = [c?.roaster, c?.name].filter(Boolean).join(' · ');
		return `For ${[coffee, saved.profileName?.trim()].filter(Boolean).join(', ')}`;
	});

	const uploadEntry = $derived(uploadMenuEntry(uploadTargets, { replay: shot.replay === true }));
	const viewRows = $derived(viewableTargets(uploadTargets));
	const shareRows = $derived(viewRows.filter((t) => t.shareable));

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
	const factsEditable = $derived(manual && onSaveEdits != null);
	/** Why the date just entered was refused; the field keeps it to correct. */
	let dateError = $state<string | null>(null);
	function commitDate(value: string): void {
		const at = fromLocalInput(value, saved.completedAt);
		dateError = brewDateError(at, Date.now());
		if (dateError) return;
		if (value === toLocalInput(saved.completedAt)) unedit('completedAt');
		else edit('completedAt', at);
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

	/** Tap-to-enlarge: the shot chart in a full-viewport modal (issue #11). */
	let chartExpanded = $state(false);
	/** Whether the bean-picker modal is open. */
	let pickerOpen = $state(false);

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
		const id = shotId;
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
	// ── Steps ────────────────────────────────────────────────────────────
	/**
	 * What ended each step, in the core's words (`storedShotSteps`): the Steps
	 * card and the graph's step lines. Empty while in flight and when it can't
	 * be told, and nothing shows then. Worked out on view, never stored.
	 */
	let steps = $state.raw<readonly ShotStep[]>([]);
	// On their own, so another setting's change (the step lines' switch) reads nothing again.
	const stepWeightUnit = $derived(settings.current.weightUnit);
	const stepPressureUnit = $derived(settings.current.pressureUnit);
	$effect(() => {
		const id = shotId;
		const whole = full;
		const units = { weight: stepWeightUnit, pressure: stepPressureUnit };
		steps = [];
		if (!whole) return;
		void loadCore()
			.then((core) => core.storedShotSteps(whole, units))
			.then((read) => {
				if (shot.id === id && full === whole) steps = read;
			})
			.catch(() => {});
	});
	/** The steps the graph marks: with the legend's Steps on. */
	const NO_STEPS: readonly ShotStep[] = [];
	const chartSteps = $derived(settings.current.showSteps ? steps : NO_STEPS);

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
	/** A machine shot's dose can be stepped (a manual log's is a fact). */
	const doseEditable = $derived(onSaveEdits != null && !manual);
	/**
	 * Under the dose stepper: the core's source ("weighed on Lunar", "typed
	 * (weighed 18.1 g)", "from profile"), with the ratio the pending dose
	 * gives once the dose is stepped.
	 */
	const doseNote = $derived.by(() => {
		const { source } = doseProvenance(shot.metadata, settings.current.weightUnit);
		const pending = shot.metadata.dose !== saved.metadata.dose;
		return [source, pending ? `ratio ${ratioLabel(shot)}` : null].filter(Boolean).join(' · ');
	});
	const doseBounds = quickControlBounds().doseG;

	// ── TDS and the extraction it gives (#767) ─────────────────────────
	/** The core's answer for the shot as shown: the numbers and what to say. */
	const extraction = $derived(shotExtraction(saved, shot, edits.tds));
	/** The TDS field: as typed while edited, else as stored. */
	const tdsText = $derived(edits.tds ?? extraction.tdsField);
	/** A field shows a value Save refuses: a brew date or a TDS. */
	const refused = $derived(dateError != null || extraction.refused != null);
	/** Drop every pending edit: the header's ⋮ "Discard changes". */
	export function discardEdits(): void {
		edits = {};
		base = null;
		dateError = null;
	}
	/**
	 * Save can run: a net change and no refused value in a field (a brew
	 * date or a TDS the field still shows refused, review 11).
	 */
	const saveable = $derived(unsaved && !refused);
	/**
	 * Save every pending edit, the header's Save: one call, and only with a
	 * net change. The phone's Save sits in the page's top bar and calls this.
	 * The draft goes once saved, or when it changes nothing. A refused Save
	 * (a refused date or TDS) keeps it; one refused over a field changed elsewhere
	 * keeps it re-based on the row as stored now, so a second Save writes it
	 * on purpose (review 6). The page says why.
	 */
	export function saveEdits(): void {
		if (!saveable) {
			// Nothing to save: an empty draft goes; a refused field keeps it.
			if (!refused) discardEdits();
			return;
		}
		const outcome = onSaveEdits?.(shotId, edits, base ?? saved);
		if (!outcome || outcome.kind === 'saved' || outcome.kind === 'unchanged') {
			discardEdits();
		} else if (outcome.kind === 'conflict') {
			base = outcome.row;
			setDraft(edits);
		}
	}
	/** The ⋮ menu's "Discard changes", greyed with nothing to discard. */
	const discardItem = $derived({
		label: 'Discard changes',
		sub: unsaved || refused ? 'Put back what this shot had when it was saved.' : 'No changes yet.',
		disabled: !unsaved && !refused
	});
	// Leaving with unsaved edits asks first, as the editors do: Back, a tab,
	// a link. The page asks before showing another shot.
	guardUnsavedChanges(() => unsaved || refused, discardEdits);
	$effect(() => {
		// A refused date or TDS waiting in its field is unsaved too.
		onUnsavedChange?.(unsaved || refused, shotId, saveable);
	});
	$effect(() => () => onUnsavedChange?.(false, shotId, false));
	/** Delete the shot, its unsaved edits discarded first. */
	async function deleteShot(remote: boolean): Promise<void> {
		if (unsaved && !(await confirmDiscardChanges())) return;
		discardEdits();
		onDelete?.(shotId, { remote });
	}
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
		const n = full?.estimateModelShots ?? saved.estimateModelShots ?? null;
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
		else if (estimateM) parts.push(`${estimateM.value} ${estimateM.unit} est.${estimateSuffix}`);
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
		edit('grinderSetting', grindText(v, grindScale));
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
		edit('grindRpm', n);
	}

	// ── Notes and the "next time" plan: their text is in the draft.

	/** Current star rating (0..5), pending included; undefined/null is 0. */
	const rating = $derived(shot.metadata.rating ?? 0);
	/** Set the star rating (clicking the same star again clears it). */
	function setStar(n: number): void {
		edit('rating', rating === n ? 0 : n);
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
		const id = shotId;
		hasCapture = null;
		void getCaptureStore()
			.has(id)
			.then((present) => {
				// Guard against a stale resolve landing after the shot changed.
				if (shotId === id) hasCapture = present;
			})
			.catch(() => {
				if (shotId === id) hasCapture = null;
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
			downloadBlob(shotFilename(saved), blob);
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
	async function startFromShot(): Promise<void> {
		// It leaves the page: unsaved edits are discarded first.
		if (unsaved && !(await confirmDiscardChanges())) return;
		discardEdits();
		requestDialIn(saved);
		void goto(resolve('/'));
	}

	/** Make again (§4.6): it leaves the page, so unsaved edits are discarded first. */
	async function makeAgain(): Promise<void> {
		if (!recipeRun?.mayMakeAgain()) return;
		if (unsaved && !(await confirmDiscardChanges())) return;
		discardEdits();
		recipeRun?.makeAgain();
	}
	/** The Recipe section's ⋯: on a phone it rides the bar's ⋮ sheet. */
	const recipeMenu = $derived.by(() => {
		if (!recipeRun) return [];
		const edit = recipeRun.edit;
		const asNew = recipeRun.view.makeAgain != null ? onSaveAsRecipe : null;
		const takeOut = recipeRun.takeOut;
		return [
			...(edit
				? [{ id: 'edit-recipe', icon: 'ph-duotone ph-pencil-simple', label: `Edit ${edit.name}`, sub: 'This cup keeps the recipe as it was made.', onclick: edit.open }]
				: []),
			...(asNew
				? [{ id: 'save-new-recipe', icon: 'ph-duotone ph-copy', label: 'Save as a new recipe…', sub: 'Its targets, not what was poured.', onclick: () => asNew(shotId) }]
				: []),
			...(takeOut
				? [{ id: 'not-in-recipe', icon: 'ph ph-x', label: 'Not part of a recipe', sub: 'The shot stays, with your notes and rating.', onclick: takeOut }]
				: [])
		];
	});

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

	/** What "View on X" opens: the copy's public page, else the account's history. */
	const viewSub = (t: UploadTarget): string =>
		t.shareable ? 'Open this shot in a new tab.' : `Open your ${t.name} shot history in a new tab.`;

	/** Open an uploaded copy: see {@link viewSub}. */
	function openView(target: UploadTarget): void {
		if (target.viewUrl) window.open(target.viewUrl, '_blank', 'noopener');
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
			? (shot.recipeName ?? methodLabel(method, shot.brewMethodLabel)) + (isLoggedByHand(shot) ? ' · logged' : '')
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
						onclick: () => void deleteShot(false)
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
						onclick: () => void deleteShot(true)
					}
				]
			: [];
		const discard: OverflowItem = { id: 'discard', icon: ArrowUUpLeftIcon, ...discardItem, onclick: discardEdits };
		if (isBrew) {
			return [
				discard,
				{
					id: 'download',
					icon: DownloadSimpleIcon,
					label: 'Download brew',
					sub: 'Community v2 (.shot.json)',
					onclick: downloadCommunity
				},
				...recipeMenu,
				...pinItem,
				...del
			];
		}
		return [
			discard,
			...recipeMenu,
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
			...viewRows.map(
				(t): OverflowItem => ({
					id: `view-${t.name}`,
					icon: ArrowSquareOutIcon,
					label: `View on ${t.name}`,
					sub: viewSub(t),
					onclick: () => openView(t)
				})
			),
			...shareRows.map(
				(t): OverflowItem => ({
					id: `share-${t.name}`,
					icon: ShareNetworkIcon,
					label: shareRows.length === 1 ? 'Share link' : `Share ${t.name} link`,
					sub: `Copies the ${t.name} link — anyone with it can view the shot.`,
					onclick: () => void shareLink(t)
				})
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
		edit('bean', { bean, roaster });
		pickerOpen = false;
	}
	function clearBean(): void {
		edit('bean', { bean: null, roaster: null });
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

{#snippet stepsLegend()}
	{#if steps.length > 0}
		<button
			type="button"
			class="hi-leg-steps"
			aria-pressed={settings.current.showSteps}
			title={settings.current.showSteps ? 'Hide the step lines' : 'Show the step lines'}
			onclick={() => settings.set('showSteps', !settings.current.showSteps)}
		><i aria-hidden="true"></i>Steps</button>
	{/if}
{/snippet}

{#snippet useRow()}
	{#if usable}
		<div class="use-row" data-testid="shot-to-match">
			<div class="use-text">
				<span>Shot to match</span>
				<span class="use-sub">{inUse ? useFor : 'Shown behind the graph next time you brew this coffee with this profile'}</span>
			</div>
			<button
				type="button"
				class={['st-btn', inUse ? 'st-btn-primary' : 'use-off']}
				aria-label={inUse ? 'Stop using this as the shot to match' : 'Use this as the shot to match'}
				aria-pressed={inUse}
				aria-disabled={useBusy}
				onclick={() => void changeUse()}
			>
				{#if inUse}<CheckIcon aria-hidden="true" /> In use{:else}Use this{/if}
			</button>
		</div>
	{/if}
{/snippet}
{#snippet stepsCard()}
	{#if steps.length > 0}
		<div class="hi-quality" data-testid="steps-card">
			<span class="t-eyebrow" style="color:var(--fg-3)">Steps</span>
			<ul class="hi-steps">
				{#each steps as step (step.step)}
					<li class="hi-step">
						<div class="hi-step-row">
							<span class="hi-step-name">{step.name}</span>
							<span class="hi-step-time">{step.time}</span>
						</div>
						<div class="hi-step-row">
							<span class="hi-step-why">
								{#if step.long}
									<i class="hi-step-dot" style:background={stepTint(step.tint)}></i>{step.long}
								{/if}
							</span>
							<span class="hi-step-avg">{step.averages}</span>
						</div>
					</li>
				{/each}
			</ul>
		</div>
	{/if}
{/snippet}

{#snippet doseStepper(cls: string)}
	<!-- A machine shot's dose beside the grind, styled as it (X43): stepping it
	     joins the draft; under it, where the dose came from and, once stepped,
	     the ratio it gives. -->
	<div class={['hi-dose', cls]} data-testid="dose-stepper">
		<span class={['t-eyebrow', cls === 'is-phone' ? 'pshot-eye' : 'hi-eye']}>Dose</span>
		<QuickStepper
			value={shot.metadata.dose ?? null}
			blankStart={saved.metadata.doseWeighed?.grams ?? 18}
			name="Dose"
			unit="g"
			min={doseBounds.min}
			max={doseBounds.max}
			step={doseBounds.step}
			onChange={(n) => edit('dose', n)}
		/>
		{#if doseNote}
			<span class="hi-dose-note" data-testid="dose-source">{doseNote}</span>
		{/if}
	</div>
{/snippet}

{#snippet tdsField(cls: string)}
	<!-- The TDS a refractometer read, and the extraction it gives (#767): plain
	     and empty until typed, on every shot, logged brews too. -->
	<div class={['hi-tds', cls]} data-testid="tds-field">
		<label for={`${detailUid}-tds`} class={['t-eyebrow', cls === 'is-phone' ? 'pshot-eye' : 'hi-eye']}>TDS</label>
		<span class="hi-tds-box" class:is-refused={extraction.refused}>
			<input
				id={`${detailUid}-tds`}
				type="text"
				inputmode="decimal"
				autocomplete="off"
				placeholder="—"
				value={tdsText}
				readonly={onSaveEdits == null}
				aria-invalid={extraction.refused != null}
				aria-describedby={`${detailUid}-tds-says`}
				oninput={(e) => edit('tds', e.currentTarget.value)}
			/>
			<span class="hi-tds-unit">%</span>
		</span>
		<span id={`${detailUid}-tds-says`} class="hi-tds-says" aria-live="polite">
			{#if extraction.extracted}
				<span class="hi-tds-ey"><b>{extraction.extracted}</b> extracted</span>
			{/if}
			{#if extraction.refused}
				<span class="hi-tds-note is-refused">{extraction.refused}</span>
			{:else if extraction.warning}
				<span class="hi-tds-note is-warning">{extraction.warning}</span>
			{:else if extraction.note}
				<span class="hi-tds-note">{extraction.note}</span>
			{/if}
		</span>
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
							edit(
								'durationMs',
								Number.isFinite(secs) && secs > 0 ? Math.round(secs * 1000) : null
							);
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
						onChange={(n) => edit('dose', n > 0 ? n : null)}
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
						onChange={(n) => edit(method === 'espresso' ? 'yieldOut' : 'waterG', n > 0 ? n : null)}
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
						onChange={(n) => edit('brewTempC', n > 0 ? n : null)}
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
			onChange={editTags}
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
			value={typed('grinderModel', saved.grinderModel)}
			oninput={(e) => edit('grinderModel', e.currentTarget.value)}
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
						readonly={!onSaveEdits}
						value={shot.grindRpm != null ? String(shot.grindRpm) : ''}
						oninput={(e) => commitRpm(e.currentTarget.value)}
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
					value={typed(field, saved.metadata[field])}
					oninput={(e) => edit(field, e.currentTarget.value)}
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
					onclick={() => edit('privacy', shot.privacy === p ? null : p)}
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

{#snippet recipeSection(phone: boolean)}
	{#if recipeRun}
		<RunSection
			view={recipeRun.view}
			rowId={shotId}
			{phone}
			shotTime={recipeRun.shotTime}
			onOpenShot={recipeRun.openShot}
			onMakeAgain={() => void makeAgain()}
			update={updateRecipe}
			onSave={onSaveAsRecipe && (() => onSaveAsRecipe?.(shotId))}
			menu={recipeMenu.map((m) => ({ icon: m.icon, title: m.label, sub: m.sub, onclick: m.onclick }))}
		/>
	{/if}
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

			{@render recipeSection(true)}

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
						{@render stepsLegend()}
					</div>
					<div class="pshot-plot">
						<InspectableShotChart
							series={flatSeries}
							channels={chartChannels}
							height={190}
							steps={chartSteps}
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
					<BrewSessionChart series={full.brewSeries} height={190} />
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
						<span class="pshot-tile-v" style:color="var(--tel-weight)">{yieldOut != null ? `${yieldM.value}${yieldM.unit}` : estimateM ? `${estimateM.value}${estimateM.unit}` : '—'}</span>
						<span class="pshot-tile-l">{estimateM ? 'Yield est.' : 'Yield'}</span>
					</div>
				</div>
				{#if estimateM && estimateSuffix}
					<!-- The learned retention behind the estimate (#675). -->
					<p class="pshot-more" data-testid="estimate-model">
						{estimateM.value} {estimateM.unit} est.{estimateSuffix}
					</p>
				{/if}
				<!-- Figures the wide strip shows and Android's four tiles don't. -->
				<p class="pshot-more">
					Peak weight {peakWeightM.value} {peakWeightM.unit} · Ratio {ratioLabel(shot)} · {sampleCountOf(shot) ?? '—'} samples
				</p>
				{#if full?.stopByScaleButton ?? saved.stopByScaleButton}
					<p class="pshot-more" data-testid="scale-stop">Stopped with the scale button</p>
				{/if}
				{#if pourAverageLine}
					<p class="pshot-more" data-testid="pour-averages">Pour average {pourAverageLine}</p>
				{/if}
				{#if flowLine}
					{@render flowCalLine('pshot-more')}
				{/if}
			{/if}

			{@render qualityCard()}
			{@render stepsCard()}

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
				{@render useRow()}
				<div class="pshot-steppers">
					<div class="hi-grind is-phone">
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
					{#if doseEditable}
						{@render doseStepper('is-phone')}
					{/if}
					{@render tdsField('is-phone')}
				</div>
				{@render peopleFields()}
				<label class="pshot-field">
					<span>Tasting notes</span>
					<textarea
						rows="3"
						placeholder="How did it taste?"
						value={typed('notes', saved.metadata.notes)}
						oninput={(e) => edit('notes', e.currentTarget.value)}
					></textarea>
				</label>
				<label class="pshot-field">
					<span>Next time</span>
					<textarea
						rows="2"
						placeholder={isBrew ? 'What will you change next time?' : 'What will you change next shot?'}
						value={typed('nextPlan', saved.metadata.nextPlan)}
						oninput={(e) => edit('nextPlan', e.currentTarget.value)}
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
				<button type="button" class="pshot-btn" onclick={() => void startFromShot()}>
					<CoffeeIcon aria-hidden="true" /> Start from shot
				</button>
			{/if}
			{#if onSaveAsRecipe && !recipeRun}
				<button type="button" class="pshot-btn" onclick={() => onSaveAsRecipe?.(shotId)} data-testid="save-as-recipe-btn">
					Save as recipe…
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
						(isLoggedByHand(shot) ? ' · logged' : '')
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
				onPrimary={() => void startFromShot()}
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
					...viewRows.map((t) => ({
						icon: 'ph-duotone ph-arrow-square-out',
						title: `View on ${t.name}`,
						sub: viewSub(t),
						onclick: () => openView(t)
					})),
					// Share = the public link to an uploaded copy: one row when the
					// shot is on one destination, one per destination when on both.
					// A copy with no public page (a Decent upload whose serial or
					// server id is unknown) never gets the "anyone can view" copy.
					...shareRows.map((t) => ({
						icon: 'ph-duotone ph-share-network',
						title: shareRows.length === 1 ? 'Share link' : `Share ${t.name} link`,
						sub: `Copies the ${t.name} link — anyone with it can view the shot.`,
						onclick: () => void shareLink(t)
					}))
				]}
			/>
			{/if}
			{#if onSaveAsRecipe && !recipeRun}
				<button
					type="button"
					class="st-btn st-btn-secondary"
					onclick={() => onSaveAsRecipe?.(shotId)}
					title="Make a recipe from this: its targets, not what was poured"
					data-testid="save-as-recipe-btn"
				>
					<PlusIcon aria-hidden="true" />
					Save as recipe…
				</button>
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
					onPrimary={() => void deleteShot(false)}
					caretAriaLabel="Choose delete scope"
					menuHead="Delete shot"
					items={[
						{
							icon: 'ph-duotone ph-device-mobile',
							title: 'Delete from this device',
							sub: 'Removes the shot from your local history. Anything uploaded to Visualizer stays there.',
							onclick: () => void deleteShot(false)
						},
						{
							icon: 'ph-duotone ph-cloud-slash',
							title: 'Delete here and on Visualizer',
							sub: canDeleteRemote
								? 'Removes it locally and deletes the uploaded copy from Visualizer too.'
								: 'Unavailable — this shot is not on Visualizer, or sync is off / signed out.',
							disabled: !canDeleteRemote,
							onclick: () => void deleteShot(true)
						}
					]}
				/>
			{/if}
			<!-- The page's one Save (X43), greyed until something differs; Discard
			     rides the ⋮ beside it. The header stays put while the detail scrolls. -->
			<button
				type="button"
				class="st-btn st-btn-primary hi-save"
				disabled={!saveable}
				onclick={saveEdits}
				data-testid="shot-save">Save</button
			>
			<SplitButton
				menuOnly
				icon=""
				caretAriaLabel="Shot options"
				title="Shot options"
				menuHead="This shot"
				onPrimary={() => {}}
				items={[
					{
						icon: 'ph-duotone ph-arrow-counter-clockwise',
						title: discardItem.label,
						sub: discardItem.sub,
						disabled: discardItem.disabled,
						onclick: discardEdits
					}
				]}
			/>
		</div>
	</div>

	{@render recipeSection(false)}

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
				<BrewSessionChart series={full.brewSeries} height={300} />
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
			steps={chartSteps}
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
			{#if steps.length > 0}
				<span class="hi-leg-rule" aria-hidden="true"></span>
				{@render stepsLegend()}
			{/if}
		</div>
	</div>
	{/if}

	{@render qualityCard()}
	{@render stepsCard()}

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
	{#if full?.stopByScaleButton ?? saved.stopByScaleButton}
		<!-- As the live Last shot card says it (#700). -->
		<p class="hi-pour-avg" data-testid="scale-stop">Stopped with the scale button</p>
	{/if}
	{#if pourAverageLine}
		<!-- The pour's averages (#299), beside the peaks above. -->
		<p class="hi-pour-avg" data-testid="pour-averages">Pour average {pourAverageLine}</p>
	{/if}
	{#if flowLine}
		{@render flowCalLine('hi-pour-avg')}
	{/if}
	{/if}

	<!-- Rating on its own line; under it the grind and the dose steppers side
	     by side (X43). Each step joins the draft; the header's Save keeps it. -->
	<div class="hi-rating-row">
		<div class="hi-rating">
			<span class="t-eyebrow" style="color:var(--fg-3)">Rating</span>
			<div class="hi-stars">
				<StarRating rating={rating} interactive onRate={setStar} size={18} emptyColor="rgba(var(--tint-rgb), 0.3)" />
			</div>
		</div>
	</div>
	{@render useRow()}
	<div class="hi-steppers">
		<div class="hi-grind">
			<span class="t-eyebrow hi-eye">Grind</span>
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
		{#if doseEditable}
			{@render doseStepper('')}
		{/if}
		{@render tdsField('')}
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

	<!-- Notes and the next-time plan: plain inputs whose text joins the draft. -->
	<label class="hi-notes">
		<span class="t-eyebrow" style="color:var(--fg-3)">Tasting notes</span>
		<textarea
			class="hi-notes-input"
			value={typed('notes', saved.metadata.notes)}
			oninput={(e) => edit('notes', e.currentTarget.value)}
			placeholder="How did this shot taste?"
			rows="3"
		></textarea>
	</label>

	<!-- Next time — the forward-looking dial-in plan; surfaces on the Brew
	     dial-in card when this bag is next selected. -->
	<label class="hi-notes">
		<span class="t-eyebrow" style="color:var(--fg-3)">Next time</span>
		<textarea
			class="hi-notes-input"
			value={typed('nextPlan', saved.metadata.nextPlan)}
			oninput={(e) => edit('nextPlan', e.currentTarget.value)}
			placeholder={isBrew
				? 'What will you change next time? (e.g. go finer, longer bloom)'
				: 'What will you change next shot? (e.g. go finer, +2 g yield)'}
			rows="3"
		></textarea>
	</label>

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
		<InspectableShotChart series={flatSeries} channels={chartChannels} steps={chartSteps} expanded />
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
		/* Pinned while the detail scrolls, so Save never leaves view (X43). The
		   pane's own padding is taken in, so the bar covers the pane's width. */
		position: sticky;
		/* The History page scrolls in itself; a sticky edge sits inside its
		   top padding, so reach up through it to the very top. */
		top: calc(-1 * var(--page-pad-top, 0px));
		z-index: 4;
		margin: -20px -24px 0;
		padding: 20px 24px 16px;
		border-radius: var(--radius-lg, 14px) var(--radius-lg, 14px) 0 0;
		background: var(--bg-surface);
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
	/* The dose beside the grind (X43): label, stepper, and its source under. */
	.hi-steppers {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		gap: 12px 40px;
	}
	.hi-dose {
		display: grid;
		grid-template-columns: auto auto;
		align-items: center;
		column-gap: 14px;
		row-gap: 4px;
	}
	.hi-dose :global(.qcs) {
		min-width: 180px;
	}
	/* A blank stepper keeps the height of one with a value. */
	.hi-steppers :global(.qcs-val) {
		min-height: 1.6em;
	}
	/* On its own line under grind and dose; what it says wraps under it. */
	.hi-tds {
		flex: 1 1 100%;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px 14px;
	}
	/* Its lines take part in the row's own wrap and order. */
	.hi-tds-says {
		display: contents;
	}
	.hi-tds-box {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		box-sizing: border-box;
		min-height: 36px;
		padding: 0 12px;
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: var(--radius-sm);
		background: rgba(var(--tint-rgb), 0.04);
	}
	.hi-tds-box:focus-within {
		border-color: var(--copper-400);
		box-shadow: 0 0 0 1px var(--copper-400);
	}
	.hi-tds-box.is-refused {
		border-color: var(--danger);
		box-shadow: none;
	}
	.hi-tds-box input {
		width: 5ch;
		padding: 0;
		border: 0;
		outline: 0;
		background: none;
		color: var(--fg-1);
		font: 500 16px var(--font-mono);
		font-variant-numeric: tabular-nums;
		text-align: right;
	}
	/* The box shows the focus. */
	.hi-tds-box input:focus-visible {
		outline: none;
		box-shadow: none;
	}
	.hi-tds-box input::placeholder {
		color: var(--fg-3);
	}
	.hi-tds-unit {
		font: 400 12px var(--font-sans);
		color: var(--fg-3);
	}
	.hi-tds-ey {
		font: 400 13px/1.4 var(--font-sans);
		color: var(--fg-3);
	}
	.hi-tds-ey b {
		font-size: 15px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.hi-tds-note {
		flex: 1 0 100%;
		font: 400 12.5px/1.4 var(--font-sans);
		color: var(--fg-3);
	}
	.hi-tds-note.is-refused {
		color: var(--danger);
	}
	.hi-tds-note.is-warning {
		color: var(--warning);
	}
	.hi-eye {
		color: var(--fg-3);
	}
	.hi-dose-note {
		grid-column: 2;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
		text-align: center;
	}
	/* Save greyed until an edit differs from the stored shot. */
	.hi-save:disabled {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-muted);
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

	/* Steps card: a step per row, what ended it under its name. */
	.hi-steps {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.hi-step {
		display: flex;
		flex-direction: column;
		gap: 2px;
		padding: 7px 0;
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
		font-family: var(--font-sans);
	}
	.hi-step:first-child {
		padding-top: 0;
		border-top: 0;
	}
	.hi-step:last-child {
		padding-bottom: 0;
	}
	.hi-step-row {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: 12px;
	}
	.hi-step-name {
		font-size: 13px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.hi-step-time,
	.hi-step-avg {
		flex-shrink: 0;
		font-family: var(--font-mono);
		font-size: 12px;
		color: var(--fg-1);
	}
	.hi-step-avg {
		font-size: 11px;
		color: rgba(var(--tint-rgb), 0.65);
	}
	.hi-step-why {
		font-size: 12px;
		color: rgba(var(--tint-rgb), 0.75);
	}
	.hi-step-dot {
		display: inline-block;
		width: 7px;
		height: 7px;
		margin-right: 7px;
		border-radius: 50%;
		background: var(--fg-muted);
	}
	/* The graph's step lines: the legend's one entry that is a switch. */
	.hi-leg-steps {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		padding: 1px 8px;
		border: 1px solid rgba(var(--tint-rgb), 0.18);
		border-radius: 999px;
		background: none;
		font-family: var(--font-sans);
		font-size: 11px;
		color: rgba(var(--tint-rgb), 0.65);
		cursor: pointer;
	}
	.hi-leg-steps[aria-pressed='true'] {
		background: rgba(var(--tint-rgb), 0.14);
		color: var(--fg-1);
	}
	.hi-leg-steps:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.hi-leg-steps i {
		height: 11px;
		border-left: 1.5px dashed currentColor;
	}

	/* Shot to match: what it does, and its button. */
	.use-row {
		display: flex;
		align-items: center;
		gap: 12px;
		padding-top: 12px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
		font: 400 14px/1.35 var(--font-sans);
		color: var(--fg-1);
	}
	.use-text {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-width: 0;
	}
	.use-sub {
		font-size: 12px;
		color: var(--fg-3);
	}
	.use-row .st-btn {
		flex: none;
		min-height: 36px;
		font-size: 13px;
		font-weight: 600;
	}
	.use-row .use-off {
		background: var(--ph-tonal);
		color: var(--ph-on-tonal);
	}
	.use-row .st-btn:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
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
		/* Grind and dose side by side where both fit at full size; each drops
		   to its own line on a narrow phone rather than shrink (X43). */
		.pshot-steppers {
			display: flex;
			flex-wrap: wrap;
			gap: 12px 24px;
		}
		.hi-grind.is-phone,
		.hi-dose.is-phone {
			flex: 1 1 auto;
			display: grid;
			grid-template-columns: 1fr auto;
			align-items: center;
			column-gap: 12px;
			min-height: 44px;
		}
		/* The field at the right edge, as the steppers are. */
		.hi-tds.is-phone {
			justify-content: flex-end;
			gap: 6px 12px;
		}
		.hi-tds.is-phone label {
			flex: 1;
		}
		.hi-tds.is-phone .hi-tds-ey {
			order: 1;
		}
		.hi-tds.is-phone .hi-tds-box {
			order: 2;
			min-height: 44px;
		}
		.hi-tds.is-phone .hi-tds-box:not(.is-refused, :focus-within) {
			border-color: var(--field-border);
		}
		.hi-tds.is-phone .hi-tds-note {
			order: 3;
			text-align: right;
		}
		/* Grind's phone size, grown only as far as a dose such as "18.1 g" needs. */
		.hi-grind.is-phone :global(.qcs),
		.hi-dose.is-phone :global(.qcs) {
			width: auto;
			min-width: 172px;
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
		:is(.pshot-row, .pshot-steppers) :global(.qcs-num-btn) {
			min-height: 44px;
		}
		:is(.pshot-row, .pshot-steppers) :global(.qcs) {
			flex: none;
			width: 172px;
		}
		:is(.pshot-row, .pshot-steppers) :global(.qcs-row) {
			gap: 8px;
			padding: 0;
			border: 0;
			background: transparent;
		}
		:is(.pshot-row, .pshot-steppers) :global(.qcs-btn) {
			flex: 0 0 48px;
			width: 48px;
			height: 48px;
			border: 0;
			border-radius: 50%;
			background: var(--ph-tonal);
			color: var(--ph-on-tonal);
		}
		:is(.pshot-row, .pshot-steppers) :global(.qcs-num) {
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
