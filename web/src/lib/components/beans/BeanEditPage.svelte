<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import ArchiveIcon from 'phosphor-svelte/lib/ArchiveIcon';
	import ArrowLeftIcon from 'phosphor-svelte/lib/ArrowLeftIcon';
	import CheckCircleIcon from 'phosphor-svelte/lib/CheckCircleIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import DropHalfIcon from 'phosphor-svelte/lib/DropHalfIcon';
	import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
	import StarIcon from 'phosphor-svelte/lib/StarIcon';
	import { scrollBehavior } from '#lib/a11y/motion.js';
	/**
	 * `BeanEditPage` — full-page bean editor. Replaces the old drawer-style
	 * `BeanEditor` for both create and edit flows. Layout follows the
	 * design's `BeanEditPage.svelte`:
	 *
	 *   ┌─ topbar: ← Beans · eyebrow · title · Cancel / Save ─────┐
	 *   ├─ left rail: photo drop placeholder + section TOC      ├─ right: form blocks
	 *
	 * Each form block is a `StGroup`-style heading + label/control rows.
	 * Roast level uses the design's `RoastSlider` (1-10 with band labels
	 * underneath). Everything else uses Crema primitives:
	 *
	 * - `QuickStepper`     for grams (bag size, remaining).
	 * - native `<select>` for the mix / origin processing dropdowns.
	 * - `StToggle`    for the boolean flags (decaf, favourite, frozen).
	 * - `TagInput`    (the one used by /profiles) for tags.
	 * - `RoasterAutocomplete` for roaster (existing component, kept).
	 *
	 * Both create and edit flows go through this one component, and both
	 * hold a local draft: nothing reaches the library until Save, and Cancel
	 * discards it (save-boundaries review F2, Android parity). An existing
	 * bag's Save applies only the fields the user changed onto the bag as it
	 * is now (`mergeBeanEdit`, the core's three-way merge), so a shot's debit
	 * or a sync during the edit stands. Leaving with unsaved changes asks
	 * first. The Active switch is a selection, not a field: it applies at once.
	 */
	import { onDestroy, tick, untrack } from 'svelte';
	import { getProfileStore } from '#lib/profiles/index.js';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { ResolvedPathname } from '$app/types';
	import { leaveEditor, toQuery } from '#lib/beans/editor-nav.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import {
		getBeanStore,
		getBeanImageStore,
		beanImageStoredRef,
		beanImageDraftRefFor,
		mergeBeanEdit,
		editedRemaining,
		daysOffRoast,
		roastBand5,
		roasterMarkTone,
		blankBean,
		setBeanFrozen,
		type Bean,
		type Roaster, activateBean, selectGrinder } from '#lib/bean/index.js';
	import { bagsOf } from '#lib/bean/store.svelte.js';
	import { getHistoryStore } from '#lib/history/index.js';
	import { BAG_NOT_SET, setBags } from '#lib/history/history-bags.js';
	import BeanImage from './BeanImage.svelte';
	import BeanDeleteSplit from './BeanDeleteSplit.svelte';
	import BagGrindsEditor from './BagGrindsEditor.svelte';
	import { bagGrindsToFix, type Grinder } from '#lib/bean/grinder.js';
	import QuickStepper from '#lib/components/brew/QuickStepper.svelte';
	import StToggle from '#lib/components/settings/StToggle.svelte';
	import RoasterAutocomplete from './RoasterAutocomplete.svelte';
	import CatalogueSearch from './CatalogueSearch.svelte';
	import {
		catalogueFillStatus,
		pickedRoasterRow,
		runCataloguePick,
		type CatalogueCoffeeBag,
		type CataloguePickInput,
		type CataloguePickRoaster,
		type CatalogueRoaster
	} from '#lib/bean/catalogue.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { useVisualizerConnection } from '#lib/visualizer/useVisualizerConnection.svelte.js';
	import TagInput from '#lib/components/profiles/TagInput.svelte';
	import RoastSlider from './RoastSlider.svelte';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { confirmDiscardChanges, guardUnsavedChanges, sameRecord } from '#lib/beans/unsaved-guard.js';

	let {
		bean,
		isNew = false,
		tagSuggestions = []
	}: {
		bean: Bean;
		isNew?: boolean;
		tagSuggestions?: string[];
	} = $props();

	/** Id prefix for the label / description / error wiring of every row
	 *  (cohort review 07 #6): each field is named by its row label. */
	const uid = $props.id();

	const library = getBeanStore();

	/** The editor deleted this bag itself (its own exit navigates). */
	let deletedHere = false;
	/**
	 * The bag was deleted elsewhere (another tab, a sync) while it is open
	 * (REVIEW-497 P4): the draft stays on screen, a note says it can't be
	 * saved, and Save says so instead of leaving without a word.
	 */
	const gone = $derived(!isNew && library.getBean(bean.id) == null && !deletedHere);
	const GONE_MESSAGE = 'This bag was deleted on another tab or device, so these changes can’t be saved.';

	// ── Draft state (both modes) ───────────────────────────────────────
	/** The bag as the editor opened on it: what Save measures the edits from. */
	const base: Bean = untrack(() => JSON.parse(JSON.stringify(bean)) as Bean);
	let draftRecord = $state<Bean>(
		untrack(() => ({ ...bean, origin: { ...bean.origin }, tags: [...bean.tags] }))
	);
	const current: Bean = $derived(draftRecord);

	// ── Linked profile (bean → profile auto-load) ────────────────────────
	const profileStore = getProfileStore();
	// The built-in library loads lazily (wasm) — kick it so the select has
	// options even when this editor is the first profile consumer.
	void profileStore.ensureLoaded();
	/** All loadable profiles for the Linked-profile select. */
	const profileOptions = $derived(profileStore.all.map((p) => ({ id: p.id, name: p.name })));
	/** The select's value — '' for none. */
	const linkedProfileValue = $derived(current.linkedProfileId ?? '');
	/** Dangling link (profile deleted / device-local import) — keep it
	 *  selectable so the user sees it and can clear it. */
	const linkedMissing = $derived(
		current.linkedProfileId != null && !profileStore.all.some((p) => p.id === current.linkedProfileId)
	);

	// Roaster + autocomplete state.
	const initialRoaster = untrack(() =>
		bean.roasterId ? library.getRoaster(bean.roasterId) : null
	);
	const initialRoasterName = initialRoaster?.name ?? '';
	let resolvedRoaster = $state<Roaster | null>(initialRoaster);
	let roasterName = $state(initialRoasterName);
	/** A catalogue pick's roaster, written at Save (as a typed name is) if
	 *  the roaster input still names it. */
	let pendingRoaster = $state<CataloguePickRoaster | null>(null);

	const mt = $derived(roasterMarkTone(resolvedRoaster));

	// ── Bag photo (IndexedDB blob via `Bean.imageRef`) ─────────────────
	// Display is handled by <BeanImage>; this component owns the
	// upload + remove side. `hasPhoto` mirrors `current.imageRef` so
	// template copy and the Remove button gate on it without
	// duplicating the optional-chain.
	const imageStore = getBeanImageStore();
	const hasPhoto = $derived(current.imageRef != null);
	let photoUploading = $state(false);
	let photoError = $state<string | null>(null);
	/** Photos picked here, each under its own ref: the bag's photo stays as it
	 *  is until Save, and the ones nothing points at are dropped after. */
	const pickedPhotoRefs: string[] = [];
	/** Save stored the draft: the teardown leaves its photo alone. */
	let saved = false;

	/** Delete the blobs among `refs` no bag in the library points at. */
	function dropUnusedPhotos(refs: readonly (string | null | undefined)[]): void {
		const key = (ref: string | null | undefined) => (ref ? beanImageStoredRef(ref) : null);
		for (const ref of new Set(refs.map(key))) {
			if (ref == null || library.beans.some((b) => key(b.imageRef) === ref)) continue;
			void imageStore.delete(ref).catch(() => {});
		}
	}

	// Left without Save (Cancel, Back, Delete): the photos picked here go.
	onDestroy(() => {
		if (!saved) dropUnusedPhotos(pickedPhotoRefs);
	});

	async function onPhotoPicked(event: Event): Promise<void> {
		const input = event.currentTarget as HTMLInputElement;
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		photoError = null;
		photoUploading = true;
		try {
			const ref = beanImageDraftRefFor(current.id);
			await imageStore.put(ref, file);
			pickedPhotoRefs.push(ref);
			patch({ imageRef: ref });
		} catch (e) {
			photoError =
				e instanceof Error ? e.message : 'Could not save the photo.';
		} finally {
			photoUploading = false;
		}
	}

	function removePhoto(): void {
		if (!current.imageRef) return;
		photoError = null;
		// The blob goes at Save (or stays, on Cancel).
		patch({ imageRef: null });
	}

	// ── Derived display values ─────────────────────────────────────────
	const days = $derived(daysOffRoast(current.roastedOn));

	// ── Active (#624) ─────────────────────────────────────────────────
	/** The bag was Brew's when the editor opened. */
	const wasActive = untrack(() => !isNew && library.activeBeanId === bean.id);
	/** The Active toggle: part of the draft, applied on Save like every other field. */
	let activeDraft = $state(wasActive);

	// ── Patch the draft ───────────────────────────────────────────────
	function patch(p: Partial<Bean>): void {
		draftRecord = { ...draftRecord, ...p };
	}

	// ── Remaining (REVIEW-CORE H6) ─────────────────────────────────────
	/** The user set Remaining here: their value stands. */
	let remainingTouched = $state(false);
	/**
	 * Remaining as shown and saved, by the core's rule (`edited_remaining`):
	 * a new bag, or one given its first size, starts full at that size; any
	 * other bag keeps what it has left, so a resize never refills one
	 * that ran out (GEN2: nor resets a half-used one). Save leaves it to the
	 * stored bag's (its debits) unless it changed here.
	 */
	const shownRemaining = $derived(
		editedRemaining(isNew ? null : base, current.bagSize, current.remaining, remainingTouched)
	);

	function setRemaining(n: number): void {
		remainingTouched = true;
		patch({ remaining: n });
	}

	// ── Grinders the Add box staged (FINAL S7) ─────────────────────────
	/**
	 * Grinders picked in "Add a grinder" that aren't stored yet (new, or
	 * archived ones brought back). Save writes those the bag keeps a row
	 * for; Cancel drops them, so Devices and Brew change only on Save.
	 */
	let stagedGrinders = $state.raw<Grinder[]>([]);

	/** At Save, after the bag: the staged grinders, and the grinder pick when none was active. */
	function saveStaged(bag: Bean): void {
		const pick = library.saveStagedGrinders(stagedGrinders, bag);
		if (pick !== null) void selectGrinder(pick);
	}

	function setOrigin(field: keyof Bean['origin'], value: string): void {
		const next = value.trim() ? value : null;
		patch({ origin: { ...current.origin, [field]: next } });
	}

	function setTags(next: string[]): void {
		patch({ tags: next });
	}

	function setRoasterNameInput(v: string): void {
		roasterName = v;
		if (!v.trim()) resolvedRoaster = null;
	}

	function onRoasterResolve(r: Roaster | null): void {
		resolvedRoaster = r;
	}

	/** The roaster the editor names now differs from the one it opened on. */
	const roasterTouched = $derived(
		pendingRoaster !== null ||
			roasterName !== initialRoasterName ||
			(resolvedRoaster?.id ?? null) !== (initialRoaster?.id ?? null)
	);

	/** At Save: the roaster the input names — the held catalogue pick, the
	 *  picked row, or one found or created by name; `null` for none. */
	function roasterForSave(): Roaster | null {
		const picked = commitPendingRoaster();
		if (picked) return picked;
		const typed = roasterName.trim();
		if (!typed) return null;
		if (resolvedRoaster && resolvedRoaster.name.trim().toLowerCase() === typed.toLowerCase()) {
			return resolvedRoaster;
		}
		return resolveRoasterOrCreate(typed);
	}

	/** Anything here Save would write (Cancel and leaving ask only then). */
	const dirty = $derived(!sameRecord(draftRecord, base) || roasterTouched || activeDraft !== wasActive);

	function resolveRoasterOrCreate(name: string): Roaster | null {
		const trimmed = name.trim();
		if (!trimmed) return null;
		const existing = library.findRoasterByName(trimmed);
		if (existing) return existing;
		return library.ensureRoaster(trimmed);
	}

	// ── Visualizer catalogue search (linked accounts only) ─────────────
	// The catalogue GETs are open to free accounts, so the gate is just "a
	// Visualizer account is linked". Picking a row looks up the bag's catalogue
	// roaster (website / country), asks the core for the clash list and — only
	// when a filled field would change — asks "Keep mine" / "Use catalogue"
	// (dismiss = apply nothing). The core then applies the bag fields and
	// resolves the roaster: an existing row linked to / named like the
	// catalogue roaster, or a new one seeded with the catalogue's fields. The
	// catalogue links are always recorded so bean sync can link the remote bag
	// / roaster (Premium writes, as today).
	const appCtx = getCremaAppContext();
	const viz = useVisualizerConnection();
	/** The picked entry's display label (session-only — the bean stores ids). */
	let pickedLabel = $state<string | null>(null);
	let catalogueStatus = $state<string | null>(null);

	const catalogueLinkLabel = $derived(current.canonicalCoffeeBagId ? pickedLabel ?? 'Visualizer catalogue' : null);

	async function searchCatalogue(query: string) {
		const services = appCtx().services;
		if (!services) throw new Error('Visualizer is not available.');
		return services.beans.searchCatalogue(query);
	}

	function catalogueSubline(e: CatalogueCoffeeBag): string {
		return [e.roasterName, e.meta].filter((s) => s && s.trim()).join(' · ');
	}

	/** The bag's catalogue roaster record (one `GET /canonical_roasters?q=`
	 *  by name, matched on id), or `null` — a failed lookup never blocks the
	 *  pick; the roaster then gets name + link only. */
	async function fetchCatalogueRoaster(entry: CatalogueCoffeeBag): Promise<CatalogueRoaster | null> {
		const services = appCtx().services;
		if (!services || !entry.canonicalRoasterId || !entry.roasterName.trim()) return null;
		try {
			const page = await services.beans.searchCatalogueRoasters(entry.roasterName);
			return page.entries.find((r) => r.id === entry.canonicalRoasterId) ?? null;
		} catch {
			return null;
		}
	}

	async function applyCatalogue(entry: CatalogueCoffeeBag): Promise<void> {
		const prevStatus = catalogueStatus;
		if (entry.canonicalRoasterId) catalogueStatus = 'Looking up the roaster…';
		const fetched = await fetchCatalogueRoaster(entry);
		catalogueStatus = prevStatus;
		const input = (): CataloguePickInput => ({
			bean: current,
			entry,
			roasterInput: roasterName,
			roasters: library.roasters,
			fetched
		});
		const result = await runCataloguePick(input);
		if (result === null) {
			// Dismissed — apply nothing; the form and links stay as they were.
			catalogueStatus = prevStatus;
			return;
		}
		const next = result.bean;
		patch({
			name: next.name,
			origin: next.origin,
			roastLevel: next.roastLevel,
			tastingNotes: next.tastingNotes,
			url: next.url,
			canonicalCoffeeBagId: next.canonicalCoffeeBagId ?? null,
			canonicalRoasterId: next.canonicalRoasterId ?? null
		});
		pickedLabel = [entry.name, entry.roasterName].filter(Boolean).join(' · ');
		if (result.roaster) applyPickedRoaster(result.roaster);
		catalogueStatus = catalogueFillStatus(
			result.filled.length + (result.roaster?.filled.length ?? 0)
		);
	}

	/** Write a picked roaster: create the seeded row, or patch the catalogue
	 *  fields onto the existing one. */
	function writePickedRoaster(picked: CataloguePickRoaster): Roaster {
		const row = pickedRoasterRow(picked);
		if (picked.isNew) {
			library.upsertRoaster(row);
		} else {
			library.updateRoaster(row.id, {
				name: row.name,
				website: row.website ?? null,
				country: row.country ?? null,
				catalogueRoasterId: row.catalogueRoasterId ?? null
			});
		}
		return library.getRoaster(row.id) ?? row;
	}

	/** File the bag under the pick's roaster, held until Save. */
	function applyPickedRoaster(picked: CataloguePickRoaster): void {
		roasterName = picked.name;
		pendingRoaster = picked;
		resolvedRoaster = picked.isNew ? null : library.getRoaster(picked.roaster.id) ?? null;
	}

	/** At Save: write the held roaster pick if the input still names it;
	 *  `null` = resolve the typed name as usual. */
	function commitPendingRoaster(): Roaster | null {
		const picked = pendingRoaster;
		pendingRoaster = null;
		if (!picked || picked.name.trim().toLowerCase() !== roasterName.trim().toLowerCase()) {
			return null;
		}
		return writePickedRoaster(picked);
	}

	function unlinkCatalogue(): void {
		patch({ canonicalCoffeeBagId: null, canonicalRoasterId: null });
		pickedLabel = null;
		catalogueStatus = null;
	}

	// ── Validation ────────────────────────────────────────────────────
	let attempted = $state(false);
	let nameInputEl = $state<HTMLInputElement | null>(null);
	let roasterRowEl = $state<HTMLDivElement | null>(null);
	let roastedDateInputEl = $state<HTMLInputElement | null>(null);

	const isNameMissing = $derived(!current.name.trim());
	const isRoasterMissing = $derived(!roasterName.trim());
	const isRoastedOnMissing = $derived(!current.roastedOn);
	// A bag can't be opened before it was roasted. ISO yyyy-MM-dd strings compare
	// lexicographically = chronologically, so a plain `<` is enough.
	const isOpenedBeforeRoasted = $derived(
		!!current.roastedOn && !!current.openedOn && current.openedOn < current.roastedOn
	);

	/**
	 * URL validity gate — accepts an empty value (the field is optional),
	 * a bare URL with http:/https:, or rejects everything else (javascript:,
	 * data:, file:, mailto: …). The bag editor lets users paste in a roastery
	 * link for "Buy again"; only http(s) is safe to render as a clickable
	 * anchor downstream.
	 */
	function isValidHttpUrl(v: string | null | undefined): boolean {
		const s = (v ?? '').trim();
		if (s === '') return true;
		try {
			const u = new URL(s);
			return u.protocol === 'http:' || u.protocol === 'https:';
		} catch {
			return false;
		}
	}

	const isBuyUrlInvalid = $derived(!isValidHttpUrl(current.url));
	let urlTouched = $state(false);
	const urlInputId = 'be-url-input';
	const urlErrorId = 'be-url-error';

	/**
	 * At Save, after the bag: the Active toggle, if it was flipped here. On
	 * goes through the normal bag pick (its message and Undo); off clears
	 * Brew's bag, unless another bag was picked meanwhile.
	 */
	function saveActive(id: string): void {
		if (activeDraft === wasActive) return;
		const activeNow = library.activeBeanId === id;
		if (activeDraft && !activeNow) void activateBean(id, { kind: 'beansSetActive' });
		else if (!activeDraft && activeNow) library.setActiveBean(null);
	}

	/** A Save waits for the history to take a weight. */
	let saving = false;

	async function save(): Promise<void> {
		// A photo still being stored: saving now would drop it and orphan its
		// blob (REVIEW-497 follow-up 3). Save is off until it lands.
		if (photoUploading || saving) return;
		attempted = true;
		urlTouched = true;
		await tick();
		// URL validity is enforced for both new bags and edits — an invalid
		// `https://…` survives in storage until the next save anyway, so
		// the easiest place to catch it is at the same gate as the required
		// fields. Scroll the URL field into view + bounce out.
		if (isBuyUrlInvalid) {
			const el = document.getElementById(urlInputId) as HTMLInputElement | null;
			el?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
			el?.focus();
			return;
		}
		// Opened-before-roasted is invalid for both new bags and edits.
		if (isOpenedBeforeRoasted) {
			const el = document.getElementById('be-opened-input') as HTMLInputElement | null;
			el?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
			el?.focus();
			return;
		}
		// A saved grind can't be empty: "Enter a grind or remove this row".
		grindsToFix = bagGrindsToFix(draftRecord);
		if (grindsToFix.length > 0) {
			const el = document.getElementById('be-bag');
			el?.scrollIntoView?.({ behavior: scrollBehavior(), block: 'start' });
			return;
		}
		if (isNew) {
			if (isNameMissing) {
				nameInputEl?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
				nameInputEl?.focus();
				return;
			}
			if (isRoasterMissing) {
				roasterRowEl?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
				roasterRowEl?.querySelector('input')?.focus();
				return;
			}
			if (isRoastedOnMissing) {
				roastedDateInputEl?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
				roastedDateInputEl?.focus();
				return;
			}
			const roaster = roasterForSave();
			const persisted: Bean = {
				...draftRecord,
				roasterId: roaster?.id ?? null,
				name: draftRecord.name.trim(),
				remaining: shownRemaining,
				updatedAt: Date.now()
			};
			library.upsertBean(persisted);
			saveStaged(persisted);
			saved = true;
			dropUnusedPhotos(pickedPhotoRefs);
			saveActive(persisted.id);
			guard.release();
			leaveEditor(returnTo());
		} else {
			// The fields changed here, onto the bag as it is now: a debit or a
			// sync since the editor opened stands (core three-way merge).
			const stored = library.getBean(base.id);
			if (!stored) {
				toast.error(GONE_MESSAGE);
				return;
			}
			const edited = (roasterId: string | null): Bean => ({
				...draftRecord,
				remaining: shownRemaining,
				roasterId,
				name: draftRecord.name === base.name ? base.name : draftRecord.name.trim()
			});
			let merged: Bean;
			// Both onto the bag as it is when they run: a weight is set in the
			// history first, which takes a moment, and a shot may land in it.
			const weighed = () => {
				const now = library.getBean(base.id);
				if (!now) throw new Error(GONE_MESSAGE);
				return bagsOf([mergeBeanEdit(base, edited(draftRecord.roasterId), now)]);
			};
			const write = (setWeight: boolean): void => {
				const now = library.getBean(base.id);
				if (!now) throw new Error(GONE_MESSAGE);
				if (roasterTouched) merged = mergeBeanEdit(base, edited(roasterForSave()?.id ?? null), now);
				else merged = mergeBeanEdit(base, edited(draftRecord.roasterId), now);
				if (!sameRecord(merged, now)) library.saveEditedBean(merged, setWeight);
			};
			saving = true;
			try {
				// The merge first, with the roaster as it was: a typed or picked
				// roaster is created only once the bag can be saved (REVIEW-497
				// follow-up 2), then merged in.
				merged = mergeBeanEdit(base, edited(draftRecord.roasterId), stored);
				// Remaining and the size are set only when the person changed one here.
				if (remainingTouched || draftRecord.bagSize !== base.bagSize) {
					const set = await setBags(library, weighed, () => write(true), getHistoryStore());
					if (set === 'waiting') {
						// Nothing is saved, and the page stays open: a moment later all of it is.
						toast.error(BAG_NOT_SET.waiting);
						return;
					}
					if (set !== 'set') {
						// The rest of the bag is saved.
						write(false);
						toast.error(BAG_NOT_SET[set]);
					}
				} else write(false);
			} catch (e) {
				toast.error(`Could not save the bag: ${e instanceof Error ? e.message : String(e)}`);
				return;
			} finally {
				saving = false;
			}
			saveStaged(merged);
			saved = true;
			// The photos this Save replaced or removed, and those picked and dropped.
			dropUnusedPhotos([...pickedPhotoRefs, base.imageRef, stored.imageRef]);
			saveActive(merged.id);
			guard.release();
			leaveEditor(returnTo());
		}
	}

	/** `/beans`, or the roaster shelf the editor was opened from
	 *  (`?roaster=<id>`, set by the library's edit action; #86). Only used
	 *  when there is no list entry to step back to (see leaveEditor). */
	function returnTo(): ResolvedPathname {
		const scope = page.url.searchParams.get('roaster');
		return resolve(`beans${toQuery(new URLSearchParams(scope ? { tab: 'bags', roaster: scope } : {}))}`);
	}

	function back(): void {
		leaveEditor(returnTo());
	}

	// Android's editor bar replaces the top bar at phone width.
	usePhoneBar(() =>
		phoneLayout.current
			? {
					title: current.name || 'Untitled bag',
					back: { label: 'Back to Beans', onBack: back, breadcrumb: isNew ? 'New bean' : 'Edit bean' },
					actions: [
						{ id: 'cancel', label: 'Cancel', text: 'Cancel', onclick: () => void discard() },
						{
							id: 'save',
							label: 'Save',
							text: 'Save',
							primary: true,
							disabled: photoUploading,
							onclick: () => void save()
						}
					]
				}
			: {}
	);

	// Leaving any other way than Save / Cancel / Delete asks first.
	const guard = guardUnsavedChanges(() => dirty);

	/** Cancel: drop the draft (asking first when there is one) and leave. */
	async function discard(): Promise<void> {
		if (dirty && !(await confirmDiscardChanges())) return;
		guard.release();
		back();
	}

	function onDeleted(): void {
		deletedHere = true;
		guard.release();
		leaveEditor(returnTo());
	}

	// ── Helpers for the date hints ─────────────────────────────────────
	function dateHint(days: number | null): string {
		if (days == null) return '';
		if (days === 0) return 'today';
		if (days === 1) return '1d ago';
		return `${days}d ago`;
	}

	// ── TOC items ──────────────────────────────────────────────────────
	// Tags moved inline under the Roaster field in the Identity block, so
	// the standalone Tags entry is gone and the buy-again numbering shifts
	// down. "Bag & grinder" → "Bag & Grind" matches the new block heading
	// and the QuickStepper label used in quick controls.
	const TOC = [
		{ id: 'identity', label: 'Identity' },
		{ id: 'roast', label: 'Roast & mix' },
		{ id: 'dates', label: 'Dates' },
		{ id: 'bag', label: 'Bag & Grind' },
		{ id: 'origin', label: 'Origin' },
		{ id: 'tasting', label: 'Tasting' },
		{ id: 'buy', label: 'Buy again' },
		{ id: 'notes', label: 'Notes' }
	] as const;

	function scrollToSection(id: string): void {
		const el = document.getElementById(`be-${id}`);
		if (el) el.scrollIntoView({ behavior: scrollBehavior(), block: 'start' });
	}

	// Bag-size presets, ordered ascending — covers the most common retail
	// sizes from the tiny 113g sampler through to the 1kg home-bulk bag.
	// 907g (2lb) is omitted to keep the row from wrapping; the 5lb (2268g)
	// wholesale brick is excluded since it's seldom a home unit.
	const BAG_PRESETS = [113, 227, 250, 340, 454, 1000] as const;

	function setRoastLevel(n: number): void {
		patch({ roastLevel: Math.max(1, Math.min(10, Math.round(n))) });
	}

	function setRating(n: number): void {
		patch({ rating: current.rating === n ? 0 : n });
	}

	// ── Grind per grinder (#488) ─────────────────────────────────────
	// The old `grinder` / `grinderSetting` fields stay stored, untouched: the
	// UI edits only `grinds`, in the draft, written at Save.
	/** The rows Save refused for an empty grind (shown until filled). */
	let grindsToFix = $state<string[]>([]);
