<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import RecipeMigrationNotice from '#lib/components/brew/RecipeMigrationNotice.svelte';
	import { recipesOffLine } from '#lib/history/opening.svelte.js';
	import { menuKeyboard } from '#lib/a11y/focus.js';
	import { docRecipeLine } from '#lib/brew/recipe-run.svelte.js';
	import DotsThreeVerticalIcon from 'phosphor-svelte/lib/DotsThreeVerticalIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import ShareNetworkIcon from 'phosphor-svelte/lib/ShareNetworkIcon';
	import RecipeDocEditor from '#lib/components/recipes/RecipeDocEditor.svelte';
	import NewRecipeSheet from '#lib/components/recipes/NewRecipeSheet.svelte';
	import RecipeImportSheet from '#lib/components/recipes/RecipeImportSheet.svelte';
	import RecipeShareSheet from '#lib/components/recipes/RecipeShareSheet.svelte';
	import { importLibrary, importPreview, recipeFileLimits, type RecipeDocJson } from '#lib/brew/recipe-doc.js';
	import DownloadSimpleIcon from 'phosphor-svelte/lib/DownloadSimpleIcon';
	import MagnifyingGlassIcon from 'phosphor-svelte/lib/MagnifyingGlassIcon';
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import UploadSimpleIcon from 'phosphor-svelte/lib/UploadSimpleIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	/**
	 * Profiles — the `/profiles` route: the profile library, ported from
	 * `ProfilesPage` in `profiles-page.jsx`.
	 *
	 * The header (title, saved / pinned counts, search, Import, "+ New"), the
	 * filter strip (All / Pinned, roast filters, derived tag chips with count
	 * badges, sort) and a responsive grid of `ProfileCard`s + a dashed "New
	 * profile" tile.
	 *
	 * ## Real vs. stubbed
	 *
	 * The library is **real**: built-in profiles come from the wasm core, custom
	 * profiles from `localStorage` — both via `lib/profiles`. Search, filtering,
	 * sorting, pinning, duplicating, deleting, "Load on Brew" (which now also
	 * eagerly uploads to a connected DE1 via the orchestrator's `onActivate`
	 * hook), Import (legacy `.tcl` + community-v2 `.json` + `.jsonl` bundles)
	 * and Export are all wired.
	 */
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import {
		getProfileStore,
		importProfileFiles,
		importSummary,
		exportProfileFile,
		type CremaProfile
	} from '#lib/profiles/index.js';
	import {
		getRecipeStore,
		isBuiltinRecipe,
		type DocRecipe,
		recipeEstimateLabel
	} from '#lib/brew/recipes.svelte.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import MethodMark from '#lib/components/brewlog/MethodMark.svelte';
	import RecipeIcon from '#lib/components/recipes/RecipeIcon.svelte';
	import RecipeCredit from '#lib/components/brewlog/RecipeCredit.svelte';
	import RecipeNotes from '#lib/components/brewlog/RecipeNotes.svelte';
	import TrashIcon from 'phosphor-svelte/lib/TrashIcon';
	import type { BrewRecipe } from '#lib/core/crema-core.js';
	import { BrewStepKind } from '#lib/core/crema-core.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { ProfileCard } from '#lib/components/profiles/index.js';
	import SortPill from '#lib/components/shared/SortPill.svelte';
	import FilterPills from '#lib/components/shared/FilterPills.svelte';
	import { profileLibraryView, profileSortKeys } from '#lib/profiles/library-view.js';
	import { ProfileSort, ProfileStatus as CoreProfileStatus } from '#lib/core/crema-core.js';
	import { downloadBlob, filenameStamp } from '#lib/utils/download.js';
	import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { getBeanStore } from '#lib/bean/index.js';
	import { bagsPreferring } from '#lib/profiles/delete-confirm.js';
	import { confirmText, deleteBrewMethodText, deleteProfileText } from '#lib/components/shared/confirm-copy.js';
	import CustomMethodDialog from '#lib/components/brewlog/CustomMethodDialog.svelte';
	import type { CustomBrewMethod } from '#lib/core/crema-core.js';
	import {
		METHOD_STYLES,
		getCustomMethodStore
	} from '#lib/brew/custom-methods.svelte.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import PhoneChipRow from '#lib/shell/PhoneChipRow.svelte';
	import PhoneFab from '#lib/shell/PhoneFab.svelte';
	import PhoneOverflowSheet, { type OverflowItem } from '#lib/shell/PhoneOverflowSheet.svelte';
	import PhoneSearch from '#lib/shell/PhoneSearch.svelte';
	import PhoneSortPill from '#lib/shell/PhoneSortPill.svelte';
	import ArchiveIcon from 'phosphor-svelte/lib/ArchiveIcon';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import CopyIcon from 'phosphor-svelte/lib/CopyIcon';
	import StarIcon from 'phosphor-svelte/lib/StarIcon';
	import CheckCircleIcon from 'phosphor-svelte/lib/CheckCircleIcon';
	import FavoriteStar from '#lib/components/shared/FavoriteStar.svelte';
	import PhoneProfileCard from '#lib/components/profiles/PhoneProfileCard.svelte';
	import { recallView } from '#lib/state/view-memory.js';
	import { persistView, useScrollMemory } from '#lib/state/use-view-memory.svelte.js';
	import { brewRecipe, loadProfile } from '#lib/brew/load-verdict.js';

	const store = getProfileStore();
	const ctx = getCremaAppContext();

	/**
	 * Outcome of the most recent import — `null` when no import has been
	 * attempted in this session. Drives a dismissible banner below the
	 * page header (mirrors the History page pattern).
	 */
	let importBanner = $state<
		{ kind: 'success'; message: string } |
		{ kind: 'error'; message: string } |
		null>(null);

	let importing = $state(false);

	// Kick off the one-time built-in load (no-op if already loaded).
	void store.ensureLoaded();

	/** The full library — built-ins (core) + custom (localStorage). */
	const profiles = $derived(store.all);

	// ── Filter / sort state ──────────────────────────────────────────────
	/** The search query. */
	let q = $state('');
	/**
	 * The filter rail is two independent axes (#124): `status` picks the
	 * subset (All / Pinned / Hidden built-ins) and `facet` narrows it (a
	 * roast, `b:<beverage>` or `t:<custom tag>`, or null). Hidden used to
	 * share one single-select value with the facets, so browsing the hidden
	 * built-ins dropped the roast / beverage / tag filter.
	 */
	type ProfileStatus = 'all' | 'pinned' | 'hidden';
	let status = $state<ProfileStatus>('all');
	let facet = $state<string | null>(null);
	/** The active sort key. */
	type SortKey = `${ProfileSort}`;
	type SortDir = 'asc' | 'desc';
	let sort = $state<SortKey>('recent');
	let sortDir = $state<SortDir>('desc');

	/**
	 * The sort pills, from the core (#623: Recent, newest first, is the
	 * default). Click the active one to flip direction; click another to
	 * switch keys, which start ascending (the default key starts as the core
	 * says).
	 */
	const SORT_KEYS = profileSortKeys();
	const SORT_OPTIONS: ReadonlyArray<{ id: SortKey; label: string; defaultDir: SortDir }> =
		SORT_KEYS.keys.map((k) => ({
			id: k.key as SortKey,
			label: k.label,
			defaultDir: k.key === SORT_KEYS.defaultKey && SORT_KEYS.defaultDescending ? 'desc' : 'asc'
		}));

	/**
	 * The library as the core draws it (#623): the rows in display order
	 * (status, facet and search; the sort; the loaded profile, then pinned,
	 * floated on every sort), the status in effect and the chips with their
	 * faceted counts.
	 */
	const view = $derived(
		profileLibraryView(profiles, store.hiddenBuiltinProfiles, {
			status: status as CoreProfileStatus,
			facet: facet ?? undefined,
			text: q,
			sort: sort as ProfileSort,
			descending: sortDir === 'desc',
			activeId: store.activeId ?? undefined
		})
	);
	const roasts = $derived(view.facetChips.filter((c) => !c.id.includes(':')));
	const beverageFacets = $derived(view.facetChips.filter((c) => c.id.startsWith('b:')));
	const customTags = $derived(view.facetChips.filter((c) => c.id.startsWith('t:')));

	/** The pinned count, for the header sub-line. */
	const pinnedCount = $derived(profiles.filter((p) => p.pinned).length);

	/** Whether the "Hidden" status is in effect (it falls back to All once nothing is hidden). */
	const showingHidden = $derived(view.status === CoreProfileStatus.Hidden);
	/**
	 * Recipes only (`?filter=recipes`): Brew's "All recipes →" opens the
	 * library on its recipes, with the profiles out of the way. In the URL, so
	 * the link (and a reload, and Back) lands on the same view.
	 */
	const recipesOnly = $derived(page.url.searchParams.get('filter') === 'recipes');
	/** Profiles only (`?filter=profiles`), the Library's other section chip. */
	const profilesOnly = $derived(page.url.searchParams.get('filter') === 'profiles');
	/** The Library's section chips (recipes-unified §1.3): All · Recipes · Profiles. */
	type LibrarySection = 'all' | 'recipes' | 'profiles';
	const section = $derived<LibrarySection>(recipesOnly ? 'recipes' : profilesOnly ? 'profiles' : 'all');
	const SECTIONS: readonly { id: LibrarySection; label: string }[] = [
		{ id: 'all', label: 'All' },
		{ id: 'recipes', label: 'Recipes' },
		{ id: 'profiles', label: 'Profiles' }
	];
	/** Show one section, or both, in place (the URL keeps it for Back and a reload). */
	function showSection(id: LibrarySection): void {
		const base = resolve('/profiles');
		void goto(id === 'all' ? base : `${base}?filter=${id}`, { replaceState: true });
	}
	/** Status chip counts — given the facet and the search (the core's). */
	const statusCounts = $derived({
		all: view.statusChips.find((c) => c.id === 'all')?.count ?? 0,
		pinned: view.statusChips.find((c) => c.id === 'pinned')?.count ?? 0,
		hidden: view.statusChips.find((c) => c.id === 'hidden')?.count ?? 0
	});

	/**
	 * The flat pill list passed to `FilterPills`. Built from the same
	 * `roasts` / `beverageFacets` / `customTags` derivations the inline
	 * markup used; just funnels through `divider` / `groupLabel` sentinel
	 * entries to keep the visual rhythm.
	 */
	interface FilterPillItem {
		id: string;
		label?: string;
		count?: number;
		selected?: boolean;
		icon?: string;
		iconStyle?: string;
		divider?: boolean;
		groupLabel?: string;
		custom?: boolean;
		title?: string;
	}
	const filterPills = $derived.by(() => {
		const items: FilterPillItem[] = [
			{
				id: 'all',
				label: 'All',
				count: statusCounts.all,
				selected: view.status === CoreProfileStatus.All
			},
			{
				id: 'pinned',
				label: 'Favorites',
				icon: 'ph-fill ph-star',
				iconStyle: 'font-size:11px;color:var(--fg-accent)',
				count: statusCounts.pinned,
				selected: view.status === CoreProfileStatus.Pinned
			}
		];
		if (view.statusChips.some((c) => c.id === 'hidden')) {
			items.push({
				id: 'hidden',
				label: 'Hidden',
				icon: 'ph ph-eye-slash',
				iconStyle: 'font-size:11px',
				count: statusCounts.hidden,
				selected: view.status === CoreProfileStatus.Hidden,
				title: "Show built-in profiles you've hidden — click their eye icon to restore"
			});
		}
		items.push({ id: '__div1', divider: true });
		items.push({ id: '__roast', groupLabel: 'Roast' });
		for (const r of roasts) {
			items.push({
				id: r.id,
				label: r.label,
				count: r.count,
				selected: facet === r.id
			});
		}
		if (beverageFacets.length > 0) {
			items.push({ id: '__div2', divider: true });
			items.push({ id: '__beverage', groupLabel: 'Beverage' });
			for (const b of beverageFacets) {
				items.push({
					id: b.id,
					label: b.label,
					count: b.count,
					selected: facet === b.id
				});
			}
		}
		if (customTags.length > 0) {
			items.push({ id: '__div3', divider: true });
			items.push({ id: '__tags', groupLabel: 'Tags' });
			for (const t of customTags) {
				items.push({
					id: t.id,
					label: t.label,
					count: t.count,
					selected: facet === t.id,
					custom: true
				});
			}
		}
		return items;
	});

	/** The profiles the grid renders, in the core's order. */
	const filtered = $derived.by(() => {
		const byId = new Map([...profiles, ...store.hiddenBuiltinProfiles].map((p) => [p.id, p]));
		return view.ids.flatMap((id) => {
			const p = byId.get(id);
			return p ? [p] : [];
		});
	});

	// ── Card actions ─────────────────────────────────────────────────────
	/**
	 * Load a profile on Brew — mark it active and upload it to the DE1.
	 *
	 * Two pieces of state move:
	 * - `store.setActive(id)` flips the local UI selection (the active outline
	 *   on the profile card tracks this immediately, so a click feels
	 *   responsive). The brew dashboard's header also reads
	 *   `activeProfile?.name` as a fallback during the upload window for
	 *   the same instant-feedback reason.
	 * - `app.setDesiredProfile(...)` hands the profile to the core, whose
	 *   profile sync ships it to the DE1 over BLE; on
	 *   success the orchestrator emits `ProfileUploadCompleted`, which sets
	 *   `ui.activeProfileName` so the brew page header pins to what's
	 *   *actually* on the machine. On failure the field stays at the prior
	 *   value — the DE1 didn't accept this one, so the previous profile is
	 *   still loaded.
	 *
	 * If no DE1 is connected the core keeps it as the desired profile and
	 * uploads it on the next connect.
	 *
	 * Refused with the lock's note while a shot or a guided brew runs, as
	 * Brew's picker is (the core's `profile_load_verdict`, #650).
	 */
	function loadOnBrew(id: string): void {
		if (!loadProfile(id)) return;
		const profile = store.get(id);
		const app = ctx().app;
		if (profile && app) {
			// The core's desired profile; its profile sync uploads it unless
			// the DE1 already holds it.
			void app.setDesiredProfile(profile);
		}
	}

	/** Duplicate a profile into a new custom profile, then open it for editing. */
	function duplicate(id: string): void {
		void goto(resolve(`profiles/${encodeURIComponent(id)}/edit?duplicate=1`));
	}

	/** Open a profile in the editor. */
	function edit(id: string): void {
		void goto(resolve(`profiles/${encodeURIComponent(id)}/edit`));
	}

	/** Toggle a profile's pinned state. */
	function togglePin(id: string): void {
		store.togglePin(id);
	}

	/**
	 * Three-mode handler routed by both the profile's source and
	 * whether the user is viewing the "Hidden" filter:
	 *
	 * - Hidden filter active + built-in → restore (un-hide).
	 * - Custom profile → hard delete (confirm).
	 * - Built-in (visible) → hide.
	 *
	 * Built-ins compile into the wasm binary so they can't be truly
	 * removed; hide-then-restore handles tidying. Hidden profiles
	 * surface via the "Hidden" filter pill, where this same handler
	 * runs the unhide branch.
	 */
	async function remove(id: string): Promise<void> {
		const profile = store.get(id) ?? store.hiddenBuiltinProfiles.find((p) => p.id === id);
		if (!profile) return;
		if (showingHidden && profile.source === 'builtin') {
			store.unhideBuiltin(id);
			// When the user empties the hide-set, the "Hidden" filter
			// pill disappears — and a stale `status === 'hidden'` would
			// leave them staring at an empty grid. Jump back to All so
			// the just-restored profile is visible in context.
			if (store.hiddenBuiltinCount === 0) status = 'all';
			return;
		}
		if (profile.source === 'builtin') {
			// Hiding loses nothing (#632): no confirm, and Undo puts it back.
			store.delete(id);
			toast.action(`Hid "${profile.name}"`, 'Undo', () => store.unhideBuiltin(id));
			return;
		}
		// Deleting clears every bag's preference for it (REVIEW-FINAL-2 N3): say how many.
		const text = deleteProfileText(profile.name, bagsPreferring(getBeanStore().allBeans, id));
		if (await confirmAction({ type: 'deleteProfile' }, text)) {
			store.delete(id);
		}
	}

	/**
	 * Two axes (#124). Status pills: re-clicking the active one resets to the
	 * `all` catch-all (which stays pinned). Facet pills: re-clicking the active
	 * one clears the facet.
	 */
	function onFilterPill(id: string): void {
		if (id === 'all' || id === 'pinned' || id === 'hidden') {
			status = status === id && id !== 'all' ? 'all' : id;
		} else {
			facet = facet === id ? null : id;
		}
	}

	/**
	 * When the user picks a new field (not just flipping direction), reapply
	 * that field's default direction so e.g. "Name" defaults to A→Z instead of
	 * inheriting the previous field's descending preference.
	 */
	function onSortChange(next: { field: string; direction: SortDir }): void {
		const previousField = sort;
		sort = next.field as SortKey;
		if (next.field !== previousField) {
			const opt = SORT_OPTIONS.find((s) => s.id === next.field);
			sortDir = opt?.defaultDir ?? next.direction;
		} else {
			sortDir = next.direction;
		}
	}

	// ── Phone arrangement (≤ 600 px, Android `PhoneProfilesScreen`) ──────
	/** The bar's Import opens the same file picker as the wide header's. */
	let importInput = $state<HTMLInputElement>();
	/** The profile whose ⋮ sheet is open. */
	let menuFor = $state<CremaProfile | null>(null);

	usePhoneBar(() => ({
		actions: [
			{
				id: 'import',
				label: importing ? 'Importing profiles' : 'Import profiles',
				icon: UploadSimpleIcon,
				disabled: importing,
				onclick: () => importInput?.click()
			},
			{
				id: 'export',
				label: 'Export profiles',
				icon: DownloadSimpleIcon,
				disabled: profiles.length === 0,
				onclick: exportAllProfiles
			},
			'settings'
		]
	}));

	const phoneChips = $derived(
		filterPills
			.filter((p) => !p.divider && !p.groupLabel)
			.map((p) => ({ ...p, icon: p.id === 'pinned' ? 'ph ph-star' : p.icon }))
	);
	/** Android's card sheet: everything that isn't on the card itself. */
	const menuItems = $derived.by<OverflowItem[]>(() => {
		const p = menuFor;
		if (!p) return [];
		const removeItem: OverflowItem =
			showingHidden
				? {
						id: 'restore',
						icon: ArrowCounterClockwiseIcon,
						label: 'Restore profile',
						dividerAbove: true,
						onclick: () => void remove(p.id)
					}
				: p.source === 'builtin'
					? {
							id: 'hide',
							icon: ArchiveIcon,
							label: 'Hide from library',
							sub: 'Built-in profile. Restore it from the Hidden filter.',
							dividerAbove: true,
							onclick: () => void remove(p.id)
						}
					: {
							id: 'delete',
							icon: TrashIcon,
							label: 'Delete profile',
							danger: true,
							dividerAbove: true,
							onclick: () => void remove(p.id)
						};
		return [
			{
				id: 'pin',
				icon: StarIcon,
				label: p.pinned ? 'Remove from favorites' : 'Add to favorites',
				onclick: () => togglePin(p.id)
			},
			{ id: 'duplicate', icon: CopyIcon, label: 'Duplicate', onclick: () => duplicate(p.id) },
			{
				id: 'download',
				icon: DownloadSimpleIcon,
				label: 'Download',
				sub: 'Export as .json profile',
				onclick: () => exportProfile(p.id)
			},
			removeItem
		];
	});

	/**
	 * Export the library's profiles as one `.jsonl` file — one community-v2
	 * profile per line, written by the core. The set and order are the core's
	 * `profiles_to_export` (#634): built-ins first, hidden ones left out, then
	 * customs, as Android exports. The file round-trips through Import.
	 */
	function exportAllProfiles(): void {
		const exportable = store.exportable;
		if (exportable.length === 0) return;
		try {
			const blob = new Blob([exportProfileFile(exportable)], { type: 'application/x-ndjson' });
			downloadBlob(`crema-profiles-${filenameStamp()}.jsonl`, blob);
		} catch (e) {
			importBanner = {
				kind: 'error',
				message: `Could not export the profiles: ${e instanceof Error ? e.message : String(e)}`
			};
		}
	}

	/** Export one profile as a community-v2 `.json` file, written by the core. */
	function exportProfile(id: string): void {
		const profile = store.get(id);
		if (!profile) return;
		try {
			const safeName = (profile.name || 'profile').replace(/[^\w.-]+/g, '_');
			const blob = new Blob([exportProfileFile([profile])], { type: 'application/json' });
			downloadBlob(`${safeName}.json`, blob);
		} catch (e) {
			importBanner = {
				kind: 'error',
				message: `Could not export "${profile.name}": ${e instanceof Error ? e.message : String(e)}`
			};
		}
	}

	/**
	 * Hand-off from the hidden `<input type="file">` to the core's profile-file
	 * reader, which takes any profile file (community v2 `.json`, a `.jsonl`
	 * bundle, a de1app `.tcl`, a Crema backup, an Android export) whatever its
	 * extension, and returns fresh custom profiles to save.
	 */
	async function onImportFilesChosen(event: Event): Promise<void> {
		const input = event.currentTarget as HTMLInputElement;
		// Copy first: Chromium empties the same FileList when the value is reset.
		const files = input.files ? [...input.files] : [];
		input.value = '';
		if (files.length === 0) return;
		// A recipe file opens the recipe import (R11).
		if (files.length === 1) {
			const [file] = files;
			const { maxBytes, tooLarge } = recipeFileLimits();
			if (file.size <= maxBytes) {
				const text = await file.text();
				if (isRecipeFile(file.name, text)) {
					recipeImport = { text, fileName: file.name };
					return;
				}
			} else if (isRecipeName(file.name)) {
				// Turned away unread. Another large file may hold profiles.
				importBanner = { kind: 'error', message: `${file.name}: ${tooLarge}` };
				return;
			}
		}
		importing = true;
		importBanner = null;
		// The whole library — hidden built-ins included — so a re-import is
		// counted as already there, not added twice.
		const result = await importProfileFiles(
			files,
			(p) => store.save(p),
			() => [...store.all, ...store.hiddenBuiltinProfiles]
		);
		importing = false;
		importBanner = importSummary(result);
	}

	/** Whether a card is the active profile. */
	const activeId = $derived(store.activeId);

	// ── Brew recipes — the guided-brew plans (issue #10) ─────────────────
	// A second library section: unlike machine profiles these are
	// followed by hand, never uploaded to the DE1. Authored here; Brew's
	// Profile picker (its Manual tab) picks them, and Manual mode runs them
	// and edits the selected one in place (its own RecipeEditor modal).
	const recipeStore = getRecipeStore();

	/** Reveal the hidden built-in recipes (with an Unhide door). */
	let showHiddenRecipes = $state(false);
	const hiddenRecipeCount = $derived(recipeStore.hiddenBuiltinIds.length);
	$effect(() => {
		if (hiddenRecipeCount === 0) showHiddenRecipes = false;
	});

	// ── Keep this view across round trips (#123) ─────────────────────────
	// The profile editor returns with a fresh navigation, which used to land
	// on an unfiltered library scrolled to the top. Search / facet / sort come
	// back from the view memory, and the scroll position per status + facet +
	// sort —
	// to the same card, even when the edit added (a duplicate) or removed one.
	{
		const saved = recallView<{
			q: string;
			status: ProfileStatus;
			facet: string | null;
			sort: SortKey;
			sortDir: SortDir;
			showHiddenRecipes: boolean;
		}>('profiles', {
			q: '',
			status: 'all',
			facet: null,
			sort: 'recent',
			sortDir: 'desc',
			showHiddenRecipes: false
		});
		q = saved.q;
		// Both #124 axes: the status subset and the roast / beverage / tag facet.
		status = (['all', 'pinned', 'hidden'] as const).includes(saved.status) ? saved.status : 'all';
		facet = saved.facet;
		// A key the core no longer offers opens on the default (#623).
		if (SORT_OPTIONS.some((o) => o.id === saved.sort)) {
			sort = saved.sort;
			sortDir = saved.sortDir;
		}
		showHiddenRecipes = saved.showHiddenRecipes;
	}
	persistView('profiles', () => ({ q, status, facet, sort, sortDir, showHiddenRecipes }));
	useScrollMemory({
		key: () => `profiles|${status}|${facet ?? ''}|${sort}-${sortDir}|${showHiddenRecipes}`
	});

	/**
	 * The library — the user's recipes plus the credited built-ins (hidden
	 * ones only when revealed), grouped by method in label order: within a
	 * group the core's library order (§5.1: favorites in the user's order, then
	 * by last made, then by name). Honors the page search.
	 */
	const recipeGroups = $derived.by(() => {
		const query = q.trim().toLowerCase();
		const builtins = showHiddenRecipes ? recipeStore.builtins : recipeStore.visibleBuiltins;
		const all = [...recipeStore.all, ...builtins];
		const list =
			query === ''
				? all
				: all.filter(
						(r) =>
							r.name.toLowerCase().includes(query) ||
							methodLabel(r.method).toLowerCase().includes(query) ||
							r.method.toLowerCase().includes(query) ||
							(r.credit ?? '').toLowerCase().includes(query)
					);
		const groups = new Map<string, BrewRecipe[]>();

		for (const r of recipeStore.inLibraryOrder(list)) groups.set(r.method, [...groups.get(r.method) ?? [], r]);

		return [...groups.entries()].sort(([a], [b]) => methodLabel(a).localeCompare(methodLabel(b))).map(([method, recipes]) => ({ method, recipes }));
	});

	/** Whether the page search finds a recipe only the step editor shows. */
	function docMatches(r: DocRecipe): boolean {
		const query = q.trim().toLowerCase();
		return query === '' || [r.name, r.notes, r.credit, docRecipeLine(r)].some((s) => s?.toLowerCase().includes(query));
	}
	const ownDocs = $derived(recipeStore.inLibraryOrder(recipeStore.docOnlyRows.filter(docMatches)));
	const unusableDocs = $derived(recipeStore.unusableRows.filter((r) => r.name.toLowerCase().includes(q.trim().toLowerCase())));
	/** The built-in drinks (#1488), last: the person's own recipes stay on top. */
	const drinks = $derived(recipeStore.inLibraryOrder(recipeStore.drinkRows.filter((r) => (showHiddenRecipes || !recipeStore.isHidden(r.id)) && docMatches(r))));

	// ── The one editor, New recipe and recipe import (R11, recipe boot) ──
	let docEditing = $state<{ doc: RecipeDocJson; isNew: boolean } | null>(null);
	let newSheet = $state(false);
	let recipeImport = $state<{ text: string; fileName: string } | null>(null);

	/** Open a stored recipe (or a built-in, read only) in the one editor. */
	function editDoc(id: string): void {
		const doc = recipeStore.doc(id);
		if (doc) docEditing = { doc, isNew: false };
	}

	/** The recipe in the share sheet. */
	let docSharing = $state.raw<RecipeDocJson | null>(null);

	/** A card menu's Share… (R11). */
	function shareItems(id: string): OverflowItem[] {
		const doc = recipeStore.doc(id);
		return doc ? [{ id: 'share', icon: ShareNetworkIcon, label: 'Share…', onclick: () => (docSharing = doc) }] : [];
	}

	/** A Crema share file by name, else anything the recipe importer reads. */
	const isRecipeName = (name: string): boolean => name.toLowerCase().endsWith('.crema-recipe.json');
	function isRecipeFile(name: string, text: string): boolean {
		if (isRecipeName(name)) return true;
		try {
			importPreview(text, importLibrary([], []));
			return true;
		} catch {
			return false;
		}
	}

	// ── Your methods — the user's own brewers (issue #10 feedback) ───────
	const customMethods = getCustomMethodStore();
	/** The add / edit dialog: `null` closed, `'new'` adding, else the method being edited. */
	let methodDialog = $state<CustomBrewMethod | 'new' | null>(null);

	function styleLabel(m: CustomBrewMethod): string {
		return METHOD_STYLES.find((s) => s.id === m.style)?.label ?? 'Pour-over';
	}

	/**
	 * Delete (tombstone) a method. Past brews keep its name; the user's
	 * recipes for it are kept, still runnable and labelled — deleting them
	 * too is one more door in the recipe list, not a second prompt here.
	 */
	async function removeMethod(m: CustomBrewMethod): Promise<void> {
		const n = recipeStore.all.filter((r) => r.method === m.id).length;
		if (await confirmAction({ type: 'deleteBrewMethod' }, deleteBrewMethodText(m.label, n))) {
			customMethods.remove(m.id);
		}
	}

	function newRecipe(): void {
		newSheet = true;
	}

	/**
	 * A card's Make it now (recipes-unified §3/§5.1, Android #1060/#1066): every recipe card,
	 * built-ins too. It goes to Brew with the recipe picked; the foot's one
	 * Start arms and starts it.
	 */
	function brewIt(id: string): void {
		if (brewRecipe(id)) void goto(resolve('/'));
	}

	/** Edit a user recipe: the one editor. */
	function editRecipe(r: BrewRecipe): void {
		editDoc(r.id);
	}

	/** A built-in's Hide or Unhide; `picker` is the page whose picker lists it. */
	function hideItem(id: string, picker: 'Scale' | 'Brew'): OverflowItem {
		const hidden = recipeStore.isHidden(id);
		return {
			id: 'hide',
			icon: hidden ? ArrowCounterClockwiseIcon : ArchiveIcon,
			label: hidden ? 'Unhide recipe' : 'Hide recipe',
			sub: hidden ? `Show it in the library and the ${picker} picker again` : `Hide it from the library and the ${picker} picker`,
			dividerAbove: true,
			onclick: () => (hidden ? recipeStore.unhide(id) : recipeStore.hide(id))
		};
	}

	/** The ⋯ of a recipe only the step editor shows, or of a built-in drink. */
	function docMenuItems(r: DocRecipe): OverflowItem[] {
		if (r.builtin) {
			return [
				{ id: 'duplicate', icon: CopyIcon, label: 'Duplicate to edit', onclick: () => duplicateDoc(r.id) },
				...shareItems(r.id),
				hideItem(r.id, 'Brew')
			];
		}
		return [
			{ id: 'edit', icon: PencilSimpleIcon, label: 'Edit', onclick: () => editDoc(r.id) },
			{ id: 'duplicate', icon: CopyIcon, label: 'Duplicate', onclick: () => duplicateDoc(r.id) },
			...shareItems(r.id)
		];
	}

	/** A recipe card's ⋯: everything that isn't its Make it now (Android's card menu). */
	function recipeMenuItems(r: BrewRecipe): OverflowItem[] {
		const builtin = isBuiltinRecipe(r.id);
		const items: OverflowItem[] = builtin
			? [{ id: 'duplicate', icon: CopyIcon, label: 'Duplicate to edit', onclick: () => duplicateRecipe(r) }]
			: [
					{ id: 'edit', icon: PencilSimpleIcon, label: 'Edit', onclick: () => editRecipe(r) },
					{ id: 'duplicate', icon: CopyIcon, label: 'Duplicate', onclick: () => duplicateRecipe(r) }
				];
		if (!isDefaultRecipe(r)) {
			items.push({
				id: 'default',
				icon: CheckCircleIcon,
				label: 'Make default',
				sub: `The Scale page opens it for ${methodLabel(r.method)}`,
				onclick: () => recipeStore.touch(r)
			});
		}
		items.push(
			...shareItems(r.id),
			builtin
				? hideItem(r.id, 'Scale')
				: { id: 'delete', icon: TrashIcon, label: 'Delete recipe', danger: true, dividerAbove: true, onclick: () => void removeRecipe(r) }
		);
		return items;
	}

	/** The open recipe card menu: a sheet on a phone, a menu under its ⋯ on a wide screen. */
	let recipeMenu = $state<{ key: string; title: string; items: OverflowItem[] } | null>(null);
	function toggleRecipeMenu(key: string, title: string, items: () => OverflowItem[]): void {
		recipeMenu = recipeMenu?.key === key ? null : { key, title, items: items() };
	}
	function pickRecipeMenu(item: OverflowItem): void {
		recipeMenu = null;
		item.onclick();
	}

	/** "Duplicate" (a user recipe) / "Duplicate to edit" (a built-in):
	 *  save a credited copy and open it in the editor. */
	function duplicateRecipe(r: BrewRecipe): void {
		const copy = recipeStore.duplicate(r.id);
		if (copy) editDoc(copy.id);
	}

	/** "Duplicate" on a recipe only the step editor shows. */
	function duplicateDoc(id: string): void {
		const copy = recipeStore.duplicateDoc(id);
		if (copy) editDoc(copy);
		else toast.error("Couldn't duplicate it");
	}

	async function removeRecipe(r: { id: string; name: string }): Promise<void> {
		if (await confirmAction({ type: 'deleteRecipe' }, confirmText({ type: 'deleteRecipe', content: r.name }))) {
			recipeStore.remove(r.id);
		}
	}

	/** Whether `r` is what the Scale page opens for its method. */
	function isDefaultRecipe(r: BrewRecipe): boolean {
		return recipeStore.isDefault(r);
	}

	const RECIPE_KIND_LABEL: Record<string, string> = {
		[BrewStepKind.Bloom]: 'Bloom',
		[BrewStepKind.Pour]: 'Pour',
		[BrewStepKind.Wait]: 'Wait',
		[BrewStepKind.Steep]: 'Steep',
		[BrewStepKind.Stir]: 'Stir',
		[BrewStepKind.Press]: 'Press',
		[BrewStepKind.Drawdown]: 'Drawdown',
		[BrewStepKind.Other]: 'Step'
	};

	/** "Bloom → Pour → Wait → Pour → Drawdown" — the card's plan line. */
	function stepChain(r: BrewRecipe): string {
		return (r.steps ?? []).map((s) => RECIPE_KIND_LABEL[s.kind] ?? 'Step').join(' → ');
	}

