<script lang="ts">
	import { stepCapNote } from '#lib/profiles/step-cap.js';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import ArrowLeftIcon from 'phosphor-svelte/lib/ArrowLeftIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import CopyIcon from 'phosphor-svelte/lib/CopyIcon';
	import DotsThreeVerticalIcon from 'phosphor-svelte/lib/DotsThreeVerticalIcon';
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	/**
	 * `ProfileEditor` — the Edit / Create profile page body, ported from
	 * `ProfileEditPage` in `profile-edit-page.jsx`.
	 *
	 * Two columns: the left form (serif name, Bean, Notes, roast chips, the tag
	 * chip-input, the pin toggle, the Targets steppers, the Behaviour toggles)
	 * and the right pane (`ProfileCurveEditor` over the segment list).
	 *
	 * ## Working model
	 *
	 * The editor owns a *draft* `CremaProfile` in local `$state`. All edits —
	 * the form fields, a curve-dot drag, a segment-row input — mutate the draft.
	 * Save persists it via the `lib/profiles` store.
	 *
	 * ## Built-ins are read-only
	 *
	 * A built-in profile cannot be saved over. When the editor opens on a
	 * built-in (or in `duplicate` mode), the draft is a fresh **custom** copy
	 * (`duplicateProfile`); saving creates a new library entry. The top bar
	 * shows this with a "Duplicate" heading.
	 */
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import {
		getProfileStore,
		blankProfile,
		duplicateProfile,
		mergeProfileEdit,
		uid,
		newProfileId,
		ratioLabel,
		brewTempRange,
		effectiveCremaProfile,
		totalTime,
		type CremaProfile,
		type ProfileSegment,
		type Roast,
		type BeverageType
	} from '#lib/profiles/index.js';
	import ProfileCurveEditor from './ProfileCurveEditor.svelte';
	import SegmentRow from './SegmentRow.svelte';
	import TagInput from './TagInput.svelte';
	import PeNumber from './PeNumber.svelte';
	import { formatWeight, getSettingsStore } from '#lib/settings/index.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { loadSaved, SaveOrigin, showSaved } from '#lib/brew/load-verdict.js';
	import { confirmDiscardChanges, guardUnsavedChanges } from '#lib/beans/unsaved-guard.js';
	import { sameRecord } from '#lib/utils/same-record.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import PhoneOverflowSheet, { type OverflowItem } from '#lib/shell/PhoneOverflowSheet.svelte';
	import { profileEditorBounds } from '#lib/core/bounds.js';
	import { YieldMode, type YieldTarget } from '#lib/core/crema-core.js';
	import { resolveYieldGJson, switchYieldModeJson } from '#lib/wasm/de1_wasm.js';
	import { ProfileBounds } from '#lib/profiles/bounds.js';

	const settings = getSettingsStore();

	let { mode, sourceId

	/** `new` for `/profiles/new`; `edit` for `/profiles/[id]/edit`. */
	/** The profile id to edit — only set in `edit` mode. */
	 }: { mode: 'new' | 'edit'; sourceId?: string } = $props();

	const store = getProfileStore();
	void store.ensureLoaded();

	/**
	 * Whether the `?duplicate=1` flag is set — read reactively from the route
	 * URL rather than imperatively off `window.location`.
	 */
	const duplicateFlag = $derived(page.url.searchParams.get('duplicate') === '1');

	/**
	 * Where Back / Save should return to. Defaults to the profile library
	 * (`/profiles`); the Brew page's "Edit" affordance passes `?from=brew`
	 * so back/save return to `/brew` instead of dumping the user in the
	 * library. Future surfaces (Settings → Machine, History detail) can
	 * pass other tokens — extend the switch below as they land.
	 */
	const returnPath = $derived.by<string>(() => {
		const from = page.url.searchParams.get('from');
		switch (from) {
			case 'brew':
				return resolve('/');
			default:
				return resolve('profiles');
		}
	});

	/**
	 * Where the editor was opened from, for the core's `save_load_plan`
	 * (#646): Brew (Edit on the loaded profile, `?from=brew`) or the Profiles
	 * library. A save from Brew loads what it saved unless a shot or a guided
	 * brew holds the pick; a save from the library never loads, and offers
	 * "Load now".
	 */
	const origin = $derived(page.url.searchParams.get('from') === 'brew' ? SaveOrigin.Brew : SaveOrigin.Library);

	/**
	 * The CremaApp orchestrator — used on save to seed the freshly-forked
	 * custom profile as the active one + sync to the DE1 when the user
	 * edited the loaded profile (which forks because built-ins are
	 * read-only). `null` while the core is loading.
	 */
	const appCtx = getCremaAppContext();
	const app = $derived(appCtx().app);

	/**
	 * Whether the user has edited the draft since it opened (or since Discard):
	 * from then on {@link baseline} is held. An edit put back keeps it, so ask
	 * {@link dirty} whether there is anything to lose.
	 */
	let touched = $state(false);

	/**
	 * The profile as the library holds it now, as the editor would open on it.
	 * Derived (not synchronised through `$effect`) so it tracks the route
	 * inputs cleanly:
	 *
	 *  - `new` mode: a fresh blank custom profile.
	 *  - `edit` mode, library not yet loaded: `undefined` (the grid shows a
	 *    loading state).
	 *  - `edit` mode, loaded: the source profile, deep-copied; a built-in or a
	 *    `?duplicate=1` arrival is forked into a fresh custom copy.
	 *  - `edit` mode, unknown id: a blank custom profile (treated as a create).
	 *
	 * Keyed off `store.loaded`, `sourceId` and `duplicateFlag`, and the stored
	 * row itself.
	 */
	const stored = $derived.by<CremaProfile | undefined>(() => {
		if (mode === 'new') return blankProfile();
		if (!store.loaded) return undefined;
		const src = sourceId ? store.get(sourceId) : undefined;
		if (!src) return blankProfile();
		const duplicating = src.source === 'builtin' || duplicateFlag;
		return duplicating
			? duplicateProfile(src)
			: { ...src, segments: src.segments.map((s) => ({ ...s })) };
	});

	/**
	 * The **loaded baseline** — the profile the draft was copied from, before
	 * any edits: {@link stored} while the draft is untouched, then held. So a
	 * write elsewhere meanwhile (a pin, an in-place Quick Save, another tab)
	 * never replaces the edits, and Save merges them onto the stored row field
	 * by field from this base (core `merge_profile_edit`, REVIEW-FINAL-2 N2).
	 */
	let baseline = $state.raw<CremaProfile | undefined>(untrack(() => stored));
	/**
	 * Whether {@link baseline} is the stored custom row itself, so Save updates
	 * it in place (not a fork of a built-in, a `?duplicate=1` copy or a blank).
	 * Held with the baseline: a profile deleted elsewhere while it is being
	 * edited is still an in-place edit, which Save then refuses rather than
	 * adding the profile back.
	 */
	const storedInPlace = $derived(stored != null && sourceId != null && stored.id === sourceId);
	let inPlace = $state(untrack(() => storedInPlace));
	$effect.pre(() => {
		const next = stored;
		const here = storedInPlace;
		if (!touched) {
			baseline = next;
			inPlace = here;
		}
	});

	/**
	 * Whether the editor is saving a *new* library entry rather than updating
	 * one. True for `/profiles/new`, and true when editing a built-in or when
	 * the `?duplicate=1` flag is set — built-ins are read-only, so editing one
	 * forks a custom copy. An unknown id also reads as a create.
	 *
	 * `duplicateDraft()` may flip this true on an in-editor duplicate; that
	 * local override wins until the route inputs change.
	 */
	let isCreateOverride = $state<boolean | null>(null);
	const GONE_MESSAGE = 'This profile was deleted on another tab or device, so these changes can’t be saved.';
	const isCreate = $derived(isCreateOverride ?? !inPlace);

	/**
	 * The editable draft profile. It starts as a `$derived` mirror of the
	 * loaded {@link baseline}; the first edit reassigns it to a plain value
	 * (Svelte 5.25+ permits reassigning a `$derived`), after which the draft is
	 * the editor's own state and no longer tracks the baseline. `discard()`
	 * reassigns it back to a fresh copy of the baseline.
	 */
	let draft = $derived.by<CremaProfile>(() => baseline ?? blankProfile());
	/** Unsaved changes: the draft's values differ from its baseline's (#602). */
	const dirty = $derived(touched && !sameRecord(draft, baseline));
	/**
	 * The explicitly-selected segment id, or `null` to fall back to the
	 * draft's second (or first) segment — see {@link activeSegId}.
	 */
	let selectedSegId = $state<string | null>(null);
	/** The id of the selected segment, highlighted in the curve. */
	const activeSegId = $derived(
		selectedSegId ?? draft.segments[1]?.id ?? draft.segments[0]?.id ?? null
	);
	/** Set once the loaded baseline is resolved, so the grid does not flash. */
	const ready = $derived(baseline != null);

	/** The heading reflects what saving will do. */
	const heading = $derived(
		mode === 'new' ? 'New profile' : isCreate ? 'Duplicate profile' : 'Edit profile'
	);

	/** Tag suggestions — every tag used elsewhere in the library. */
	const tagSuggestions = $derived.by(() => {
		const set = new Set<string>();
		for (const p of store.all) for (const t of p.tags) set.add(t);
		return [...set];
	});

	/** The computed brew ratio for the read-out card. */
	const ratio = $derived(ratioLabel(draft));
	/** Total shot time across the segments. */
	const total = $derived(totalTime(draft.segments));

	/**
	 * The profile's brew temperature is its first step's (the dial's anchor),
	 * and its range keeps every step inside the core's bounds. Editing it
	 * shifts every step by the core, keeping the shape — Decenza's
	 * `applyTemperatureToProfile` — and marks the draft touched; editing
	 * segment 0's own temperature moves it the same way.
	 */
	const brewTemp = $derived(brewTempRange(draft));
	function setBrewTemp(v: number): void {
		draft = effectiveCremaProfile(draft, { brewTemp: v });
		touched = true;
	}

	/** Patch the draft and mark it touched. */
	function patch(p: Partial<CremaProfile>): void {
		draft = { ...draft, ...p };
		touched = true;
	}

	/** Apply a `{ time, target }` patch from the curve editor to one segment. */
	function editSegment(id: string, p: Partial<ProfileSegment>): void {
		draft = {
			...draft,
			segments: draft.segments.map((s) => s.id === id ? { ...s, ...p } : s)
		};
		touched = true;
	}

	/** The DE1 runs at most this many frames (core `MAX_PROFILE_STEPS`). */
	const atStepLimit = $derived(draft.segments.length >= ProfileBounds.MAX_PROFILE_STEPS);
	/** A profile saved before the limit: how many segments to remove (#6 #6). */
	const stepNote = $derived(stepCapNote(draft.segments.length));

	/** Append a new segment after the last one. */
	function addSegment(): void {
		if (atStepLimit) return;
		const last = draft.segments[draft.segments.length - 1];
		const seg: ProfileSegment = {
			id: uid('seg'),
			name: 'New segment',
			mode: last?.mode ?? 'pressure',
			target: last?.target ?? 6,
			ramp: 'smooth',
			time: 6,
			exit: null,
			temp: last?.temp ?? draft.brewTemp,
			tempSensor: last?.tempSensor ?? 'coffee',
			volumeLimitMl: 0,
			limiter: null
		};
		draft = { ...draft, segments: [...draft.segments, seg] };
		selectedSegId = seg.id;
		touched = true;
	}

	/** Delete a segment (the profile keeps at least one). */
	function deleteSegment(id: string): void {
		if (draft.segments.length <= 1) return;
		draft = { ...draft, segments: draft.segments.filter((s) => s.id !== id) };
		if (activeSegId === id) selectedSegId = draft.segments[0]?.id ?? null;
		touched = true;
	}

	/**
	 * Move a segment to a new position, sliding the rest along — drives both
	 * drag-to-reorder and the editable row number. `toIndex` is clamped to the
	 * valid range, so setting a segment to position N simply lands it at N.
	 */
	function moveSegment(id: string, toIndex: number): void {
		const segs = [...draft.segments];
		const from = segs.findIndex((s) => s.id === id);
		if (from < 0) return;
		const to = Math.max(0, Math.min(segs.length - 1, Math.trunc(toIndex)));
		if (to === from) return;
		const [moved] = segs.splice(from, 1);
		segs.splice(to, 0, moved);
		draft = { ...draft, segments: segs };
		touched = true;
	}

	/** Reset the segments to a fresh default list. */
	function resetSegments(): void {
		const fresh = blankProfile().segments;
		draft = { ...draft, segments: fresh };
		selectedSegId = fresh[1]?.id ?? fresh[0].id;
		touched = true;
	}

	/**
	 * Save the draft to the library and return to wherever the user came
	 * from (Brew or Profiles per `returnPath`).
	 *
	 * Persistence is unconditional — a custom profile is updated in place,
	 * a built-in / `?duplicate=1` arrival forks into a fresh custom
	 * profile (built-ins are read-only). Whether it loads is the core's
	 * `save_load_plan` for the {@link origin} and what runs now (#646, #611):
	 *
	 *  - **From Brew:** the user opened Edit on the *loaded* profile, so the
	 *    saved one (a fork included) becomes the active one and goes to the
	 *    DE1 — unless a shot or a guided brew holds the pick: then it is
	 *    saved, and the message offers "Load now" with the lock's note.
	 *  - **From the library:** the user is curating. Save persists, the
	 *    active profile is unchanged, and the message offers "Load now".
	 */
	function save(): void {
		// Deleted elsewhere while open (another tab or device): Save doesn't add
		// it back, as the bag editor refuses for a deleted bag.
		if (!isCreate && !store.get(draft.id)) {
			toast.error(GONE_MESSAGE);
			return;
		}
		const toSave: CremaProfile = isCreate
			? {
					...draft,
					// Profile ids are UUID v7 strings — `blankProfile` /
					// `duplicateProfile` already mint one via
					// `newProfileId()` (the wasm bridge over the Rust
					// `de1_domain::new_profile_id`), so this `||` is just
					// belt-and-braces against an empty draft id.
					id: draft.id || newProfileId(),
					source: 'custom'
				}
			: merged(draft);
		store.save(toSave);
		const plan = loadSaved(toSave.id, toSave.name, origin);
		if (!plan.load && plan.offerLoadNow && store.activeId !== toSave.id) showSaved(toSave.name, toSave.id, plan);
		// The active profile changed: it is the core's desired profile again,
		// and the core's profile sync puts the edited bytes on the DE1.
		if (app && store.activeId === toSave.id) void app.setDesiredProfile(toSave);
		touched = false;
		void goto(returnPath);
	}

	/**
	 * An in-place Save: the user's changes (the draft against its
	 * {@link baseline}) onto the profile as stored now, field by field (core
	 * `merge_profile_edit`), so a change made elsewhere meanwhile survives.
	 */
	function merged(edited: CremaProfile): CremaProfile {
		const current = store.get(edited.id);
		if (!current || current.source !== 'custom' || !baseline) return edited;
		try {
			return mergeProfileEdit(baseline, edited, current);
		} catch (e) {
			// A row the core can't read: the whole draft, as before the merge.
			console.warn('[Crema] profile merge failed; saving the draft as is', e);
			return edited;
		}
	}

	/** Discard edits — revert the draft to its loaded baseline. */
	async function discard(): Promise<void> {
		if (dirty && !await confirmDiscardChanges()) return;

		const base = baseline ?? blankProfile();
		draft = { ...base, segments: base.segments.map((s) => ({ ...s })) };
		isCreateOverride = null;
		selectedSegId = null;
		touched = false;
	}

	/** Duplicate the current draft into a brand-new profile draft. */
	function duplicateDraft(): void {
		draft = duplicateProfile(draft);
		isCreateOverride = true;
		touched = true;
	}

	/**
	 * Leaving any other way than Save, Back or Discard (the rail, a tab, a
	 * link, a reload) asks first too (FINAL S6), as the bag editor does.
	 */
	const guard = guardUnsavedChanges(() => dirty);

	/** Back to wherever the user came from (Brew or Profiles per `returnPath`). */
	async function back(): Promise<void> {
		if (dirty && !await confirmDiscardChanges()) return;

		guard.release();
		void goto(returnPath);
	}

	// Android's editor bar replaces the top bar at phone width. Discard and
	// Duplicate ride a ⋮ sheet: the bar has no room for three worded actions.
	let phoneMenuOpen = $state(false);
	usePhoneBar(() =>
		phoneLayout.current
			? {
					title: draft.name || 'Untitled profile',
					back: { label: 'Back to Profiles', onBack: () => void back(), breadcrumb: heading },
					actions: [
						{
							id: 'more',
							label: 'More editor actions',
							icon: DotsThreeVerticalIcon,
							haspopup: 'dialog',
							onclick: () => (phoneMenuOpen = true)
						},
						{ id: 'save', label: 'Save profile', text: 'Save', primary: true, onclick: save }
					]
				}
			: {}
	);
	const phoneMenuItems = $derived<OverflowItem[]>([
		{ id: 'duplicate', icon: CopyIcon, label: 'Duplicate', onclick: duplicateDraft },
		{
			id: 'discard',
			icon: ArrowCounterClockwiseIcon,
			label: 'Discard changes',
			sub: dirty ? undefined : 'No changes yet.',
			disabled: !dirty,
			onclick: () => void discard()
		}
	]);

	const roastOptions: Roast[] = ['light', 'medium', 'dark'];
	/**
	 * Beverage-type choices in editor-friendly order. Matches the v2
	 * contract enum (Espresso/Calibrate/Cleaning/Manual/Pourover); the
	 * UI shows them lower-cased to align with the wire spelling.
	 */
	const beverageTypeOptions: BeverageType[] = [
		'espresso',
		'pourover',
		'manual',
		'cleaning',
		'calibrate'
	];
	/** The editor's ranges, from the core's table (F8): they apply when a
	 *  field is edited; a stored value outside them shows as it is. */
	const eb = profileEditorBounds();
	/** The ratio stepper's range: the core's profile-editor ratio (#662), up
	 *  to a filter's 1:17, so a mistyped ratio can't ask for a huge cup. */
	const ratioBounds = profileEditorBounds().ratio;
	/** The profile holds its yield as dose × ratio. */
	const draftRatio = $derived(draft.yieldMode === YieldMode.Ratio);
	/** The profile's own yield target, as the core reads it. */
	const draftTarget = $derived<YieldTarget>(
		draftRatio
			? { mode: 'ratio', value: draft.targetRatio ?? 0 }
			: { mode: 'grams', value: draft.yieldOut }
	);
	/** The grams the core resolves for the draft (ratio mode's "= 37.2 g"). */
	const draftYieldG = $derived(
		(
			JSON.parse(
				resolveYieldGJson(
					JSON.stringify({ target: draftTarget, doseG: draft.dose, fallbackG: draft.yieldOut })
				)
			) as { yieldG: number }
		).yieldG
	);
	/**
	 * The `g | 1:x` toggle (#662): the profile's own mode. Switching keeps
	 * the number, by the core's rule (`switch_yield_mode`).
	 */
	function setYieldMode(mode: string): void {
		if (mode === draftTarget.mode) return;
		const { target } = JSON.parse(
			switchYieldModeJson(
				JSON.stringify({ target: draftTarget, doseG: draft.dose, fallbackG: draft.yieldOut })
			)
		) as { target: YieldTarget };
		if (target.mode === 'ratio') patch({ yieldMode: 'ratio', targetRatio: target.value });
		else patch({ yieldMode: 'grams', yieldOut: target.value, targetRatio: 0 });
	}
	const yieldToggle = $derived({
		options: [
			{ id: YieldMode.Grams, label: 'g' },
			{ id: YieldMode.Ratio, label: '1:x' }
		],
		value: draftTarget.mode,
		onChange: setYieldMode
	});
