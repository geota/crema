<script lang="ts">
	/**
	 * `LogBrewDialog` — the Brew Log entry form (issue #10). A centered
	 * modal in the `BeanQuickAdd` family: method chips first (they
	 * re-template the form), the active bag pre-selected with its
	 * remaining grams, mono numerals, a live ratio readout, and the
	 * journal fields collapsed behind one disclosure.
	 *
	 * Saving builds a telemetry-less `StoredShot` via
	 * `HistoryStore.addManualBrew` and debits the bean exactly like a
	 * live shot (`shotDebit` → bag-empty prompt). A guided session's
	 * summary arrives through `prefill` with the weight series attached.
	 *
	 * "+ Add method…" (after "Other…") creates one of the user's own
	 * methods and selects it; a brew saved with a custom method snapshots
	 * its label on the row. After a free-text "Other…" log the dialog asks
	 * once, inline, whether to keep that name as a method (and re-tags the
	 * brew when yes).
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import { getBeanStore, type Roaster } from '#lib/bean/index.js';
	import { boundsForGrinder, grindInputMode, grindNumber, grindStartFromBlank, grindText } from '#lib/bean/grinder.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { openingBeanId } from '#lib/brew/bean-pick.js';
	import {
		INLINE_PRESET_COUNT,
		OTHER_METHOD,
		brewLogGrind,
		brewLogSeeds,
		brewMethodPresets,
		isEspressoMethod,
		methodLabelSnapshot,
		normalizeMethod,
		rememberMethod,
		type BrewSeedInput,
		type LogBrewPrefill
	} from '#lib/brew/methods.js';
	import QuickStepper from '#lib/components/brew/QuickStepper.svelte';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { promptBagEmpty } from '#lib/bean/bag-empty-prompt.js';
	import { getHistoryStore } from '#lib/history/store.svelte.js';
	import { getHistoryReads, liveRows } from '#lib/history/reads.svelte.js';
	import { msToNextMinute } from '#lib/history/range.js';
	import { snapshotFromBean, type AnyShot, type ShotRow, type StoredShot } from '#lib/history/model.js';
	import {
		brewDateError,
		brewDateTooOld,
		fromLocalInput,
		toLocalInput
	} from '#lib/history/brew-date.js';
	import { confirmDiscardChanges, guardUnsavedChanges, sameRecord } from '#lib/beans/unsaved-guard.js';
	import { formatRatio } from '#lib/utils/ratio.js';
	import BeanOverdrawNote from './BeanOverdrawNote.svelte';
	import BrewBeanRow from './BrewBeanRow.svelte';
	import MethodMark from './MethodMark.svelte';
	import CustomMethodDialog from './CustomMethodDialog.svelte';
	import type { CustomBrewMethod } from '#lib/core/crema-core.js';
	import { getCustomMethodStore } from '#lib/brew/custom-methods.svelte.js';
	import { readJson, writeJson } from '#lib/utils/storage.js';

	let {
		onClose,
		onSaved,
		prefill
	}: {
		onClose: () => void;
		/** Successful save fired with the persisted row. */
		onSaved?: (shot: AnyShot) => void;
		/** Seed values — "Log again", bean-drawer entry, guided summary. */
		prefill?: LogBrewPrefill;
	} = $props();

	const library = getBeanStore();
	/** The grind range: the active grinder's scale, as Brew and the bag editor use (#488). */
	const grindBounds = $derived(boundsForGrinder(library.activeGrinder));
	const history = getHistoryStore();

	// The dialog is created fresh per open (the host `{#if}`s it), so the
	// prefill is genuinely a one-shot seed — capturing its initial value
	// is the intent, not a reactivity bug.
	// svelte-ignore state_referenced_locally
	const seed = prefill;

	/**
	 * Every live row, newest first, by a query (#310 W3): at once where this tab
	 * has no index to ask, else once it answers. Until then, or while the history
	 * can't be used (#1343), the seeds come from the prefill alone, and when the
	 * rows come every untouched field seeds again.
	 */
	const reads = getHistoryReads();
	let seedSource: readonly ShotRow[] | null = history.loaded ? (reads.now(liveRows())?.value ?? null) : null;

	/** History projected for the core's seeding rule, newest first. */
	function seedRows(): BrewSeedInput[] {
		return (seedSource ?? []).map((s) => ({
			brewMethod: s.brewMethod ?? undefined,
			beanId: s.bean?.beanId ?? undefined,
			doseG: s.metadata.dose ?? undefined,
			waterG: s.metadata.waterG ?? undefined,
			yieldG: s.metadata.yieldOut ?? undefined,
			grinderSetting: s.metadata.grinderSetting ?? undefined,
			tempC: s.brewTempTarget ?? undefined,
			durationMs: s.record.duration
		}));
	}

	// ── Form state ────────────────────────────────────────────────────
	const presets = $derived(brewMethodPresets());
	const customMethods = getCustomMethodStore();
	// A guided session's prefill names its bag explicitly — even `null`
	// (No bean) — so it never falls back to the active one here.
	let beanId = $state<string | null>(openingBeanId(seed, library.activeBeanId));
	// The opening method is the core's call: prefill, then last-used,
	// then pourover — resolved by the first seed pass below.
	// svelte-ignore state_referenced_locally
	const openingSeeds = seedsFor(null);
	let method = $state(openingSeeds.method);
	let customMethod = $state('');
	let showAllMethods = $state(
		// svelte-ignore state_referenced_locally
		!presets.slice(0, INLINE_PRESET_COUNT).some((p) => p.id === openingSeeds.method)
	);
	/** The add-method dialog is open. */
	let addMethodOpen = $state(false);
	/** A just-saved free-text brew waiting on "Save 'X' as a method?". */
	let offer = $state<{ shot: StoredShot; label: string } | null>(null);
	/** The offer's dialog is open (prefilled with the typed name). */
	let offerDialogOpen = $state(false);
	let dose = $state(0);
	let water = $state(0); // water-in for filter methods, yield-out for espresso
	let grind = $state<number | null>(null);
	let temp = $state<number | null>(null);
	let timeStr = $state('');
	let whenLocal = $state(toLocalInput(seed?.completedAt ?? Date.now()));
	/**
	 * Left alone, the field follows the clock and the brew is dated when it's
	 * saved, as on Android: what it shows is what's saved, to the minute.
	 */
	let whenEdited = $state(false);
	let nowMs = $state(Date.now());
	$effect(() => {
		let timer: ReturnType<typeof setTimeout>;
		const tick = (): void => {
			nowMs = Date.now();
			if (!whenEdited && seed?.completedAt == null) whenLocal = toLocalInput(nowMs);
			timer = setTimeout(tick, msToNextMinute(nowMs));
		};
		timer = setTimeout(tick, msToNextMinute(Date.now()));
		return () => clearTimeout(timer);
	});
	let rating = $state(seed?.rating ?? 0);
	let notes = $state(seed?.notes ?? '');
	let nextPlan = $state('');
	let journalOpen = $state(!!(seed?.rating || seed?.notes));
	let attempted = $state(false);
	/** Fields the user touched this session — method changes don't re-seed them. */
	const dirty = new Set<string>();

	const isCustom = $derived(method === OTHER_METHOD);
	const espresso = $derived(isEspressoMethod(isCustom ? customMethod : method));
	const bean = $derived(beanId ? library.getBean(beanId) : null);
	const roaster = $derived.by<Roaster | null>(() => {
		const rid = bean?.roasterId;
		return rid ? library.getRoaster(rid) : null;
	});
	const doseMissing = $derived(bean != null && !(dose > 0));
	const ratio = $derived(formatRatio(dose > 0 ? dose : null, water > 0 ? water : null));
	const whenError = $derived(dateProblem(whenLocal, nowMs));

	// Seed the numeric fields for the opening method (later re-seeds run
	// from the chip handler with the freshly-picked id).
	applySeeds(openingSeeds);

	/**
	 * What the user fills in, but the numbers the seeds give: closing asks when
	 * any of it isn't as it opened. A date that follows the clock is no change.
	 */
	const typed = () => ({
		beanId,
		customMethod: isCustom ? customMethod : '',
		when: whenEdited || seed?.completedAt != null ? whenLocal : null,
		rating,
		notes,
		nextPlan
	});
	const form = () => ({ ...typed(), method, dose, water, grind, temp, timeStr });
	const openedTyped = typed();
	const seeded = (s: ReturnType<typeof seedsFor>) => ({
		...openedTyped,
		method: s.method,
		dose: s.dose,
		water: s.water,
		grind: s.grind ?? null,
		temp: s.tempC ?? null,
		timeStr: seedTime(s)
	});
	let opened = $state.raw(seeded(openingSeeds));
	const changed = $derived(!offer && !sameRecord(form(), opened));
	const guard = guardUnsavedChanges(() => changed);

	/** Every way out but Save. A brew already logged has nothing to lose. */
	async function requestClose(): Promise<void> {
		if (changed && !(await confirmDiscardChanges())) return;
		guard.release();
		onClose();
	}

	/** The user picked a method before the rows came: theirs stays. */
	let methodPicked = false;
	if (seedSource === null) {
		void history.whenReady().then(() => reads.answer(liveRows())).then(
			(rows) => {
				seedSource = rows;
				// These seeds are the form's own, whatever was typed meanwhile.
				opened = seeded(seedsFor(null, openedTyped.beanId));
				const again = seedsFor(methodPicked ? method : null);
				if (!methodPicked) {
					method = again.method;
					if (!presets.slice(0, INLINE_PRESET_COUNT).some((p) => p.id === again.method)) showAllMethods = true;
				}
				if (method !== OTHER_METHOD) applySeeds(again);
			},
			() => {}
		);
	}

	/** The core's seeds for `m` (`null` = the opening method) with the picked bag. */
	function seedsFor(m: string | null, bag: string | null = beanId) {
		const b = bag ? library.getBean(bag) : null;
		return brewLogSeeds({
			method: m,
			beanId: bag,
			bag: b ?? null,
			grinder: library.activeGrinder ?? null,
			prefill: seed,
			rows: seedRows()
		});
	}

	/** Apply seeds to every field the user hasn't touched this session. */
	function applySeeds(s: ReturnType<typeof seedsFor>): void {
		if (!dirty.has('dose')) dose = s.dose;
		if (!dirty.has('water')) water = s.water;
		if (!dirty.has('grind')) grind = s.grind ?? null;
		if (!dirty.has('temp')) temp = s.tempC ?? null;
		if (!dirty.has('time')) timeStr = seedTime(s);
	}

	function seedTime(s: ReturnType<typeof seedsFor>): string {
		const ms = s.durationMs ?? 0;
		return ms > 0 ? formatDuration(ms) : '';
	}

	function pickMethod(id: string): void {
		methodPicked = true;
		method = id;
		// "Other…" has no seeds until a name is typed — keep what's there.
		if (id !== OTHER_METHOD) applySeeds(seedsFor(id));
	}

	/** A method was created from "+ Add method…" — select it. */
	function onMethodAdded(m: CustomBrewMethod): void {
		addMethodOpen = false;
		showAllMethods = true;
		pickMethod(m.id);
	}

	const OFFERED_KEY = 'crema.brewlog.methodOffers.v1';

	/**
	 * Whether to offer "Save 'X' as a method?" for a free-text name: once
	 * per name, and not when a live method already has it.
	 */
	function shouldOffer(label: string): boolean {
		const key = normalizeMethod(label);
		if (!key) return false;
		if (readJson<string[]>(OFFERED_KEY, []).includes(key)) return false;
		return !customMethods.validate(label).error;
	}

	function markOffered(label: string): void {
		const key = normalizeMethod(label);
		if (!key) return;
		const seen = readJson<string[]>(OFFERED_KEY, []);
		if (!seen.includes(key)) writeJson(OFFERED_KEY, [...seen, key]);
	}

	/** Close out the offer — "Not now", or after the method was saved. */
	function finishOffer(): void {
		if (!offer) return;
		const record = history.get(offer.shot.id) ?? offer.shot;
		markOffered(offer.label);
		offer = null;
		onSaved?.(record);
		onClose();
	}

	/** The offered method was created — re-tag the brew with it. */
	function onOfferSaved(m: CustomBrewMethod): void {
		offerDialogOpen = false;
		if (!offer) return;
		history.retagMethod(offer.shot.id, m.id, m.label);
		rememberMethod(m.id);
		toast.success(`Saved ${m.label} as a method`);
		finishOffer();
	}

	/**
	 * Why `when` can't date this brew, or `null`. A blank field means now, and so
	 * does an untouched one: a brew made now is kept whatever the clock says.
	 */
	function dateProblem(when: string, now: number = Date.now()): string | null {
		if (!when || (!whenEdited && seed?.completedAt == null)) return null;
		const at = fromLocalInput(when);
		return (
			brewDateError(at, now) ??
			(history.fitsHistory(at) ? null : brewDateTooOld(history.capacity))
		);
	}

	function formatDuration(ms: number): string {
		const total = Math.round(ms / 1000);
		const m = Math.floor(total / 60);
		const s = total % 60;
		return `${m}:${String(s).padStart(2, '0')}`;
	}

	/** Parse "m:ss" or bare seconds into ms; `null` for empty/garbage. */
	function parseDuration(raw: string): number | null {
		const t = raw.trim();
		if (!t) return null;
		const m = /^(\d+):([0-5]?\d)$/.exec(t);
		if (m) return (Number(m[1]) * 60 + Number(m[2])) * 1000;
		const secs = Number(t);
		return Number.isFinite(secs) && secs > 0 ? Math.round(secs * 1000) : null;
	}

	function save(): void {
		attempted = true;
		const storedMethod = isCustom ? normalizeMethod(customMethod) : method;
		if (!storedMethod) return;
		if (doseMissing) return;
		if (dateProblem(whenLocal)) return;
		const completedAt =
			whenLocal && (whenEdited || seed?.completedAt != null)
				? fromLocalInput(whenLocal)
				: Date.now();
		// The active grinder and the grind on its scale, stamped as a shot's
		// are (REVIEW-FINAL S4); a grind of 0 is kept.
		const stamp = brewLogGrind(library.activeGrinder, grind);
		const record = history.addManualBrew({
			method: storedMethod,
			methodLabel: methodLabelSnapshot(storedMethod),
			completedAt,
			bean: snapshotFromBean(bean, roaster),
			dose: dose > 0 ? dose : null,
			waterG: !espresso && water > 0 ? water : null,
			yieldOut: espresso && water > 0 ? water : (seed?.yieldOut ?? null),
			grinderSetting: stamp.grind ?? null,
			grinderId: stamp.grinderId ?? null,
			grinderModel: stamp.grinderName ?? null,
			brewTempC: temp != null && temp > 0 ? temp : null,
			durationMs: parseDuration(timeStr),
			rating: rating > 0 ? rating : null,
			notes: notes.trim() ? notes.trim() : null,
			nextPlan: nextPlan.trim() ? nextPlan.trim() : null,
			recipeName: seed?.recipeName ?? null,
			brewSeries: seed?.brewSeries ?? null,
			barista: getSettingsStore().current.baristaName?.trim() || null
		}, !!bean && library.historyHoldsBags);
		if (bean && !library.historyHoldsBags) {
			// The core's debit (`shot_debit`): the grams taken, 0 with no dose.
			const debit = library.shotDebit(bean.id, dose, true);
			history.setBagDebit(record.id, debit.bagDebit ?? null);
			if (debit.emptied) void promptBagEmpty(bean.id);
		}
		rememberMethod(storedMethod);
		toast.success('Brew logged');
		guard.release();
		const name = customMethod.trim();
		if (isCustom && shouldOffer(name)) {
			// Hold the close: the host may navigate on `onSaved`.
			offer = { shot: record, label: name };
			return;
		}
		onSaved?.(record);
		onClose();
	}

	function onKey(e: KeyboardEvent): void {
		if (e.key === 'Escape') {
			e.preventDefault();
			if (addMethodOpen || offerDialogOpen) return;
			if (offer) finishOffer();
			else void requestClose();
		}
	}