</script>

<div class="be-page">
	<!-- Topbar -->
	{#if !phoneLayout.current}
	<header class="be-bar">
		<button class="be-back" onclick={back}>
			<ArrowLeftIcon aria-hidden="true" /> Beans
		</button>
		<div class="be-bar-mid">
			<div class="t-eyebrow">{isNew ? 'New bean' : 'Edit bean'}</div>
			<!-- The screen's h1 (final review 07 N12e); sections are h2. -->
			<h1 class="be-bar-name">{current.name || 'Untitled bag'}</h1>
		</div>
		<div class="be-bar-actions">
			<button class="be-btn be-btn-ghost" onclick={discard}>Cancel</button>
			<button class="be-btn be-btn-primary" onclick={() => save()} disabled={photoUploading}>
				<CheckIcon aria-hidden="true" />
				Save
			</button>
		</div>
	</header>
	{/if}

	{#if gone}
		<p class="be-gone" role="alert">{GONE_MESSAGE}</p>
	{/if}

	<div class="be-body">
		<!-- Left rail -->
		<aside class="be-rail">
			<div class="be-photo">
				<label class="be-photo-drop" style="--tone: {mt.tone}">
					<BeanImage ref={current.imageRef} className="be-photo-img">
						{#snippet fallback()}
							<div class="be-photo-mark">{mt.mark}</div>
						{/snippet}
					</BeanImage>
					<input
						type="file"
						accept="image/*"
						class="be-photo-input"
						onchange={onPhotoPicked}
						disabled={photoUploading}
						aria-label={hasPhoto ? 'Replace bag photo' : 'Add bag photo'}
					/>
					<span class="be-photo-overlay">
						<Icon name={hasPhoto ? 'pencil-simple' : 'camera-plus'} aria-hidden="true" />
					</span>
				</label>
				<div class="be-photo-cap">{resolvedRoaster?.name ?? 'No roaster'}</div>
				<div class="be-photo-actions">
					{#if hasPhoto}
						<button class="be-photo-link" type="button" onclick={removePhoto}>
							Remove photo
						</button>
					{/if}
				</div>
				{#if photoError}
					<div class="be-photo-error">{photoError}</div>
				{:else}
					<div class="be-photo-sub">
						{#if hasPhoto}
							Click the photo to replace it.
						{:else}
							Add a JPG/PNG of the bag (any photo from your phone or
							pulled in from a Beanconqueror import).
						{/if}
					</div>
				{/if}
			</div>
			<nav class="be-toc" aria-label="Sections">
				{#each TOC as s, i (s.id)}
					<button class="be-toc-item" onclick={() => scrollToSection(s.id)}>
						<span class="be-toc-n">{String(i + 1).padStart(2, '0')}</span>
						<span>{s.label}</span>
					</button>
				{/each}
			</nav>
			<div class="be-rail-help">
				<InfoIcon weight="duotone" aria-hidden="true" />
				<span>
					Required fields are marked <span class="be-req">*</span>. Everything
					else is optional and editable later.
				</span>
			</div>
		</aside>

		<!-- Right: form -->
		<div class="be-main">
			<!-- Identity -->
			<section class="be-block" id="be-identity">
				<header class="be-block-head">
					<span class="be-block-n">01</span>
					<div>
						<h2 class="be-block-title">Identity</h2>
						<div class="be-block-sub">
							The name and roaster this bag will be filed under.
						</div>
					</div>
				</header>
				<div class="be-block-body">
					{#if viz.connected}
						<div class="be-frow">
							<div class="be-frow-l">
								<div class="be-frow-label" id={`${uid}-catalogue-label`}>Visualizer catalogue</div>
								<div class="be-frow-sub">
									Find this bag to fill in the details. You're asked before anything
									you typed is replaced.
								</div>
							</div>
							<div class="be-frow-r">
								<CatalogueSearch
									search={searchCatalogue}
									subline={catalogueSubline}
									onPick={applyCatalogue}
									linkedLabel={catalogueLinkLabel}
									onUnlink={unlinkCatalogue}
									status={catalogueStatus}
								/>
							</div>
						</div>
					{/if}
					<div class="be-frow">
						<div class="be-frow-l">
							<label class="be-frow-label" for={`${uid}-name`}>Name <span class="be-req">*</span></label>
						</div>
						<div class="be-frow-r">
							<input
								id={`${uid}-name`}
								bind:this={nameInputEl}
								class="be-input"
								class:is-invalid={attempted && isNameMissing}
								aria-required="true"
								aria-invalid={attempted && isNameMissing}
								aria-describedby={attempted && isNameMissing ? `${uid}-name-err` : undefined}
								value={current.name}
								placeholder="e.g. Geisha Esmeralda Lot 3"
								oninput={(e) =>
									patch({ name: (e.currentTarget as HTMLInputElement).value })}
							/>
							{#if attempted && isNameMissing}
								<div class="be-required" id={`${uid}-name-err`}>Required</div>
							{/if}
						</div>
					</div>

					<div class="be-frow" bind:this={roasterRowEl}>
						<div class="be-frow-l">
							<label class="be-frow-label" for={`${uid}-roaster`}>Roaster <span class="be-req">*</span></label>
						</div>
						<div class="be-frow-r">
							<RoasterAutocomplete
								value={roasterName}
								resolved={resolvedRoaster}
								roasters={library.roasters}
								placeholder="Search or create roaster"
								id={`${uid}-roaster`}
								required
								describedby={attempted && isRoasterMissing ? `${uid}-roaster-err` : undefined}
								invalid={attempted && isRoasterMissing}
								onChange={setRoasterNameInput}
								onResolve={(r) => {
									onRoasterResolve(r);
									if (r) roasterName = r.name;
								}}
							/>
							{#if attempted && isRoasterMissing}
								<div class="be-required" id={`${uid}-roaster-err`}>Required</div>
							{/if}
						</div>
					</div>

					<!--
					    Tags moved into the Identity block (below Roaster) per the
					    design alignment pass — the standalone Tags section is
					    gone. Same TagInput component, same suggestion list, just
					    a different home.
					-->
					<div class="be-frow">
						<div class="be-frow-l">
							<div class="be-frow-label" id={`${uid}-tags-label`}>Tags</div>
							<div class="be-frow-sub">
								Free-form labels — used to filter the library grid.
							</div>
						</div>
						<div class="be-frow-r">
							<TagInput tags={current.tags} suggestions={tagSuggestions} onChange={setTags} />
						</div>
					</div>

					<!-- Linked profile — auto-loads on activation (bean → profile). -->
					<div class="be-frow be-frow-stack">
						<div class="be-frow-l">
							<label class="be-frow-label" for={`${uid}-linked-profile`}>Linked profile</label>
							<div class="be-frow-sub" id={`${uid}-linked-profile-sub`}>Auto-loads when this bean is selected on Brew.</div>
						</div>
						<div class="be-frow-r">
							<select
								id={`${uid}-linked-profile`}
								aria-describedby={`${uid}-linked-profile-sub`}
								class="be-input"
								value={linkedProfileValue}
								onchange={(e) => {
									const v = (e.currentTarget as HTMLSelectElement).value;
									patch({ linkedProfileId: v === '' ? null : v });
								}}
							>
								<option value="">None</option>
								{#each profileOptions as p (p.id)}
									<option value={p.id}>{p.name}</option>
								{/each}
								{#if linkedMissing}
									<option value={current.linkedProfileId}>(missing profile)</option>
								{/if}
							</select>
						</div>
					</div>

					<div class="be-frow">
						<div class="be-frow-l">
							<div class="be-frow-label" id={`${uid}-flags-label`}>Flags</div>
							<div class="be-frow-sub">
								Active selects this bag on Brew; pin keeps it on the brew
								strip; decaf is a filter facet; archived hides it from the
								active grid.
							</div>
						</div>
						<div class="be-frow-r">
							<div class="be-flagrow" role="group" aria-labelledby={`${uid}-flags-label`}>
								<!-- Active is part of the draft: Save selects the bag on Brew
								     (or clears it); Cancel changes nothing (#624). -->
								<div class="be-flag" class:is-on={activeDraft}>
									<CheckCircleIcon weight="fill" aria-hidden="true" />
									<span>Active</span>
									<StToggle on={activeDraft} onChange={(v) => (activeDraft = v)} label="Active" />
								</div>
								<div class="be-flag" class:is-on={current.favourite}>
									<StarIcon weight="fill" aria-hidden="true" />
									<span>Pinned</span>
									<StToggle
										on={current.favourite}
										onChange={(v) => patch({ favourite: v })}
										label="Pinned"
									/>
								</div>
								<div class="be-flag" class:is-on={current.decaf}>
									<DropHalfIcon aria-hidden="true" />
									<span>Decaf</span>
									<StToggle
										on={current.decaf}
										onChange={(v) => patch({ decaf: v })}
										label="Decaf"
									/>
								</div>
								<div class="be-flag" class:is-on={current.archivedAt != null}>
									<ArchiveIcon aria-hidden="true" />
									<span>Archived</span>
									<StToggle
										on={current.archivedAt != null}
										onChange={(v) => patch({ archivedAt: v ? Date.now() : null })}
										label="Archived"
									/>
								</div>
							</div>
						</div>
					</div>
				</div>
			</section>

			<!-- Roast & mix -->
			<section class="be-block" id="be-roast">
				<header class="be-block-head">
					<span class="be-block-n">02</span>
					<div>
						<h2 class="be-block-title">Roast & mix</h2>
						<div class="be-block-sub">Roast level drives the freshness window. Mix changes how the origin block reads.</div>
					</div>
				</header>
				<div class="be-block-body">
					<div class="be-frow be-frow-stack">
						<div class="be-frow-l">
							<div class="be-frow-label" id={`${uid}-roast-level-label`}>Roast level</div>
							<div class="be-frow-sub">1 = light, 10 = dark</div>
						</div>
						<div class="be-frow-r">
							<RoastSlider
								value={current.roastLevel ?? 5}
								editMode
								onChange={setRoastLevel}
							/>
						</div>
					</div>
					<div class="be-frow">
						<div class="be-frow-l">
							<div class="be-frow-label" id={`${uid}-mix-label`}>Mix</div>
							<div class="be-frow-sub">Single origin or blend.</div>
						</div>
						<div class="be-frow-r be-frow-r-end">
							<!--
							    The mix toggle is a small segmented pill — same scale as
							    the settings `StSegment` so the editor reads as one
							    design family. Right-aligned within the value column so
							    the eye doesn't have to track from the left rule to a
							    floating pill on the right; it lives flush with the
							    column edge.
							-->
							<div class="be-seg be-seg-sm" role="group" aria-labelledby={`${uid}-mix-label`}>
								<button
									type="button"
									class="be-seg-opt"
									class:is-on={current.mix === 'single'}
									aria-pressed={current.mix === 'single'}
									onclick={() => patch({ mix: 'single' })}
								>Single</button>
								<button
									type="button"
									class="be-seg-opt"
									class:is-on={current.mix === 'blend'}
									aria-pressed={current.mix === 'blend'}
									onclick={() => patch({ mix: 'blend' })}
								>Blend</button>
							</div>
						</div>
					</div>
					<div class="be-frow">
						<div class="be-frow-l">
							<div class="be-frow-label" id={`${uid}-roast-type-label`}>Roast type</div>
							<div class="be-frow-sub">What it's roasted for. Click an active option to clear.</div>
						</div>
						<div class="be-frow-r be-frow-r-end">
							<div class="be-seg be-seg-sm" role="group" aria-labelledby={`${uid}-roast-type-label`}>
								<button
									type="button"
									class="be-seg-opt"
									class:is-on={current.roastType === 'espresso'}
									aria-pressed={current.roastType === 'espresso'}
									onclick={() =>
										patch({
											roastType: current.roastType === 'espresso' ? null : 'espresso'
										})}
								>Espresso</button>
								<button
									type="button"
									class="be-seg-opt"
									class:is-on={current.roastType === 'filter'}
									aria-pressed={current.roastType === 'filter'}
									onclick={() =>
										patch({
											roastType: current.roastType === 'filter' ? null : 'filter'
										})}
								>Filter</button>
								<button
									type="button"
									class="be-seg-opt"
									class:is-on={current.roastType === 'omni'}
									aria-pressed={current.roastType === 'omni'}
									onclick={() =>
										patch({
											roastType: current.roastType === 'omni' ? null : 'omni'
										})}
								>Omni</button>
							</div>
						</div>
					</div>
				</div>
			</section>

			<!-- Dates -->
			<section class="be-block" id="be-dates">
				<header class="be-block-head">
					<span class="be-block-n">03</span>
					<div>
						<h2 class="be-block-title">Dates</h2>
						<div class="be-block-sub">
							Roast date drives the freshness signal everywhere else.
						</div>
					</div>
				</header>
				<div class="be-block-body">
					<div class="be-grid2">
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-roasted-on`}>Roasted on <span class="be-req">*</span></label>
								<div class="be-frow-sub" id={`${uid}-roasted-on-sub`}>{dateHint(days)}</div>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-roasted-on`}
									aria-describedby={attempted && isRoastedOnMissing
										? `${uid}-roasted-on-sub ${uid}-roasted-on-err`
										: `${uid}-roasted-on-sub`}
									aria-required="true"
									aria-invalid={attempted && isRoastedOnMissing}
									bind:this={roastedDateInputEl}
									class="be-input be-input-date"
									class:is-invalid={attempted && isRoastedOnMissing}
									type="date"
									value={current.roastedOn ?? ''}
									onchange={(e) =>
										patch({
											roastedOn:
												(e.currentTarget as HTMLInputElement).value || null
										})}
								/>
								{#if attempted && isRoastedOnMissing}
									<div class="be-required" id={`${uid}-roasted-on-err`}>Required</div>
								{/if}
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for="be-opened-input">Opened on</label>
								<div class="be-frow-sub" id={`${uid}-opened-on-sub`}>When you cracked the bag.</div>
							</div>
							<div class="be-frow-r">
								<input
									id="be-opened-input"
									aria-invalid={isOpenedBeforeRoasted}
									aria-describedby={isOpenedBeforeRoasted
										? `${uid}-opened-on-sub ${uid}-opened-on-err`
										: `${uid}-opened-on-sub`}
									class="be-input be-input-date"
									class:is-invalid={isOpenedBeforeRoasted}
									type="date"
									min={current.roastedOn ?? undefined}
									value={current.openedOn ?? ''}
									onchange={(e) =>
										patch({
											openedOn:
												(e.currentTarget as HTMLInputElement).value || null
										})}
								/>
								{#if isOpenedBeforeRoasted}
									<div class="be-required" id={`${uid}-opened-on-err`}>Can't be before the roast date</div>
								{/if}
							</div>
						</div>
					</div>
					<div class="be-frow">
						<div class="be-frow-l">
							<div class="be-frow-label" id={`${uid}-frozen-label`}>Frozen storage</div>
							<div class="be-frow-sub">Pauses the off-roast clock.</div>
						</div>
						<div class="be-frow-r">
							<StToggle
								on={current.frozenOn != null && current.defrostedOn == null}
								onChange={(v) => {
									// Core rule: ON stamps today (or carries an earlier
									// freeze), OFF records the defrost and keeps the
									// freeze date, so the off-roast count doesn't jump.
									const next = setBeanFrozen(current, v);
									patch({ frozenOn: next.frozenOn, defrostedOn: next.defrostedOn });
								}}
								label="Frozen"
							/>
						</div>
					</div>
					{#if current.frozenOn}
						<div class="be-grid2">
							<div class="be-frow be-frow-stack">
								<div class="be-frow-l">
									<label class="be-frow-label" for={`${uid}-frozen-on`}>Frozen since</label>
									<div class="be-frow-sub" id={`${uid}-frozen-on-sub`}>
										Moved later by any thaw, so the off-roast count stays right.
									</div>
								</div>
								<div class="be-frow-r">
									<input
										id={`${uid}-frozen-on`}
										aria-describedby={`${uid}-frozen-on-sub`}
										class="be-input be-input-date"
										type="date"
										value={current.frozenOn ?? ''}
										onchange={(e) =>
											patch({
												frozenOn:
													(e.currentTarget as HTMLInputElement).value || null
											})}
									/>
								</div>
							</div>
							<div class="be-frow be-frow-stack">
								<div class="be-frow-l">
									<label class="be-frow-label" for={`${uid}-defrosted-on`}>Defrosted on</label>
								</div>
								<div class="be-frow-r">
									<input
										id={`${uid}-defrosted-on`}
										class="be-input be-input-date"
										type="date"
										value={current.defrostedOn ?? ''}
										onchange={(e) =>
											patch({
												defrostedOn:
													(e.currentTarget as HTMLInputElement).value || null
											})}
									/>
								</div>
							</div>
						</div>
					{/if}
				</div>
			</section>

			<!-- Bag & Grind (renamed from "Bag & grinder" — matches the
			     QuickStepper "Grind" label in the brew quick-controls so the
			     mental model lines up). -->
			<section class="be-block" id="be-bag">
				<header class="be-block-head">
					<span class="be-block-n">04</span>
					<div>
						<h2 class="be-block-title">Bag & Grind</h2>
						<div class="be-block-sub">
							Bag size auto-debits per shot. Grind is saved per grinder; ★ is the
							grinder Brew switches to when you pick this bag.
						</div>
					</div>
				</header>
				<div class="be-block-body">
					<div class="be-grid2">
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<div class="be-frow-label" id={`${uid}-bag-size-label`}>Bag size</div>
							</div>
							<div class="be-frow-r">
								<QuickStepper
									label=""
									name="Bag size"
									value={current.bagSize}
									unit="g"
									min={0}
									max={5000}
									step={50}
									onChange={(n) => patch({ bagSize: n })}
								/>
								<div class="be-presets">
									{#each BAG_PRESETS as g (g)}
										<button
											type="button"
											class="be-preset"
											class:is-on={current.bagSize === g}
											onclick={() => patch({ bagSize: g })}
										>
											{g}<em>g</em>
										</button>
									{/each}
								</div>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<div class="be-frow-label" id={`${uid}-remaining-label`}>Remaining</div>
							</div>
							<div class="be-frow-r">
								<QuickStepper
									label=""
									name="Remaining"
									value={shownRemaining}
									unit="g"
									min={0}
									max={5000}
									step={1}
									onChange={setRemaining}
								/>
							</div>
						</div>
					</div>
					<BagGrindsEditor
						grinds={current.grinds ?? []}
						baseGrinds={base.grinds ?? []}
						beanId={current.id}
						toFix={grindsToFix}
						staged={stagedGrinders}
						onStage={(next) => (stagedGrinders = next)}
						onChange={(next) => patch({ grinds: next })}
					/>
				</div>
			</section>

			<!-- Origin -->
			<section class="be-block" id="be-origin">
				<header class="be-block-head">
					<span class="be-block-n">05</span>
					<div>
						<h2 class="be-block-title">Origin</h2>
						<div class="be-block-sub">
							Free text. For blends, separate components with a slash (Ethiopia
							/ Colombia).
						</div>
					</div>
				</header>
				<div class="be-block-body">
					<div class="be-grid2">
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-country`}>Country</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-country`}
									class="be-input"
									value={current.origin.country ?? ''}
									placeholder="Ethiopia"
									oninput={(e) =>
										setOrigin('country', (e.currentTarget as HTMLInputElement).value)}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-region`}>Region</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-region`}
									class="be-input"
									value={current.origin.region ?? ''}
									placeholder="Yirgacheffe"
									oninput={(e) =>
										setOrigin('region', (e.currentTarget as HTMLInputElement).value)}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-farm-co-op`}>Farm / co-op</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-farm-co-op`}
									class="be-input"
									value={current.origin.farm ?? ''}
									placeholder="Halo Hartume"
									oninput={(e) =>
										setOrigin('farm', (e.currentTarget as HTMLInputElement).value)}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-farmer`}>Farmer</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-farmer`}
									class="be-input"
									value={current.origin.farmer ?? ''}
									placeholder="Tarekech Geleta"
									oninput={(e) =>
										setOrigin('farmer', (e.currentTarget as HTMLInputElement).value)}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-variety`}>Variety</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-variety`}
									class="be-input"
									value={current.origin.variety ?? ''}
									placeholder="Heirloom"
									oninput={(e) =>
										setOrigin('variety', (e.currentTarget as HTMLInputElement).value)}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-elevation`}>Elevation</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-elevation`}
									class="be-input"
									value={current.origin.elevation ?? ''}
									placeholder="1900–2100 masl"
									oninput={(e) =>
										setOrigin('elevation', (e.currentTarget as HTMLInputElement).value)}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-processing`}>Processing</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-processing`}
									class="be-input"
									value={current.origin.processing ?? ''}
									placeholder="Natural · Washed · Anaerobic…"
									oninput={(e) =>
										setOrigin(
											'processing',
											(e.currentTarget as HTMLInputElement).value
										)}
								/>
							</div>
						</div>
					</div>
					<div class="be-frow be-frow-stack">
						<div class="be-frow-l">
							<label class="be-frow-label" for={`${uid}-harvest-time`}>Harvest time</label>
						</div>
						<div class="be-frow-r">
							<input
								id={`${uid}-harvest-time`}
								class="be-input"
								value={current.origin.harvestTime ?? ''}
								placeholder="Nov 2025"
								oninput={(e) =>
									setOrigin('harvestTime', (e.currentTarget as HTMLInputElement).value)}
							/>
						</div>
					</div>
				</div>
			</section>

			<!-- Tasting -->
			<section class="be-block" id="be-tasting">
				<header class="be-block-head">
					<span class="be-block-n">06</span>
					<div>
						<h2 class="be-block-title">Tasting</h2>
						<div class="be-block-sub">
							One free-text note; chase it with stars.
						</div>
					</div>
				</header>
				<div class="be-block-body">
					<div class="be-grid2">
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-score`}>Score</label>
								<div class="be-frow-sub" id={`${uid}-score-sub`}>
									Free text — number, letter grade, whatever you log.
								</div>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-score`}
									aria-describedby={`${uid}-score-sub`}
									class="be-input"
									value={current.qualityScore}
									placeholder="88"
									oninput={(e) =>
										patch({
											qualityScore: (e.currentTarget as HTMLInputElement).value
										})}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<div class="be-frow-label" id={`${uid}-rating-label`}>Rating</div>
							</div>
							<div class="be-frow-r">
								<div class="be-rating">
									<StarRating rating={current.rating} interactive onRate={setRating} size={22} emptyColor="rgba(var(--tint-rgb), 0.18)" labelledby={`${uid}-rating-label`} />
								</div>
							</div>
						</div>
					</div>
					<div class="be-frow be-frow-stack">
						<div class="be-frow-l">
							<label class="be-frow-label" for={`${uid}-tasting-notes`}>Tasting notes</label>
							<div class="be-frow-sub" id={`${uid}-tasting-notes-sub`}>
								Flavour, aroma, brewing advice — whatever the cup tells you.
							</div>
						</div>
						<div class="be-frow-r">
							<textarea
								id={`${uid}-tasting-notes`}
								aria-describedby={`${uid}-tasting-notes-sub`}
								class="be-input be-textarea"
								rows="4"
								value={current.tastingNotes}
								placeholder="Peach, jasmine, syrupy. Loves Blooming at 93°C, 5–14d off roast."
								oninput={(e) =>
									patch({
										tastingNotes: (e.currentTarget as HTMLTextAreaElement).value
									})}
							></textarea>
						</div>
					</div>
				</div>
			</section>

			<!-- Buy again (was 08 before the standalone Tags block was folded
			     up into Identity; numbering compacted as a result). -->
			<section class="be-block" id="be-buy">
				<header class="be-block-head">
					<span class="be-block-n">07</span>
					<div>
						<h2 class="be-block-title">Buy again</h2>
						<div class="be-block-sub">
							Used by the bag burn-down nudge when you're running low.
						</div>
					</div>
				</header>
				<div class="be-block-body">
					<div class="be-grid2">
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-place-of-purchase`}>Place of purchase</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-place-of-purchase`}
									class="be-input"
									value={current.placeOfPurchase ?? ''}
									placeholder="Roastery website · Cafe · Subscription"
									oninput={(e) =>
										patch({
											placeOfPurchase:
												(e.currentTarget as HTMLInputElement).value || null
										})}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={`${uid}-cost`}>Cost</label>
							</div>
							<div class="be-frow-r">
								<input
									id={`${uid}-cost`}
									class="be-input"
									type="number"
									inputmode="decimal"
									min="0"
									step="0.01"
									value={current.cost ?? ''}
									placeholder="What you paid"
									oninput={(e) => {
										const raw = (e.currentTarget as HTMLInputElement).value;
										const n = raw === '' ? null : Number(raw);
										patch({
											cost: n != null && Number.isFinite(n) && n >= 0 ? n : null
										});
									}}
								/>
							</div>
						</div>
						<div class="be-frow be-frow-stack">
							<div class="be-frow-l">
								<label class="be-frow-label" for={urlInputId}>URL</label>
							</div>
							<div class="be-frow-r">
								<input
									id={urlInputId}
									class="be-input"
									class:is-invalid={(urlTouched || attempted) && isBuyUrlInvalid}
									type="url"
									inputmode="url"
									autocomplete="url"
									aria-invalid={(urlTouched || attempted) && isBuyUrlInvalid}
									aria-describedby={(urlTouched || attempted) && isBuyUrlInvalid
										? urlErrorId
										: undefined}
									value={current.url ?? ''}
									placeholder="https://…"
									oninput={(e) => patch({ url: (e.currentTarget as HTMLInputElement).value || null })}
									onblur={() => urlTouched = true}
								/>
								{#if (urlTouched || attempted) && isBuyUrlInvalid}
									<div id={urlErrorId} class="be-required">
										Must start with https:// or http://
									</div>
								{/if}
							</div>
						</div>
					</div>
				</div>
			</section>

			<!-- Notes — anything else worth keeping that isn't a tasting
			     impression or a re-buy detail. Kept as its own section so
			     it doesn't fight Tasting notes for the same row. -->
			<section class="be-block" id="be-notes">
				<header class="be-block-head">
					<span class="be-block-n">08</span>
					<div>
						<h2 class="be-block-title" id={`${uid}-notes-title`}>Notes</h2>
						<div class="be-block-sub">
							Anything else worth keeping — not surfaced on the brew page.
						</div>
					</div>
				</header>
				<div class="be-block-body">
					<div class="be-frow be-frow-stack">
						<div class="be-frow-r">
							<textarea
								aria-labelledby={`${uid}-notes-title`}
								class="be-input be-textarea"
								rows="4"
								value={current.notes}
								placeholder="Bought at the cafe down the road. They were closing out."
								oninput={(e) =>
									patch({
										notes: (e.currentTarget as HTMLTextAreaElement).value
									})}
							></textarea>
						</div>
					</div>
				</div>
			</section>

			<div class="be-foot">
				{#if !isNew}
					<div class="be-foot-del">
						<BeanDeleteSplit
							beanId={current.id}
							beanName={current.name || 'this bag'}
							label="Delete bean"
							size="md"
							{onDeleted}
						/>
					</div>
				{/if}
				<button class="be-btn be-btn-ghost" onclick={discard}>Cancel</button>
				<button class="be-btn be-btn-primary be-btn-lg" onclick={() => save()} disabled={photoUploading}>
					<CheckIcon aria-hidden="true" />
					Save
				</button>
			</div>
		</div>
	</div>
</div>

<style>
	.be-page {
		min-height: 100vh;
		background: var(--bg-page);
		color: var(--fg-1);
		display: flex;
		flex-direction: column;
	}

	/* Top bar */
	.be-gone {
		margin: 12px var(--page-pad-x, 24px) 0;
		padding: 10px 14px;
		border: 1px solid var(--danger);
		border-radius: 10px;
		color: var(--danger);
		font-family: var(--font-sans);
		font-size: 14px;
	}
	.be-bar {
		display: flex;
		align-items: center;
		gap: 16px;
		padding: 14px var(--page-pad-x, 24px);
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.08);
		position: sticky;
		top: var(--ptop-clear, 0px);
		background: var(--bg-page);
		z-index: 10;
	}
	.be-back {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		background: transparent;
		border: 0;
		color: rgba(var(--tint-rgb), 0.7);
		font-family: var(--font-sans);
		font-size: 13px;
		cursor: pointer;
		padding: 6px 8px;
		border-radius: var(--radius-sm);
	}
	.be-back:hover {
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.06);
	}
	.be-bar-mid {
		flex: 1 1 auto;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.be-bar-name {
		margin: 0;
		font-family: var(--font-serif);
		font-size: 16px;
		font-weight: 500;
		color: var(--fg-1);
		letter-spacing: -0.01em;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.be-bar-actions {
		display: inline-flex;
		gap: 8px;
		align-items: center;
	}

	.be-btn {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 8px 16px;
		border-radius: var(--radius-pill);
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 500;
		cursor: pointer;
		border: 1px solid transparent;
		transition: all var(--dur-1) var(--ease);
	}
	.be-btn-ghost {
		background: rgba(var(--tint-rgb), 0.04);
		border-color: rgba(var(--tint-rgb), 0.1);
		color: var(--fg-1);
	}
	.be-btn-ghost:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.be-btn-primary {
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
	}
	.be-btn-primary:disabled {
		opacity: 0.5;
		cursor: default;
	}
	.be-btn-primary:hover:not(:disabled) {
		background: var(--copper-600);
	}
	.be-btn-lg {
		padding: 10px 22px;
		font-size: 14px;
	}

	/* Body — two-column layout */
	.be-body {
		display: grid;
		grid-template-columns: 240px 1fr;
		gap: 28px;
		padding: 28px var(--page-pad-x, 24px) 60px;
		max-width: 1180px;
		width: 100%;
		margin: 0 auto;
	}
	@media (max-width: 880px) {
		.be-body {
			grid-template-columns: 1fr;
			gap: 16px;
			padding: 18px var(--page-pad-x, 16px) 40px;
		}
	}

	/* Rail */
	.be-rail {
		display: flex;
		flex-direction: column;
		gap: 18px;
		position: sticky;
		top: 72px;
		align-self: flex-start;
	}
	@media (max-width: 880px) {
		.be-rail {
			position: static;
		}
	}
	.be-photo {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.be-photo-drop {
		aspect-ratio: 1 / 1;
		width: 100%;
		border-radius: var(--radius-md);
		background:
			linear-gradient(135deg, color-mix(in srgb, var(--tone) 88%, transparent), var(--tone)),
			var(--tone);
		display: flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
		position: relative;
		cursor: pointer;
		box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.08);
		transition: filter var(--dur-1) var(--ease);
	}
	.be-photo-drop:hover {
		filter: brightness(0.92);
	}
	:global(.be-photo-img) {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.be-photo-input {
		position: absolute;
		inset: 0;
		opacity: 0;
		width: 100%;
		height: 100%;
		cursor: pointer;
	}
	.be-photo-overlay {
		position: absolute;
		right: 8px;
		bottom: 8px;
		width: 28px;
		height: 28px;
		border-radius: 999px;
		background: rgba(0, 0, 0, 0.55);
		color: #fff;
		display: flex;
		align-items: center;
		justify-content: center;
		font-size: 14px;
		pointer-events: none;
	}
	.be-photo-mark {
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 56px;
		color: rgba(255, 255, 255, 0.94);
		letter-spacing: -0.02em;
	}
	.be-photo-cap {
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-3);
		margin-top: 8px;
	}
	.be-photo-actions {
		display: flex;
		gap: 8px;
		margin-top: 2px;
	}
	.be-photo-link {
		background: transparent;
		border: 0;
		padding: 0;
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-3);
		text-decoration: underline;
		text-underline-offset: 2px;
		cursor: pointer;
	}
	.be-photo-link:hover {
		color: var(--fg-1);
	}
	.be-photo-error {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--danger);
		line-height: 1.5;
	}
	.be-photo-sub {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-muted);
		line-height: 1.5;
	}
	.be-toc {
		display: flex;
		flex-direction: column;
		gap: 1px;
	}
	.be-toc-item {
		display: inline-flex;
		gap: 10px;
		align-items: center;
		background: transparent;
		border: 0;
		color: var(--fg-3);
		text-align: left;
		font-family: var(--font-sans);
		font-size: 12px;
		padding: 6px 8px;
		border-radius: var(--radius-sm);
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
	}
	.be-toc-item:hover {
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.04);
	}
	.be-toc-n {
		font-family: var(--font-mono);
		font-size: 10px;
		color: var(--fg-muted);
	}
	.be-rail-help {
		display: flex;
		gap: 8px;
		align-items: flex-start;
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-3);
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-sm);
		padding: 10px;
		line-height: 1.5;
	}
	.be-rail-help :global(svg) {
		color: var(--fg-accent);
		font-size: 14px;
	}
	.be-req {
		color: var(--fg-accent);
		font-weight: 700;
	}

	/* Main form */
	.be-main {
		display: flex;
		flex-direction: column;
		gap: 24px;
		min-width: 0;
	}
	.be-block {
		background: rgba(var(--tint-rgb), 0.025);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-md);
		overflow: hidden;
	}
	.be-block-head {
		display: flex;
		gap: 12px;
		align-items: flex-start;
		padding: 16px 18px 4px;
	}
	.be-block-n {
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--fg-muted);
		margin-top: 4px;
	}
	.be-block-title {
		font-family: var(--font-serif);
		font-size: 19px;
		font-weight: 500;
		color: var(--fg-1);
		letter-spacing: -0.01em;
		margin: 0;
	}
	.be-block-sub {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
		margin-top: 2px;
		line-height: 1.45;
	}
	.be-block-body {
		display: flex;
		flex-direction: column;
		gap: 14px;
		padding: 14px 18px 18px;
	}
	.be-grid2 {
		display: grid;
		grid-template-columns: repeat(2, 1fr);
		gap: 12px;
		/* Don't stretch cells to row height. When one cell has extra
		   content beneath the primary control (e.g. Bag size's presets
		   row), the sibling cell stays at its
		   natural height so its label + control stay glued at the top of
		   the row — keeping all steppers aligned across the grid. */
		align-items: start;
	}
	@media (max-width: 680px) {
		.be-grid2 {
			grid-template-columns: 1fr;
		}
	}

	.be-frow {
		display: grid;
		grid-template-columns: 1fr 1.8fr;
		gap: 16px;
		align-items: flex-start;
	}
	.be-frow-stack {
		grid-template-columns: 1fr;
		gap: 6px;
	}
	@media (max-width: 680px) {
		.be-frow:not(.be-frow-stack) {
			grid-template-columns: 1fr;
			gap: 6px;
		}
	}
	.be-frow-l {
		display: flex;
		flex-direction: column;
		gap: 2px;
		padding-top: 4px;
	}
	.be-frow-stack .be-frow-l {
		padding-top: 0;
	}
	.be-frow-label {
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-1);
	}
	.be-frow-sub {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-3);
		line-height: 1.4;
	}
	.be-frow-r {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.be-input {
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
		/* Match the QuickStepper's `.qcs-row` height (4px padding + 36px
		   button + 4px padding = 44px) so an `<input>` and a stepper
		   sitting in adjacent grid cells line up vertically with no
		   per-row tweaks. */
		min-height: 44px;
	}
	.be-input:focus {
		border-color: var(--copper-400);
	}
	.be-input.is-invalid {
		border-color: var(--danger);
	}
	.be-textarea {
		resize: vertical;
		min-height: 80px;
		line-height: 1.5;
	}
	.be-required {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--danger);
	}
	/* Right-align the value column. Used on the Mix row so the small
	   segmented control sits flush right rather than floating left of a
	   long blank gutter. */
	.be-frow-r-end {
		align-items: flex-end;
	}

	/* Segmented (Mix). `.be-seg-sm` matches the `.st-segment` from the
	   settings panel — same 3px padded shell, 5px/12px button hit area,
	   11px label — so the editor and settings read as one design
	   family. */
	.be-seg {
		display: inline-flex;
		gap: 4px;
		background: rgba(var(--tint-rgb), 0.04);
		padding: 4px;
		border-radius: var(--radius-pill);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.be-seg-sm {
		padding: 3px;
	}
	.be-seg-opt {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 6px 14px;
		border: 0;
		background: transparent;
		color: var(--fg-3);
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 500;
		cursor: pointer;
		border-radius: var(--radius-pill);
		transition: all var(--dur-1) var(--ease);
	}
	.be-seg-sm .be-seg-opt {
		padding: 5px 12px;
		font-size: 11px;
	}
	.be-seg-opt:hover {
		color: var(--fg-1);
	}
	.be-seg-opt.is-on {
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	/* Date input — used for the Roasted on / Opened on rows. Inherits
	   `width: 100%` from `.be-input` so two date pickers in a `.be-grid2`
	   split the card width equally (when wrapped to a single column they
	   each fill the column). No hardcoded pixel cap — locale-driven
	   content length is handled by the browser's date control. */
	.be-input-date {
		width: 100%;
	}

	/* Flag row */
	.be-flagrow {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
	}
	.be-flag {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		padding: 7px 12px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
		border-radius: var(--radius-pill);
		color: rgba(var(--tint-rgb), 0.7);
		font-family: var(--font-sans);
		font-size: 12px;
	}
	.be-flag :global(svg) {
		font-size: 13px;
		color: var(--fg-3);
	}
	.be-flag.is-on {
		color: var(--fg-accent);
		border-color: var(--copper-400);
		background: rgba(var(--copper-rgb), 0.08);
	}
	.be-flag.is-on :global(svg) {
		color: var(--fg-accent);
	}

	/* Bag presets — centered so the 6 chips visually anchor under the
	   stepper rather than left-aligning against an empty right gutter. */
	.be-presets {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: 4px;
	}
	.be-preset {
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
		color: var(--fg-1);
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 10px;
		padding: 3px 8px;
		border-radius: var(--radius-pill);
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
	}
	.be-preset em {
		font-style: normal;
		color: var(--fg-3);
	}
	.be-preset:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.be-preset.is-on {
		background: rgba(var(--copper-rgb), 0.16);
		border-color: var(--copper-400);
		color: var(--fg-accent);
	}
	.be-preset.is-on em {
		color: var(--fg-accent);
	}

	/* Rating */
	.be-rating {
		display: inline-flex;
		gap: 2px;
	}
	/* Foot */
	.be-foot {
		display: flex;
		gap: 8px;
		justify-content: flex-end;
		align-items: center;
		padding-top: 8px;
		flex-wrap: wrap;
	}
	/* Pushes the delete control to the left edge; Cancel/Save stay right. */
	.be-foot-del {
		margin-right: auto;
	}
</style>