</script>

<svelte:head>
	<title>Crema — {heading}</title>
</svelte:head>

<div class="pe-page">
	<!-- Top bar -->
	{#if !phoneLayout.current}
	<div class="pe-topbar">
		<div class="pe-topbar-l">
			<button class="pe-back" onclick={back}>
				<ArrowLeftIcon aria-hidden="true" /> Profiles
			</button>
			<div class="pe-trail">
				<span class="t-eyebrow" style="color:var(--fg-muted)">{heading}</span>
			</div>
		</div>
		<div class="pe-topbar-r">
			<button class="pe-btn-text" disabled={!dirty} onclick={discard}>
				Discard changes
			</button>
			<button class="pp-btn pp-btn-secondary" onclick={duplicateDraft}>
				<CopyIcon aria-hidden="true" /> Duplicate
			</button>
			<button class="pp-btn pp-btn-primary" onclick={save}>
				<CheckIcon aria-hidden="true" /> Save profile
			</button>
		</div>
	</div>
	{/if}

	{#if !ready}
		<div class="pe-loading">Loading profile…</div>
	{:else}
		<div class="pe-body">
			<!-- Left column — metadata + params -->
			<div class="pe-left">
				<input
					class="pe-name"
					value={draft.name}
					placeholder="Untitled profile"
					oninput={(e) => patch({ name: e.currentTarget.value })}
				/>

				<div class="pe-section">
					<div class="pe-field">
						<label class="t-eyebrow" for="pe-author">Author</label>
						<input
							id="pe-author"
							class="pe-input"
							type="text"
							value={draft.author}
							placeholder="Who designed this profile?"
							oninput={(e) => patch({ author: e.currentTarget.value })}
						/>
					</div>
					<div class="pe-field">
						<label class="t-eyebrow" for="pe-notes">Notes</label>
						<textarea
							id="pe-notes"
							class="pe-input pe-textarea"
							rows={3}
							value={draft.notes}
							placeholder="What's this profile for?"
							oninput={(e) => patch({ notes: e.currentTarget.value })}
						></textarea>
					</div>
					<div class="pe-field">
						<span class="t-eyebrow">Roast</span>
						<div class="pe-tags">
							{#each roastOptions as r (r)}
								<button
									class="pe-tag"
									class:is-active={draft.roast === r}
									onclick={() => patch({ roast: draft.roast === r ? null : r })}
									>{r}</button
								>
							{/each}
						</div>
					</div>
					<div class="pe-field">
						<!-- Beverage type — espresso is the default and the only
						     one most users will pick; the others are utility
						     profile categories (calibration, cleaning, manual
						     control, pour-over) that the v2 contract codifies. -->
						<span class="t-eyebrow">Beverage type</span>
						<div class="pe-tags">
							{#each beverageTypeOptions as bt (bt)}
								<button
									class="pe-tag"
									class:is-active={draft.beverageType === bt}
									onclick={() => patch({ beverageType: bt })}>{bt}</button
								>
							{/each}
						</div>
					</div>
					<div class="pe-field">
						<span class="t-eyebrow">Tags</span>
						<TagInput
							tags={draft.tags}
							suggestions={tagSuggestions}
							onChange={(tags) => patch({ tags })}
						/>
					</div>
					<button
						class="pe-pin"
						type="button"
						onclick={() => patch({ pinned: !draft.pinned })}
					>
						<span class="qmini-tog" class:on={draft.pinned}></span>
						<span>Pin to favorites strip in Quick Controls</span>
					</button>
				</div>

				<div class="pe-section">
					<div class="pe-section-title">Targets</div>
					<div class="pe-grid">
						<PeNumber
							label="Dose"
							value={draft.dose}
							step={eb.doseG.step}
							dimension="weight"
							min={eb.doseG.min}
							max={eb.doseG.max}
							onChange={(v) => patch({ dose: v })}
						/>
						{#if draftRatio}
							<PeNumber
								label="Yield"
								toggle={yieldToggle}
								value={draft.targetRatio ?? 0}
								step={ratioBounds.step}
								min={ratioBounds.min}
								max={ratioBounds.max}
								valuePrefix="1:"
								note={`= ${formatWeight(draftYieldG, settings.current.weightUnit)}`}
								onChange={(v) => patch({ targetRatio: v })}
							/>
						{:else}
							<PeNumber
								label="Yield"
								toggle={yieldToggle}
								value={draft.yieldOut}
								step={eb.yieldG.step}
								dimension="weight"
								min={eb.yieldG.min}
								max={eb.yieldG.max}
								onChange={(v) => patch({ yieldOut: v })}
								dot
								dotOn={draft.yieldOut > 0}
								onDot={() =>
									patch({
										yieldOut: draft.yieldOut > 0 ? 0 : (draft.dose || 18) * 2
									})}
							/>
						{/if}
						<PeNumber
							label="Brew temp"
							value={brewTemp.anchor}
							step={0.5}
							dimension="temp"
							min={brewTemp.min}
							max={brewTemp.max}
							onChange={setBrewTemp}
						/>
						<div class="pe-readout">
							<div class="pe-readout-head">
								<div class="t-eyebrow">Ratio</div>
								<span class="pe-readout-sub">computed</span>
							</div>
							<div class="pe-readout-val">{ratio}</div>
						</div>
					</div>
				</div>

				<div class="pe-section">
					<div class="pe-section-title">Limits</div>
					<div class="pe-grid">
						<PeNumber
							label="Max total volume"
							value={draft.maxTotalVolumeMl}
							step={eb.maxTotalVolumeMl.step}
							dimension="volume"
							min={eb.maxTotalVolumeMl.min}
							max={eb.maxTotalVolumeMl.max}
							digits={0}
							onChange={(v) => patch({ maxTotalVolumeMl: Math.round(v) })}
							dot
							dotOn={draft.maxTotalVolumeMl > 0}
							onDot={() =>
								patch({ maxTotalVolumeMl: draft.maxTotalVolumeMl > 0 ? 0 : 50 })}
						/>
						<PeNumber
							label="Preinfuse steps"
							value={draft.preinfuseStepCount}
							step={1}
							unit=""
							min={0}
							max={draft.segments.length}
							digits={0}
							onChange={(v) => patch({ preinfuseStepCount: Math.round(v) })}
							dot
							dotOn={draft.preinfuseStepCount > 0}
							onDot={() =>
								patch({
									preinfuseStepCount: draft.preinfuseStepCount > 0 ? 0 : 1
								})}
						/>
						<!-- Tank temperature — advanced v2-only field. 0 means
						     "no override" (the firmware keeps its current
						     setpoint). Setting a non-zero value writes the tank
						     setpoint at profile-load time. Most users leave it
						     at 0. -->
						<PeNumber
							label="Tank temp"
							value={draft.tankTemperatureC}
							step={eb.tankTempC.step}
							dimension="temp"
							min={eb.tankTempC.min}
							max={eb.tankTempC.max}
							digits={0}
							onChange={(v) => patch({ tankTemperatureC: Math.round(v) })}
							dot
							dotOn={draft.tankTemperatureC > 0}
							onDot={() =>
								patch({
									tankTemperatureC: draft.tankTemperatureC > 0 ? 0 : 92
								})}
						/>
					</div>
				</div>

				<!--
					"Stop on weight" and "Auto-tare on start" are global app
					preferences now (Settings → Brew defaults → Shot behaviour),
					mirrored in the Quick Controls. The recipe target weight
					itself lives on the Yield field above — set its dot to off
					(or stepper to 0) to mark the profile as "no SAW target."
				-->

			</div>

			<!-- Right column — curve editor -->
			<div class="pe-right">
				<div class="pe-section">
					<div class="pe-section-head">
						<div>
							<div class="pe-section-title">Pressure profile</div>
							<div class="pe-section-sub">
								{draft.segments.length} segments · {total}s total · drag the dots or
								edit the rows below
							</div>
						</div>
						<div class="pe-section-actions">
							<button class="pe-btn-ghost" onclick={resetSegments}>
								<ArrowCounterClockwiseIcon aria-hidden="true" /> Reset
							</button>
						</div>
					</div>
					<ProfileCurveEditor
						segments={draft.segments}
						activeSegId={activeSegId}
						onSelect={(id) => selectedSegId = id}
						onEdit={editSegment}
					/>
				</div>

				<div class="pe-section">
					<div class="pe-section-head">
						<div class="pe-section-title">Segments</div>
						<button
							class="pe-btn-ghost"
							onclick={addSegment}
							disabled={atStepLimit}
							title={atStepLimit
								? `The DE1 runs at most ${ProfileBounds.MAX_PROFILE_STEPS} segments`
								: undefined}
						>
							<PlusIcon aria-hidden="true" /> Add segment
						</button>
					</div>
					{#if stepNote}
						<p class="pe-step-cap" role="alert">{stepNote}</p>
					{/if}
					<!-- Every per-segment field — including the exit condition and
					     the limiter — lives on a single (wide) `SegmentRow`. The
					     row outgrows a narrow viewport, so the list scrolls
					     horizontally rather than crushing its columns. -->
					<div class="pe-segs">
						{#each draft.segments as seg, i (seg.id)}
							<SegmentRow
								seg={seg}
								index={i}
								count={draft.segments.length}
								active={activeSegId === seg.id}
								onSelect={() => selectedSegId = seg.id}
								onEdit={(p) => editSegment(seg.id, p)}
								onDelete={() => deleteSegment(seg.id)}
								onReorder={moveSegment}
							/>
						{/each}
					</div>
				</div>
			</div>
		</div>
	{/if}
</div>

{#if phoneLayout.current}
	<PhoneOverflowSheet
		open={phoneMenuOpen}
		title={draft.name || 'Untitled profile'}
		items={phoneMenuItems}
		onClose={() => (phoneMenuOpen = false)}
	/>
{/if}


<style>
	.pe-page {
		background: var(--bg-page);
		color: var(--fg-1);
		display: flex;
		flex-direction: column;
		min-height: 100vh;
	}

	/* Top bar */
	.pe-topbar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		/* Shared page-header rhythm — see --page-pad-* in app.css — so the
		   header sits where every other route's does (no jump on navigation). */
		padding: var(--page-pad-top) var(--page-pad-x) 18px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.05);
		flex: 0 0 auto;
		gap: 16px;
	}
	.pe-topbar-l {
		display: flex;
		align-items: center;
		gap: 16px;
	}
	.pe-back {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-pill);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 12px;
		padding: 7px 14px;
		cursor: pointer;
	}
	.pe-back:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.pe-back :global(svg) {
		font-size: 13px;
	}
	.pe-topbar-r {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.pe-btn-text {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-family: var(--font-sans);
		font-size: 12px;
		cursor: pointer;
		padding: 8px 10px;
	}
	.pe-btn-text:hover:not(:disabled) {
		color: var(--fg-1);
	}
	.pe-btn-text:disabled {
		opacity: 0.4;
		cursor: not-allowed;
	}

	/* Shared pill buttons (mirrors the library page's .pp-btn) */
	.pp-btn {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		padding: 9px 16px;
		border-radius: var(--radius-pill);
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 500;
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
		border: 1px solid transparent;
		white-space: nowrap;
	}
	.pp-btn :global(svg) {
		font-size: 14px;
	}
	.pp-btn-secondary {
		background: rgba(var(--tint-rgb), 0.04);
		border-color: rgba(var(--tint-rgb), 0.1);
		color: var(--fg-1);
	}
	.pp-btn-secondary:hover {
		background: rgba(var(--tint-rgb), 0.07);
	}
	.pp-btn-primary {
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
	}
	.pp-btn-primary:hover {
		background: var(--copper-600);
	}

	.pe-loading {
		padding: 60px 32px;
		color: var(--fg-muted);
		font-family: var(--font-sans);
		font-size: 14px;
	}

	/* Body */
	.pe-body {
		display: grid;
		grid-template-columns: 440px 1fr;
		flex: 1 1 auto;
	}
	/* Tablet landscape and narrower — the two editor panes stack vertically. */
	@media (max-width: 980px) {
		.pe-body {
			grid-template-columns: minmax(0, 1fr);
		}
		.pe-left {
			border-right: 0 !important;
			border-bottom: 1px solid rgba(var(--tint-rgb), 0.05);
		}
	}

	/* Tablet portrait — the fixed-width readout pair becomes fluid so it fills
	   the now full-width pane instead of leaving a gap. */
	@media (max-width: 820px) {
		.pe-grid {
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		}
	}
	/* Phone: the actions wrap under the back button, Save stays on screen. */
	@media (max-width: 600px) {
		.pe-topbar {
			flex-wrap: wrap;
			row-gap: 12px;
		}
		.pe-topbar-r {
			flex-wrap: wrap;
			margin-left: auto;
		}
	}
	.pe-left {
		padding: 28px var(--page-pad-x);
		border-right: 1px solid rgba(var(--tint-rgb), 0.05);
		display: flex;
		flex-direction: column;
		gap: 28px;
	}
	.pe-right {
		padding: 28px var(--page-pad-x);
		display: flex;
		flex-direction: column;
		gap: 22px;
		min-width: 0;
	}

	.pe-name {
		background: transparent;
		border: 0;
		outline: 0;
		border-bottom: 1px solid transparent;
		font-family: var(--font-serif);
		font-size: 26px;
		letter-spacing: -0.015em;
		line-height: 1.2;
		color: var(--fg-1);
		padding: 4px 0 8px;
		width: 100%;
		min-width: 0;
		transition: border-color var(--dur-1) var(--ease);
	}
	.pe-name:hover {
		border-bottom-color: rgba(var(--tint-rgb), 0.1);
	}
	.pe-name:focus {
		border-bottom-color: var(--copper-500);
	}
	.pe-name::placeholder {
		color: var(--fg-muted);
	}

	/* Section */
	.pe-section {
		display: flex;
		flex-direction: column;
		gap: 14px;
	}
	.pe-section-head {
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 16px;
	}
	.pe-section-title {
		font-family: var(--font-serif);
		font-size: 18px;
		letter-spacing: -0.01em;
		color: var(--fg-1);
	}
	.pe-section-sub {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-muted);
		margin-top: 2px;
	}
	.pe-section-actions {
		display: flex;
		gap: 6px;
	}

	/* Field */
	.pe-field {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.pe-field :global(.t-eyebrow) {
		color: var(--fg-muted);
	}
	.pe-input {
		background: rgba(var(--tint-rgb), 0.03);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-sm);
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
		padding: 9px 12px;
		outline: 0;
		transition: border-color var(--dur-1) var(--ease);
	}
	.pe-input:focus {
		border-color: rgba(var(--tint-rgb), 0.25);
	}
	.pe-textarea {
		resize: vertical;
		min-height: 60px;
		line-height: 1.5;
	}

	.pe-tags {
		display: flex;
		gap: 6px;
		/* Allow chip rows with more than ~3 options (beverage type:
		   espresso/pourover/manual/cleaning/calibrate) to wrap rather
		   than overflow the metadata column. */
		flex-wrap: wrap;
	}
	.pe-tag {
		/* Size to content; the wrap rule above handles overflow. (Earlier
		   `flex: 1 1 0` forced equal-width chips, which clipped 5-option
		   rows in narrow columns.) */
		flex: 0 0 auto;
		padding: 6px 9px;
		background: rgba(var(--tint-rgb), 0.03);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-sm);
		color: rgba(var(--tint-rgb), 0.7);
		font-family: var(--font-sans);
		font-size: 10.5px;
		text-transform: uppercase;
		letter-spacing: var(--track-allcaps);
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
	}
	.pe-tag:hover {
		background: rgba(var(--tint-rgb), 0.06);
	}
	.pe-tag.is-active {
		background: var(--copper-500);
		border-color: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
	}

	.pe-pin {
		display: flex;
		align-items: flex-start;
		gap: 10px;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
		cursor: pointer;
		padding: 4px 0;
		background: transparent;
		border: 0;
		text-align: left;
		width: 100%;
	}
	.pe-pin .qmini-tog {
		margin-top: 1px;
		flex: 0 0 30px;
	}

	/* Number grid — fixed 175px columns (not `1fr`). `1fr` is really
	   `minmax(auto, 1fr)`, so a long nowrap label like "Max total volume"
	   widens its track and shifts the gutter; fixed columns keep every box
	   the same width and the column gutter at the same X in every section.
	   175 + 10 + 175 = 360 = the `.pe-left` content width. */
	.pe-grid {
		display: grid;
		grid-template-columns: 175px 175px;
		gap: 10px;
	}
	/* The Ratio read-out matches a `.pe-num` box: same padding and gap, an
	   eyebrow row on top, a value the height of a stepper's −/+ bar below.
	   "computed" rides the top-right of the eyebrow row so the box is two
	   rows tall, like the steppers — not three. */
	.pe-readout {
		display: flex;
		flex-direction: column;
		gap: 6px;
		/* Same fixed height as `.pe-num`, so every box in the Targets and
		   Limits grids is identical regardless of its grid row. */
		height: 76px;
		box-sizing: border-box;
		padding: 12px;
		background: rgba(var(--tint-rgb), 0.03);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-sm);
	}
	.pe-readout-head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 8px;
	}
	.pe-readout :global(.t-eyebrow) {
		color: var(--fg-muted);
		font-size: 10px;
		letter-spacing: 0.04em;
		white-space: nowrap;
	}
	.pe-readout-val {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 22px;
		color: var(--fg-accent);
		font-weight: 500;
		min-height: 28px;
		display: flex;
		align-items: center;
	}
	.pe-readout-sub {
		font-family: var(--font-sans);
		font-size: 9px;
		color: var(--fg-muted);
		text-transform: uppercase;
		letter-spacing: 0.04em;
		white-space: nowrap;
	}

	/* Segments list — the wide single-row segments scroll horizontally so a
	   wide row never breaks the page layout. */
	.pe-segs {
		display: flex;
		flex-direction: column;
		gap: 6px;
		overflow-x: auto;
	}

	/* Ghost button */
	.pe-btn-ghost {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		background: transparent;
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-pill);
		padding: 6px 12px;
		color: rgba(var(--tint-rgb), 0.7);
		font-family: var(--font-sans);
		font-size: 11px;
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
	}
	.pe-btn-ghost:hover {
		color: var(--fg-1);
		border-color: rgba(var(--tint-rgb), 0.18);
	}
	.pe-btn-ghost :global(svg) {
		font-size: 13px;
	}
	.pe-step-cap {
		margin: 0 0 8px;
		font-size: 13px;
		color: var(--warning);
	}
</style>