</script>

<div
	class="bl-scrim"
	onclick={requestClose}
	onkeydown={onKey}
	role="button"
	tabindex="-1"
	aria-label="Close log brew"
></div>

<div
	class="bl-dialog"
	role="dialog"
	aria-modal="true"
	aria-labelledby="bl-title"
	tabindex="-1"
	onkeydown={onKey}
>
	<header class="bl-head">
		<div>
			<div class="t-eyebrow">Journal</div>
			<h2 class="bl-title" id="bl-title">Log a brew</h2>
		</div>
		<button class="bl-x" onclick={requestClose} aria-label="Close">
			<XIcon aria-hidden="true" />
		</button>
	</header>

	{#if offer}
		<div class="bl-body">
			<div class="bl-offer" role="status">
				<p class="bl-offer-title">Brew logged.</p>
				<p class="bl-offer-q">Save “{offer.label}” as a method?</p>
				<p class="bl-offer-hint">
					It joins your method chips, with its own seeds and recipes. This brew moves to it.
				</p>
			</div>
		</div>
		<footer class="bl-foot">
			<button class="bl-btn bl-btn-ghost" onclick={finishOffer}>Not now</button>
			<button class="bl-btn bl-btn-primary" onclick={() => (offerDialogOpen = true)}>
				Save as method
			</button>
		</footer>
	{:else}
	<div class="bl-body">
		<div class="bl-chips" role="radiogroup" aria-label="Brew method">
			{#each presets.slice(0, showAllMethods ? undefined : INLINE_PRESET_COUNT) as p (p.id)}
				<button
					type="button"
					class="bl-chip"
					class:is-on={method === p.id}
					role="radio"
					aria-checked={method === p.id}
					onclick={() => pickMethod(p.id)}
				>
					<MethodMark method={p.id} size={13} />
					{p.label}
				</button>
			{/each}
			{#if showAllMethods}
				<button
					type="button"
					class="bl-chip"
					class:is-on={isCustom}
					role="radio"
					aria-checked={isCustom}
					onclick={() => pickMethod(OTHER_METHOD)}
				>
					Other…
				</button>
				<button
					type="button"
					class="bl-chip bl-chip-more"
					onclick={() => (addMethodOpen = true)}
				>
					+ Add method…
				</button>
			{:else}
				<button
					type="button"
					class="bl-chip bl-chip-more"
					onclick={() => (showAllMethods = true)}
				>
					More ▾
				</button>
			{/if}
		</div>
		{#if isCustom}
			<input
				class="bl-input"
				bind:value={customMethod}
				placeholder="e.g. Karlsbad Kanne"
				class:is-invalid={attempted && !normalizeMethod(customMethod)}
				aria-label="Custom method name"
			/>
		{/if}

		<BrewBeanRow {beanId} onPick={(id) => (beanId = id)} />

		<div class="bl-grid">
			<div class="bl-cell" class:is-invalid={attempted && doseMissing}>
				<span class="bl-label">Dose</span>
				<QuickStepper
					label=""
					value={dose}
					unit="g"
					min={0}
					max={200}
					step={0.5}
					onChange={(n) => {
						dirty.add('dose');
						dose = n;
					}}
				/>
			</div>
			<div class="bl-cell">
				<span class="bl-label">{espresso ? 'Yield' : 'Water'}</span>
				<QuickStepper
					label=""
					value={water}
					unit="g"
					min={0}
					max={2000}
					step={espresso ? 1 : 10}
					onChange={(n) => {
						dirty.add('water');
						water = n;
					}}
				/>
			</div>
			<div class="bl-cell">
				<span class="bl-label">Grind</span>
				<!-- Blank until set (0 is a grind); the first ± starts mid-scale. -->
				<QuickStepper
					label=""
					name="Grind"
					value={grind}
					blankStart={grindStartFromBlank(library.activeGrinder?.scale ?? null)}
					unit={grindBounds.grindUnit}
					min={grindBounds.grind.min}
					max={grindBounds.grind.max}
					step={grindBounds.grind.step}
					precision={6}
					fmt={(v) => grindText(v, library.activeGrinder?.scale ?? null)}
					parse={grindNumber}
					inputmode={grindInputMode(library.activeGrinder?.scale ?? null)}
					onChange={(n) => {
						dirty.add('grind');
						grind = n;
					}}
				/>
			</div>
			<div class="bl-cell">
				<span class="bl-label">Temp</span>
				<QuickStepper
					label=""
					value={temp ?? 0}
					unit="°C"
					min={0}
					max={100}
					step={1}
					onChange={(n) => {
						dirty.add('temp');
						temp = n > 0 ? n : null;
					}}
				/>
			</div>
			<label class="bl-cell bl-cell-wide">
				<span class="bl-label">Brew time</span>
				<input
					class="bl-input bl-input-mono"
					bind:value={timeStr}
					oninput={() => dirty.add('time')}
					placeholder="m:ss"
				/>
			</label>
			<label class="bl-cell bl-cell-wide" class:is-invalid={whenError != null}>
				<span class="bl-label">When</span>
				<input
					class="bl-input"
					type="datetime-local"
					bind:value={whenLocal}
					max={toLocalInput(nowMs)}
					aria-invalid={whenError != null}
					oninput={() => (whenEdited = true)}
				/>
				{#if whenError}<span class="bl-field-error" role="alert">{whenError}</span>{/if}
			</label>
		</div>

		<BeanOverdrawNote {bean} {dose} />

		<div class="bl-journal-row">
			<button
				type="button"
				class="bl-journal-toggle"
				aria-expanded={journalOpen}
				onclick={() => (journalOpen = !journalOpen)}
			>
				{journalOpen ? '▾' : '▸'} Rating, notes &amp; next time
			</button>
			<span class="bl-ratio">ratio {ratio}</span>
		</div>

		{#if journalOpen}
			<div class="bl-journal">
				<div class="bl-cell">
					<span class="bl-label">Rating</span>
					<StarRating {rating} interactive onRate={(r) => (rating = r)} />
				</div>
				<label class="bl-cell">
					<span class="bl-label">Tasting notes</span>
					<textarea class="bl-input bl-area" bind:value={notes} rows="2"></textarea>
				</label>
				<label class="bl-cell">
					<span class="bl-label">Next time</span>
					<textarea
						class="bl-input bl-area"
						bind:value={nextPlan}
						rows="2"
						placeholder="e.g. grind 1 finer, bloom 45 s"
					></textarea>
				</label>
			</div>
		{/if}
	</div>

	<footer class="bl-foot">
		<button class="bl-btn bl-btn-ghost" onclick={requestClose}>Cancel</button>
		<button class="bl-btn bl-btn-primary" onclick={save}>
			<CheckIcon aria-hidden="true" /> Save brew
		</button>
	</footer>
	{/if}
</div>

{#if addMethodOpen}
	<CustomMethodDialog onSave={onMethodAdded} onClose={() => (addMethodOpen = false)} />
{/if}
{#if offerDialogOpen && offer}
	<CustomMethodDialog
		initialLabel={offer.label}
		onSave={onOfferSaved}
		onClose={() => (offerDialogOpen = false)}
	/>
{/if}

<style>
	.bl-offer {
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 14px 16px;
		border-radius: var(--radius-sm);
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
	}
	.bl-offer p {
		margin: 0;
	}
	.bl-offer-title {
		font-size: 12px;
		color: var(--fg-3);
	}
	.bl-offer-q {
		font-family: var(--font-serif);
		font-size: 18px;
		color: var(--fg-1);
	}
	.bl-offer-hint {
		font-size: 12.5px;
		color: var(--fg-3);
	}
	.bl-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.55);
		z-index: 70;
	}
	.bl-dialog {
		position: fixed;
		top: 50%;
		left: 50%;
		transform: translate(-50%, -50%);
		/* The BeanQuickAdd family: max 520px, the body scrolls inside, the
		   header + Save footer never leave the dialog (issue #10). */
		width: min(520px, calc(100vw - 32px));
		max-height: calc(100dvh - 64px);
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-lg);
		z-index: 71;
		display: flex;
		flex-direction: column;
		overflow: hidden;
		box-shadow: var(--shadow-lg);
	}
	.bl-head {
		display: flex;
		justify-content: space-between;
		align-items: flex-start;
		gap: 16px;
		padding: 20px 22px 12px;
	}
	.bl-title {
		font-family: var(--font-serif);
		font-size: 22px;
		font-weight: 500;
		margin: 4px 0 0;
		color: var(--fg-1);
		letter-spacing: -0.01em;
	}
	.bl-x {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 16px;
		padding: 4px;
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	.bl-x:hover {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
	}
	.bl-head {
		flex-shrink: 0;
	}
	.bl-body {
		padding: 4px 22px 16px;
		display: flex;
		flex-direction: column;
		gap: 12px;
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.bl-chips {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
	}
	.bl-chip {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		border-radius: var(--radius-pill);
		padding: 6px 12px;
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		background: transparent;
		color: var(--fg-2, var(--fg-1));
		font-family: var(--font-sans);
		font-size: 12.5px;
		font-weight: 500;
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
	}
	.bl-chip:hover {
		background: rgba(var(--tint-rgb), 0.06);
	}
	.bl-chip.is-on {
		background: var(--copper-500);
		border-color: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
	}
	.bl-chip-more {
		color: var(--fg-3);
	}
	.bl-grid {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 10px;
	}
	.bl-cell {
		display: flex;
		flex-direction: column;
		gap: 5px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-sm);
		padding: 8px 10px;
		min-width: 0;
	}
	.bl-field-error {
		color: var(--danger);
		font-size: 11px;
		line-height: 1.3;
	}
	.bl-cell.is-invalid {
		border-color: var(--danger);
	}
	.bl-cell :global(.qcs) {
		width: 100%;
	}
	.bl-label {
		font-family: var(--font-sans);
		font-size: 10px;
		font-weight: 600;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-3);
	}
	.bl-input {
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid var(--field-border);
		border-radius: var(--radius-sm);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 13px;
		padding: 8px 10px;
		outline: 0;
		width: 100%;
		box-sizing: border-box;
	}
	.bl-input:focus {
		border-color: var(--copper-400);
	}
	.bl-input.is-invalid {
		border-color: var(--danger);
	}
	.bl-input-mono {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
	}
	.bl-area {
		resize: vertical;
		min-height: 40px;
	}
	.bl-journal-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
	}
	.bl-journal-toggle {
		background: transparent;
		border: 0;
		padding: 2px 0;
		color: var(--fg-3);
		font-family: var(--font-sans);
		font-size: 12.5px;
		cursor: pointer;
	}
	.bl-journal-toggle:hover {
		color: var(--fg-1);
	}
	.bl-ratio {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 12px;
		color: var(--fg-accent);
	}
	.bl-journal {
		display: flex;
		flex-direction: column;
		gap: 10px;
	}
	.bl-foot {
		flex-shrink: 0;
		display: flex;
		gap: 8px;
		justify-content: flex-end;
		padding: 12px 22px 18px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
		background: var(--bg-page);
	}
	/* Short viewports (a laptop with the dock up, a landscape tablet): use the
	   height, tighten the chrome, and pin Save as a sticky footer over the
	   scrolling body. */
	@media (max-height: 700px) {
		.bl-dialog {
			max-height: calc(100dvh - 24px);
		}
		.bl-head {
			padding: 12px 22px 8px;
		}
		.bl-foot {
			position: sticky;
			bottom: 0;
			padding: 10px 22px 12px;
		}
	}
	@media (max-width: 600px) {
		/* A date and time need the full width to show both. */
		.bl-cell-wide {
			grid-column: 1 / -1;
		}
		/* A half-width cell holds 32 px buttons, as the phone quick sheet does,
		   and the digits and unit take what's left. */
		.bl-head,
		.bl-body,
		.bl-foot {
			padding-inline: 16px;
		}
		.bl-cell {
			padding-inline: 8px;
		}
		.bl-cell :global(.qcs-row) {
			gap: 4px;
			padding: 3px;
		}
		.bl-cell :global(.qcs-btn) {
			width: 32px;
			flex-basis: 32px;
		}
		.bl-cell :global(.qcs-val) {
			min-width: 0;
			padding-inline: 2px;
		}
	}
	/* Narrower, two steppers can't share a row at their widest values. */
	@media (max-width: 379px) {
		.bl-grid {
			grid-template-columns: 1fr;
		}
	}
	.bl-btn {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 9px 16px;
		border-radius: var(--radius-pill);
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 500;
		cursor: pointer;
		border: 1px solid transparent;
		transition: all var(--dur-1) var(--ease);
	}
	.bl-btn-ghost {
		background: rgba(var(--tint-rgb), 0.04);
		border-color: rgba(var(--tint-rgb), 0.1);
		color: var(--fg-1);
	}
	.bl-btn-ghost:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.bl-btn-primary {
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
	}
	.bl-btn-primary:hover {
		background: var(--copper-600);
	}
</style>