</script>

<svelte:head>
	<title>Crema — Library</title>
</svelte:head>

<div class="pp-page">
	<!-- Header -->
	<div class="pp-head">
		<div class="pp-head-l">
			<div class="t-eyebrow phone-bar-eyebrow" style="color:var(--fg-3)">Recipes and profiles</div>
			<h1 class="t-page-title pp-title phone-bar-title">Library</h1>
			<div class="pp-sub">
				{#if store.loaded}
					{profiles.length} profiles · {pinnedCount} {pinnedCount === 1 ? 'favorite' : 'favorites'}
				{:else}
					Loading built-in profiles…
				{/if}
			</div>
		</div>
		{#if phoneLayout.current}
			<input
				bind:this={importInput}
				class="pp-pimport"
				type="file"
				accept=".tcl,.json,.jsonl"
				multiple
				tabindex="-1"
				aria-hidden="true"
				disabled={importing}
				onchange={onImportFilesChosen}
			/>
		{:else}
		<div class="pp-head-r">
			<div class="pp-search">
				<MagnifyingGlassIcon aria-hidden="true" />
				<input bind:value={q} aria-label="Search profiles" placeholder="Search profiles, beans, notes…" />
				{#if q}
					<button
						class="pp-search-clear"
						aria-label="Clear search"
						onclick={() => q = ''}
					><XIcon aria-hidden="true" /></button>
				{/if}
			</div>
			<!-- Import: pick one-or-many community v2 .json or legacy
			     .tcl profile files. The hidden <input> is wrapped in a
			     label styled like the other header buttons so it
			     matches `.pp-btn-secondary`. -->
			<label
				class="pp-btn pp-btn-secondary pp-import"
				class:pp-import-disabled={importing}
				title="Import community v2 .json or legacy .tcl files, or a .jsonl bundle (one v2 profile per line)"
			>
				<UploadSimpleIcon aria-hidden="true" />
				<span>{importing ? 'Importing…' : 'Import profile or recipe…'}</span>
				<input
					type="file"
					accept=".tcl,.json,.jsonl"
					multiple
					disabled={importing}
					onchange={onImportFilesChosen}
				/>
			</label>
			<button
				class="pp-btn pp-btn-secondary"
				disabled={profiles.length === 0}
				onclick={exportAllProfiles}
				title="Download the library's profiles as one .jsonl file, one community-v2 profile per line. Hidden built-ins are left out."
			><DownloadSimpleIcon aria-hidden="true" /> Export</button>

			<button
				class="pp-btn pp-btn-primary"
				onclick={() => goto(resolve('profiles/new'))}
			><PlusIcon aria-hidden="true" /> New profile</button>
		</div>
		{/if}
	</div>

	{#if importBanner}
		<div
			class="pp-import-banner"
			class:pp-import-banner-ok={importBanner.kind === 'success'}
			class:pp-import-banner-err={importBanner.kind === 'error'}
			role="status"
		>
			<Icon
				cls={importBanner.kind === 'success' ? 'ph ph-check-circle' : 'ph ph-warning'}
				aria-hidden="true"
			 />
			<span>{importBanner.message}</span>
			<button
				type="button"
				class="pp-import-banner-close"
				aria-label="Dismiss"
				onclick={() => importBanner = null}
			><XIcon aria-hidden="true" /></button>
		</div>
	{/if}

	<div class="pp-sections" aria-label="Library sections">
		<FilterPills
			pills={SECTIONS.map((c) => ({ ...c, selected: section === c.id }))}
			onclick={(id) => showSection(id as LibrarySection)}
		/>
	</div>
	{#if recipesOnly && phoneLayout.current}
		<div class="pp-plist">
			<PhoneSearch bind:value={q} label="Search recipes" placeholder="Search recipes" />
		</div>
	{/if}

	<!-- ── Recipes (recipes-unified §1.3, §5.1): the Library's first
	     section. Hidden while browsing the profiles' Hidden archive, and
	     under the Profiles chip. -->
	{#if recipesOnly || (!profilesOnly && !showingHidden)}
		<div class="pp-recipes" class:pp-recipes-only={recipesOnly} id="recipes">
			<div class="pp-recipes-head">
				<div>
					<h2 class="pp-recipes-title">Recipes</h2>
					{#if recipesOffLine()}
						<p class="pp-sub" data-testid="recipes-need-history">{recipesOffLine()}</p>
					{/if}
				</div>
				<button class="pp-btn pp-btn-secondary" onclick={newRecipe}>
					<PlusIcon aria-hidden="true" /> New recipe
				</button>
			</div>
			<RecipeMigrationNotice />
			<div class="pp-methods" aria-label="Your methods">
				<div class="pp-methods-head">
					<span class="pp-recipe-group-head" style="margin:0">Your methods</span>

					<button
						class="pp-link"
						onclick={() => methodDialog = 'new'}
					>+ Add method</button>
				</div>
				{#if customMethods.live.length === 0}
					<p class="pp-sub" style="margin:0">
						Brew with something that isn't listed? Add it — it joins every method picker.
					</p>
				{:else}
					<ul class="pp-methods-list">
						{#each customMethods.live as m (m.id)}
							<li class="pp-method">
								<MethodMark method={m.id} tile />
								<span class="pp-method-id">
									<span class="pp-method-name">{m.label}</span>
									<span class="pp-method-meta">{styleLabel(m)}</span>
								</span>
								<span class="pp-method-actions">
									<button class="pp-link" onclick={() => methodDialog = m}>Rename</button>
									<button class="pp-link" onclick={() => methodDialog = m}>Edit defaults</button>

									<button
										class="pp-link pp-link-danger"
										onclick={() => void removeMethod(m)}
									>Delete</button>
								</span>
							</li>
						{/each}
					</ul>
				{/if}
			</div>
			{#if hiddenRecipeCount > 0}
				<div class="pp-recipes-tools">
					<button
						class="pp-link"
						aria-pressed={showHiddenRecipes}
						onclick={() => showHiddenRecipes = !showHiddenRecipes}
					>
						{showHiddenRecipes ? 'Hide hidden built-ins' : `Show hidden (${hiddenRecipeCount})`}
					</button>
				</div>
			{/if}
			{#if ownDocs.length + unusableDocs.length > 0}
				<div class="pp-recipe-group" data-testid="doc-recipes">
					<div class="pp-recipe-group-head">Drinks and mixed recipes</div>
					<div class="pp-recipes-grid">
						{#each ownDocs as r (r.id)}{@render docCard(r)}{/each}
						{#each unusableDocs as r (r.id)}
							{@const name = r.name || 'Untitled recipe'}
							<!-- A recipe this build can't read: never made, opened or shared. -->
							<div class="pp-recipe-card" data-scroll-key={r.id} data-testid="unusable-recipe-card">
								<div class="pp-recipe-head">
									<RecipeIcon size={40} />
									<div class="pp-recipe-titles"><div class="pp-recipe-name">{name}</div></div>
								</div>
								<div class="pp-recipe-steps">{r.why}</div>
								{@render recipeActions(
									r.id,
									name,
									false,
									() => [{ id: 'delete', icon: TrashIcon, label: 'Delete recipe', danger: true, onclick: () => void removeRecipe({ id: r.id, name }) }],
									'espresso'
								)}
							</div>
						{/each}
					</div>
				</div>
			{/if}
			{#if recipeGroups.length > 0}
				{#each recipeGroups as g (g.method)}
					<div class="pp-recipe-group">
						<div class="pp-recipe-group-head">
							<MethodMark method={g.method} size={14} />
							{methodLabel(g.method)}
						</div>
						<div class="pp-recipes-grid">
							{#each g.recipes as r (r.id)}
								{@const builtin = isBuiltinRecipe(r.id)}
								{@const hidden = builtin && recipeStore.isHidden(r.id)}
								{@const estimate = recipeEstimateLabel(r)}
								<div class="pp-recipe-card" class:is-hidden={hidden} data-scroll-key={r.id}>
									<div class="pp-recipe-head">
										<RecipeIcon method={r.method} size={40} />
										<div class="pp-recipe-titles">
											<div class="pp-recipe-top">
												<span class="pp-recipe-badges">
													{#if builtin}
														<span
															class="pp-recipe-builtin"
															title="Ships with Crema — read-only; duplicate it to make your own version"
															>BUILT-IN</span
														>
													{/if}
													{#if hidden}<span class="pp-recipe-builtin">HIDDEN</span>{/if}
												</span>
												{#if isDefaultRecipe(r)}
													<span
														class="pp-recipe-default"
														title="The Scale page opens this recipe for {methodLabel(r.method)}"
														>DEFAULT</span
													>
												{/if}
											</div>
											<div class="pp-recipe-name">{r.name}</div>
										</div>
										{@render star(r.id, r.name)}
									</div>
									<RecipeCredit credit={r.credit} sourceUrl={r.sourceUrl} />
									<div class="pp-recipe-meta">
										{r.doseG} g · {r.waterG} g water{#if r.tempC != null}
											· {Math.round(r.tempC)} °C{/if}{#if estimate} · ~{estimate}{/if}
									</div>
									<div class="pp-recipe-steps">{stepChain(r)}</div>
									<RecipeNotes notes={r.notes} lines={2} />
									{@render recipeActions(r.id, r.name, !hidden, () => recipeMenuItems(r), r.method)}
								</div>
							{/each}
						</div>
					</div>
				{/each}
			{/if}
			{#if drinks.length > 0}
				<div class="pp-recipe-group" data-testid="builtin-drinks">
					<div class="pp-recipe-group-head">Built-in drinks</div>
					<div class="pp-recipes-grid">
						{#each drinks as r (r.id)}{@render docCard(r)}{/each}
					</div>
				</div>
			{/if}
			{#if recipeGroups.length + ownDocs.length + unusableDocs.length + drinks.length === 0}
				<div class="pp-recipes-empty">No recipes match the current search.</div>
			{/if}
		</div>
	{/if}

	{#if recipesOnly}
		<!-- Recipes only: the profiles are out of the way. -->
	{:else if phoneLayout.current}
		<PhoneChipRow label="Filter profiles" chips={phoneChips} onselect={onFilterPill}>
			{#snippet trailing()}
				<PhoneSortPill
					value={{ field: sort, direction: sortDir }}
					options={SORT_OPTIONS.map((s) => ({ field: s.id, label: s.label }))}
					onchange={onSortChange}
				/>
			{/snippet}
		</PhoneChipRow>
		<div class="pp-plist">
			<PhoneSearch bind:value={q} label="Search profiles" placeholder="Search profiles" />
			{#each filtered as p (p.id)}
				<PhoneProfileCard
					profile={p}
					active={p.id === activeId}
					onLoad={loadOnBrew}
					onEdit={edit}
					onTogglePin={togglePin}
					onMenu={(id) => (menuFor = filtered.find((x) => x.id === id) ?? null)}
				/>
			{/each}
			{#if store.loaded && filtered.length === 0}
				<div class="pp-empty">
					{q ? 'No profiles match your search.' : 'No profiles in this view.'}
					{#if q}
						<button class="pp-empty-link" onclick={() => (q = '')}>Clear search</button>
					{/if}
				</div>
			{/if}
		</div>
	{:else}
	<!-- Filter strip -->
	<div class="pp-filters">
		<FilterPills
			pills={filterPills}
			onclick={onFilterPill}
		/>
		<div class="pp-sort">
			<SortPill
				value={{ field: sort, direction: sortDir }}
				options={SORT_OPTIONS.map((s) => ({ field: s.id, label: s.label }))}
				onchange={onSortChange}
			/>
		</div>
	</div>

	<!-- Grid -->
	<div class="pp-grid">
		{#each filtered as p (p.id)}
			<ProfileCard
				profile={p}
				active={p.id === activeId}
				hidden={showingHidden}
				onLoad={loadOnBrew}
				onDuplicate={duplicate}
				onEdit={edit}
				onTogglePin={togglePin}
				onDelete={remove}
				onExport={exportProfile}
			/>
		{/each}

		<button
			class="pp-card-new"
			onclick={() => goto(resolve('profiles/new'))}
		>
			<div class="pp-card-new-glyph"><PlusIcon aria-hidden="true" /></div>
			<div class="pp-card-new-label">New profile</div>
			<div class="pp-card-new-sub">Start from a template or scratch</div>
		</button>
		{#if store.loaded && filtered.length === 0}
			<div class="pp-empty">
				No profiles match the current filters. 

				{#if q}
					<button class="pp-empty-link" onclick={() => q = ''}>Clear search</button>
				{/if}
			</div>
		{/if}
	</div>
	{/if}


</div>

{#if phoneLayout.current}
	<!-- Recipes only: "New recipe" is the section's own head action (§5.1), so no second "New". -->
	{#if !recipesOnly}
		<PhoneFab label="New" title="New profile" onclick={() => goto(resolve('profiles/new'))} />
	{/if}
	<PhoneOverflowSheet
		open={menuFor !== null}
		title={menuFor?.name || 'Untitled profile'}
		items={menuItems}
		onClose={() => (menuFor = null)}
	/>
	<PhoneOverflowSheet
		open={recipeMenu !== null}
		title={recipeMenu?.title ?? ''}
		items={recipeMenu?.items ?? []}
		onClose={() => (recipeMenu = null)}
	/>
{/if}

<!-- A click anywhere else closes a recipe card's menu (the menu stops its own clicks). -->
<svelte:window onclick={() => (recipeMenu = null)} />

{#snippet star(id: string, name: string)}
	<!-- The profile and bean cards' star, top right (X108). -->
	<div class="pp-recipe-star">
		<FavoriteStar on={recipeStore.isFavorite(id)} {name} onclick={() => recipeStore.setFavorite(id, !recipeStore.isFavorite(id))} />
	</div>
{/snippet}

{#snippet docCard(r: DocRecipe)}
	<!-- The same card as the others (Android #1066): the method's mark, the name, its line, Make it now. -->
	{@const line = docRecipeLine(r)}
	{@const name = r.name || 'New recipe'}
	{@const hidden = r.builtin === true && recipeStore.isHidden(r.id)}
	<div class="pp-recipe-card" class:is-hidden={hidden} data-scroll-key={r.id} data-testid="doc-recipe-card">
		<div class="pp-recipe-head">
			<RecipeIcon icon={r.icon} method={r.method} size={40} />
			<div class="pp-recipe-titles">
				{#if r.method}
					<div class="pp-recipe-top"><span class="pp-recipe-method">{methodLabel(r.method)}</span></div>
				{/if}
				{#if r.builtin}
					<div class="pp-recipe-top">
						<span class="pp-recipe-badges">
							<span class="pp-recipe-builtin" title="Ships with Crema — read-only; duplicate it to make your own version"
								>BUILT-IN</span
							>
							{#if hidden}<span class="pp-recipe-builtin">HIDDEN</span>{/if}
						</span>
					</div>
				{/if}
				<div class="pp-recipe-name">{name}</div>
			</div>
			{@render star(r.id, name)}
		</div>
		<RecipeCredit credit={r.credit} sourceUrl={r.sourceUrl} />
		{#if line && !r.method}<div class="pp-recipe-steps">{line}</div>{/if}
		<RecipeNotes notes={r.notes} lines={2} />
		{@render recipeActions(r.id, name, !hidden, () => docMenuItems(r), r.method ?? 'espresso')}
	</div>
{/snippet}

{#snippet recipeActions(id: string, name: string, canBrew: boolean, items: () => OverflowItem[], method: string)}
	<!-- A recipe card's actions: Make it now, and ⋯ for the rest (Android's card, #1060). -->
	<div class="pp-recipe-actions">
		{#if canBrew}
			<button class="pp-recipe-brew" onclick={() => brewIt(id)}><MethodMark {method} size={16} /> Make it now</button>
		{/if}
		<!-- svelte-ignore a11y_click_events_have_key_events -->
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div class="pp-recipe-more" onclick={(e) => e.stopPropagation()}>
			<button
				class="pp-recipe-more-btn"
				data-recipe-menu={id}
				aria-label="More for {name}"
				aria-haspopup="menu"
				aria-expanded={recipeMenu?.key === id}
				onclick={() => toggleRecipeMenu(id, name, items)}
			>
				<DotsThreeVerticalIcon weight="bold" aria-hidden="true" />
			</button>
			{#if !phoneLayout.current && recipeMenu?.key === id}
				<div
					class="pp-recipe-menu"
					role="menu"
					aria-label="More for {name}"
					{@attach menuKeyboard({
						onClose: () => (recipeMenu = null),
						trigger: () => document.querySelector<HTMLElement>(`[data-recipe-menu="${CSS.escape(id)}"]`)
					})}
				>
					{#each recipeMenu.items as item (item.id)}
						{@const ItemIcon = item.icon}
						{#if item.dividerAbove}<div class="pp-recipe-menu-rule" aria-hidden="true"></div>{/if}
						<button
							class={['pp-recipe-menu-item', { 'is-danger': item.danger }]}
							role="menuitem"
							onclick={() => pickRecipeMenu(item)}
						>
							{#if typeof ItemIcon === 'string'}<Icon cls={ItemIcon} aria-hidden="true" />{:else}<ItemIcon aria-hidden="true" />{/if}
							<span class="pp-recipe-menu-text">
								<span>{item.label}</span>
								{#if item.sub}<span class="pp-recipe-menu-sub">{item.sub}</span>{/if}
							</span>
						</button>
					{/each}
				</div>
			{/if}
		</div>
	</div>
{/snippet}

{#if methodDialog}
	<CustomMethodDialog
		editing={methodDialog === 'new' ? null : methodDialog}
		onSave={() => methodDialog = null}
		onClose={() => methodDialog = null}
	/>
{/if}

{#if newSheet}
	<NewRecipeSheet
		onPick={(doc) => {
			newSheet = false;
			docEditing = { doc, isNew: true };
		}}
		onClose={() => (newSheet = false)}
	/>
{/if}

{#if docEditing}
	{#key docEditing.doc.id}
		<RecipeDocEditor doc={docEditing.doc} isNew={docEditing.isNew} onClose={() => (docEditing = null)} />
	{/key}
{/if}

{#if docSharing}
	<RecipeShareSheet doc={docSharing} onClose={() => (docSharing = null)} />
{/if}

{#if recipeImport}
	<RecipeImportSheet
		text={recipeImport.text}
		fileName={recipeImport.fileName}
		onImported={(doc) => (docEditing = { doc, isNew: false })}
		onClose={() => (recipeImport = null)}
	/>
{/if}

<style>
	.pp-page {
		background: var(--bg-page);
		color: var(--fg-1);
		display: flex;
		flex-direction: column;
		min-height: 100vh;
	}

	/* Header */
	.pp-head {
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 24px;
		/* Shared page-header rhythm — see --page-pad-* in app.css. */
		padding: var(--page-pad-top) var(--page-pad-x) 18px;
		flex: 0 0 auto;
	}
	.pp-head-l {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	/* Page title uses the shared .t-page-title role; only the layout nudge
	   is screen-specific. */
	.pp-title {
		margin-top: 2px;
	}
	.pp-sub {
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-3);
		margin-top: 2px;
	}
	.pp-head-r {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.pp-search {
		position: relative;
		display: flex;
		align-items: center;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-pill);
		padding: 0 12px;
		width: 300px;
		transition: border-color var(--dur-1) var(--ease);
	}
	.pp-search:focus-within {
		border-color: rgba(var(--tint-rgb), 0.2);
	}
	.pp-search :global(svg) {
		color: var(--fg-muted);
		font-size: 14px;
	}
	.pp-search input {
		flex: 1 1 auto;
		min-width: 0;
		background: transparent;
		border: 0;
		outline: 0;
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 13px;
		padding: 9px 8px;
	}
	.pp-search input::placeholder {
		color: var(--fg-muted);
	}
	.pp-search-clear {
		background: transparent;
		border: 0;
		padding: 4px;
		color: var(--fg-muted);
		cursor: pointer;
	}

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

	/* Filters */
	.pp-filters {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 24px;
		padding: 0 var(--page-pad-x) 16px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.05);
	}
	/* `.pp-tag*` styles live in `styles/profiles-page.css` so the shared
	   FilterPills component reads them from one canonical source. The
	   page-local duplicates were removed when FilterPills replaced the
	   inline markup. */
	.pp-sort {
		display: flex;
		align-items: center;
		gap: 10px;
		flex: 0 0 auto;
	}

	/* Grid */
	.pp-grid {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 18px;
		padding: 24px var(--page-pad-x) 40px;
	}
	@media (max-width: 1100px) {
		.pp-grid {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
	@media (max-width: 720px) {
		.pp-grid {
			grid-template-columns: minmax(0, 1fr);
		}
		.pp-head,
		.pp-filters {
			padding-left: 20px;
			padding-right: 20px;
		}
		.pp-grid {
			padding-left: 20px;
			padding-right: 20px;
		}
	}

	.pp-card-new {
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 8px;
		background: transparent;
		border: 1px dashed rgba(var(--tint-rgb), 0.15);
		border-radius: var(--radius-lg, 14px);
		color: var(--fg-1);
		cursor: pointer;
		min-height: 320px;
		padding: 24px;
		font-family: var(--font-sans);
		transition: all var(--dur-1) var(--ease);
	}
	.pp-card-new:hover {
		border-color: rgba(var(--tint-rgb), 0.3);
		background: rgba(var(--tint-rgb), 0.02);
	}
	.pp-card-new-glyph {
		width: 48px;
		height: 48px;
		border-radius: 50%;
		background: rgba(var(--tint-rgb), 0.05);
		display: flex;
		align-items: center;
		justify-content: center;
		color: var(--fg-3);
		font-size: 22px;
		margin-bottom: 4px;
		transition: all var(--dur-1) var(--ease);
	}
	.pp-card-new:hover .pp-card-new-glyph {
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.pp-card-new-label {
		font-size: 14px;
		font-weight: 500;
	}
	.pp-card-new-sub {
		font-size: 11px;
		color: var(--fg-muted);
	}

	.pp-empty {
		grid-column: 1 / -1;
		text-align: center;
		padding: 40px;
		color: var(--fg-muted);
		font-family: var(--font-sans);
		font-size: 13px;
	}
	.pp-empty-link {
		background: transparent;
		border: 0;
		color: var(--fg-accent);
		cursor: pointer;
		font-size: 13px;
		text-decoration: underline;
	}

	/* ── Brew recipes section ──────────────────────────────────────────── */
	.pp-recipes {
		padding: 8px var(--page-pad-x) 48px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.05);
	}
	/* Recipes only (`?filter=recipes`): the note that says so, and its way out. */
	.pp-sections {
		padding: 0 var(--page-pad-x) 12px;
	}
	.pp-recipes-only {
		border-top: 0;
	}
	.pp-recipes-head {
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 24px;
		padding: 18px 0 16px;
	}
	.pp-recipes-title {
		font-family: var(--font-serif);
		font-size: 22px;
		font-weight: 500;
		margin-top: 2px;
	}
	.pp-recipes-grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(290px, 1fr));
		gap: 14px;
	}
	.pp-recipe-card {
		display: flex;
		flex-direction: column;
		gap: 6px;
		background: rgba(var(--tint-rgb), 0.03);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
		border-radius: var(--radius-md);
		padding: 14px 16px;
	}
	.pp-recipe-head {
		display: flex;
		align-items: center;
		gap: 12px;
	}
	.pp-recipe-star {
		display: flex;
		align-self: flex-start;
	}
	.pp-recipe-titles {
		flex: 1;
		min-width: 0;
	}
	.pp-recipe-top {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 10px;
	}
	.pp-recipe-default {
		font-family: var(--font-sans);
		font-size: 9px;
		font-weight: 700;
		letter-spacing: 0.06em;
		color: var(--fg-accent);
		border: 1px solid var(--copper-400);
		border-radius: var(--radius-pill);
		padding: 2px 8px;
	}
	.pp-recipe-name {
		font-family: var(--font-serif);
		font-size: 18px;
	}
	.pp-recipe-meta {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 11.5px;
		color: var(--fg-3);
	}
	.pp-recipe-steps {
		font-family: var(--font-sans);
		font-size: 11.5px;
		color: var(--fg-muted);
	}
	.pp-recipe-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px;
		margin-top: auto;
		padding-top: 8px;
	}
	.pp-link {
		background: transparent;
		border: 0;
		padding: 2px 0;
		color: var(--fg-accent);
		font-family: var(--font-sans);
		font-size: 12.5px;
		text-decoration: underline;
		text-underline-offset: 2px;
		cursor: pointer;
	}
	.pp-recipe-method {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 600;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-muted);
	}
	.pp-recipe-brew {
		flex: 1;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 8px;
		min-height: 40px;
		border: 0;
		border-radius: var(--radius-pill);
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-family: var(--font-sans);
		font-size: 14px;
		font-weight: 600;
		cursor: pointer;
	}
	.pp-recipe-brew:hover {
		background: var(--copper-600);
	}
	.pp-recipe-more {
		position: relative;
		margin-left: auto;
	}
	.pp-recipe-more-btn {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 40px;
		height: 40px;
		border: 0;
		border-radius: 50%;
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
		font-size: 18px;
		cursor: pointer;
	}
	.pp-recipe-more-btn:hover {
		background: rgba(var(--tint-rgb), 0.14);
	}
	.pp-recipe-menu {
		position: absolute;
		top: calc(100% + 6px);
		right: 0;
		z-index: 60;
		min-width: 240px;
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-md);
		padding: 6px;
		box-shadow: var(--shadow-lg);
	}
	.pp-recipe-menu-item {
		display: flex;
		gap: 10px;
		align-items: flex-start;
		width: 100%;
		text-align: left;
		background: transparent;
		border: 0;
		padding: 8px;
		border-radius: var(--radius-sm);
		color: var(--fg-1);
		font: inherit;
		font-size: 13px;
		cursor: pointer;
	}
	.pp-recipe-menu-item:hover,
	.pp-recipe-menu-item:focus-visible {
		background: rgba(var(--tint-rgb), 0.06);
	}
	.pp-recipe-menu-item.is-danger {
		color: var(--danger);
	}
	.pp-recipe-menu-text {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.pp-recipe-menu-sub {
		font-size: 11px;
		color: var(--fg-muted);
	}
	.pp-recipe-menu-rule {
		height: 1px;
		margin: 4px 0;
		background: rgba(var(--tint-rgb), 0.1);
	}
	.pp-methods {
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 12px 14px;
		margin-bottom: 18px;
		border-radius: var(--radius-md, 12px);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
		background: rgba(var(--tint-rgb), 0.025);
	}
	.pp-methods-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
	}
	.pp-methods-list {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.pp-method {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.pp-method-id {
		display: flex;
		flex-direction: column;
		min-width: 0;
		flex: 1 1 120px;
	}
	.pp-method-name {
		font-family: var(--font-sans);
		font-size: 14px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.pp-method-meta {
		font-size: 11.5px;
		color: var(--fg-3);
	}
	.pp-method-actions {
		display: inline-flex;
		gap: 12px;
	}
	.pp-link-danger:hover {
		color: var(--danger);
	}
	.pp-recipes-tools {
		display: flex;
		justify-content: flex-end;
		margin: -6px 0 6px;
	}
	.pp-recipe-group + .pp-recipe-group {
		margin-top: 22px;
	}
	.pp-recipe-group-head {
		display: flex;
		align-items: center;
		gap: 7px;
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 600;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-3);
		margin-bottom: 10px;
	}
	.pp-recipe-badges {
		display: inline-flex;
		gap: 6px;
		min-height: 18px;
	}
	.pp-recipe-builtin {
		font-family: var(--font-sans);
		font-size: 9px;
		font-weight: 700;
		letter-spacing: 0.06em;
		color: var(--fg-3);
		border: 1px solid rgba(var(--tint-rgb), 0.2);
		border-radius: var(--radius-pill);
		padding: 2px 8px;
	}
	.pp-recipe-card.is-hidden {
		opacity: 0.6;
	}
	.pp-recipes-empty {
		padding: 26px 0 8px;
		color: var(--fg-muted);
		font-family: var(--font-sans);
		font-size: 13px;
	}
	@media (max-width: 720px) {
		.pp-recipes {
			padding-left: 20px;
			padding-right: 20px;
		}
	}

	/* ── Import (header button + result banner) ────────────────────────── */
	.pp-import {
		position: relative;
		cursor: pointer;
	}
	.pp-import input[type="file"] {
		position: absolute;
		inset: 0;
		opacity: 0;
		cursor: pointer;
	}
	.pp-import-disabled,
	.pp-import-disabled input[type="file"] {
		opacity: 0.5;
		cursor: not-allowed;
		pointer-events: none;
	}
	.pp-import-banner {
		display: flex;
		align-items: center;
		gap: 10px;
		margin: 0 var(--page-pad-x) 12px;
		padding: 10px 14px;
		border-radius: var(--radius-sm);
		font-family: var(--font-sans);
		font-size: 12.5px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.pp-import-banner-ok {
		background: rgba(var(--success-rgb), 0.08);
		border-color: rgba(var(--success-rgb), 0.4);
		color: rgba(var(--success-rgb), 0.95);
	}
	.pp-import-banner-err {
		background: rgba(var(--danger-rgb), 0.08);
		border-color: rgba(var(--danger-rgb), 0.4);
		color: rgba(var(--danger-rgb), 0.95);
	}
	.pp-import-banner-close {
		margin-left: auto;
		background: transparent;
		border: none;
		cursor: pointer;
		color: inherit;
		opacity: 0.7;
		padding: 4px;
	}
	.pp-import-banner-close:hover {
		opacity: 1;
	}
	/* Phone (≤ 600 px): the header toolbar wraps under the title, search full
	   width (it ran off the right edge at 390 px). */
	@media (max-width: 600px) {
		.pp-page {
			padding-bottom: 96px;
		}
		.pp-head {
			display: block;
			padding: 0;
		}
		.pp-sub {
			margin: 0;
		}
		.pp-head-l .pp-sub {
			display: none;
		}
		.pp-pimport {
			display: none;
		}
		.pp-plist {
			display: flex;
			flex-direction: column;
			gap: 12px;
			padding: 8px var(--page-pad-x) 0;
		}
		.pp-recipes {
			margin: 26px 0 0;
			padding: 0 var(--page-pad-x);
		}
		.pp-recipes :global(.pp-btn),
		.pp-link,
		.pp-recipe-brew {
			min-height: 44px;
		}
		.pp-recipe-more-btn {
			width: 44px;
			height: 44px;
		}
	}
</style>
