<script lang="ts">
	import { LIBRARY_IMPORT_RULE } from '#lib/bean/import-rules.js';
	import CheckCircleIcon from 'phosphor-svelte/lib/CheckCircleIcon';
	import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
	import SpinnerGapIcon from 'phosphor-svelte/lib/SpinnerGapIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	/**
	 * `BeanImportDialog` — pick or drop a bean-library import: a Crema
	 * `.crema.zip` (or a bare `.jsonl`), or a Beanconqueror `.zip` (or its
	 * extracted `.json` files, with the photos beside them).
	 *
	 * Every rule is the core's, through `#lib/bean/archive-import.js`
	 * (`de1_domain::archive_plan`, #612, #613), so Android imports the same
	 * file the same way: which entries to read, the records read whole (a
	 * damaged or partial file is refused before anything is written), the
	 * library merge, the shots already here, and which bag each photo lands
	 * on. This component renders the preview and writes the plan on confirm.
	 */
	import {
		getBeanStore,
		getBeanImageStore,
		beanImageRefFor,
		type Bean,
		type Roaster
	} from '#lib/bean/index.js';
	import {
		planArchiveApply,
		readArchiveFiles,
		type ArchiveApplyPlan,
		type ReadArchive
	} from '#lib/bean/archive-import.js';
	import type { Grinder } from '#lib/bean/grinder.js';
	import { runGrinderMigration } from '#lib/bean/store.svelte.js';
	import {
		getHistoryStore,
		historyDroppedNotice,
		type StoredShot
	} from '#lib/history/index.js';
	import { getHistoryReads, liveRows } from '#lib/history/reads.svelte.js';
	import { prepareImportedShot } from '#lib/bean/imported-shot.js';
	import FileDropZone from '#lib/components/shared/FileDropZone.svelte';

	let { onClose }: { onClose: () => void } = $props();

	const library = getBeanStore();
	const history = getHistoryStore();
	const imageStore = getBeanImageStore();

	type Step = 'pick' | 'parsing' | 'preview' | 'committing' | 'done' | 'error';
	let step = $state<Step>('pick');
	let errorMessage = $state('');
	let preview = $state<Preview | null>(null);
	let committed = $state<{
		beansImported: number;
		shotsImported: number;
		shotsDropped: number;
		duplicatesSkipped: number;
		photosStored: number;
	} | null>(null);
	/**
	 * Per-bean commit progress. `total` is the number of beans the
	 * commit pass will process (after dedups); `done` increments as
	 * each one's image + record lands. Drives the progress bar shown
	 * in the `committing` step.
	 */
	let progress = $state<{ done: number; total: number }>({ done: 0, total: 0 });
	interface Preview {
		filename: string;
		newBeans: Bean[];
		/** Incoming rows that replace a library bean with the same id (newer). */
		updatedBeans: Bean[];
		newRoasters: Roaster[];
		/** Incoming rows that replace a library roaster with the same id (newer). */
		updatedRoasters: Roaster[];
		/** Grinder records to add or replace (#488). */
		grinders: Grinder[];
		newShots: StoredShot[];
		duplicatesSkipped: number;
		/** Shots already in history (same completed-at + bag — a re-import). */
		shotDuplicatesSkipped: number;
		droppedCategories: string[];
		nonEspressoBrewsSkipped: number;
		/** Non-espresso brews landing as Brew Log rows (issue #10). */
		brewsImported: number;
		brewsDanglingPreparation: number;
		/** Photos the bags name (Beanconqueror `attachments`). */
		photosReferenced: number;
		/** Photos the file or the drop actually holds for a bag. */
		photosFound: number;
		/** Photos that land (the rest belong to bags that keep their own). */
		photosMatched: number;
	}

	/** The read file and its plan, kept for the commit. */
	let pending: { read: ReadArchive; apply: ArchiveApplyPlan } | null = null;

	/** Entry point for both the file picker and drag-drop. */
	async function ingestFiles(files: File[]): Promise<void> {
		if (files.length === 0) return;
		step = 'parsing';
		errorMessage = '';
		try {
			const read = await readArchiveFiles(files, Date.now());
			// Not loaded is not empty: with no rows, every shot would land again.
			if (!history.loaded) throw new Error('Shot history is still loading. Try again in a moment.');
			// Every live row, past the view too (#310): a hidden shot is still here.
			// By a query, whole and from one state (W3).
			const existing = (await getHistoryReads().answer(liveRows())).map((s) => ({
				completedAt: s.completedAt,
				beanName: s.bean?.name ?? null
			}));
			const apply = planArchiveApply(
				read,
				// Tombstones too: an older copy of a bag or roaster deleted here doesn't revive it.
				{ beans: library.allBeans, roasters: library.allRoasters, grinders: library.allGrinders },
				existing
			);
			pending = { read, apply };
			preview = buildPreview(read, apply);
			step = 'preview';
		} catch (e) {
			pending = null;
			step = 'error';
			errorMessage = e instanceof Error ? e.message : 'Could not read the file.';
		}
	}

	function buildPreview(read: ReadArchive, apply: ArchiveApplyPlan): Preview {
		const { merge } = apply;
		const beanIdRemap = new Map(Object.entries(merge.beanIdRemap));
		const diagnostics = read.plan.diagnostics;
		return {
			filename: read.filename,
			newBeans: merge.newBeans as Bean[],
			updatedBeans: merge.updatedBeans as Bean[],
			newRoasters: merge.newRoasters as Roaster[],
			updatedRoasters: merge.updatedRoasters as Roaster[],
			grinders: [...(merge.newGrinders ?? []), ...(merge.updatedGrinders ?? [])] as Grinder[],
			// Through the remap: a skipped bag's shots link to the library's row.
			newShots: apply.shots.map((imp) => prepareImportedShot(imp, beanIdRemap)),
			duplicatesSkipped: merge.skipped,
			shotDuplicatesSkipped: apply.shotDuplicates,
			droppedCategories: diagnostics.droppedBeanCategories
				.filter((entry) => entry[1] > 0)
				.map(([cat, n]) => `${dropCategoryLabel(cat)} (${n})`),
			nonEspressoBrewsSkipped: diagnostics.nonEspressoBrewsSkipped,
			brewsImported: diagnostics.brewsImportedNonEspresso ?? 0,
			brewsDanglingPreparation: diagnostics.brewsDanglingPreparation,
			photosReferenced: diagnostics.bagPhotoFilenames.length,
			photosFound: read.photos.length,
			photosMatched: apply.photoBinds.length
		};
	}

	/** Rows the Import button writes: new and updated beans, plus new shots. */
	function importCount(p: Preview): number {
		return p.newBeans.length + p.updatedBeans.length + p.newShots.length;
	}

	/** Translate the core's category key into a user-facing label. */
	function dropCategoryLabel(key: string): string {
		switch (key) {
			case 'cupping':
				return 'cupping form';
			case 'cupped_flavor':
				return 'flavor wheel tags';
			case 'bean_roast_information':
				return 'self-roast curve';
			case 'attachments':
				return 'bag photos';
			default:
				return key;
		}
	}

	async function commit(): Promise<void> {
		if (!preview || !pending || step !== 'preview') return;
		// Lock the step BEFORE awaiting anything so a double-click can't
		// queue a second pass while the first is in flight.
		const snapshot = preview;
		const { read, apply } = pending;
		step = 'committing';
		try {
			// Phase 1 — the records, in one pass: grinders first (the bags'
			// saved grinds name them, #488), then bags + roasters (bulkAdd
			// upserts by id, so updated rows replace theirs), then shots.
			library.putImportedGrinders(snapshot.grinders);
			library.bulkAdd(
				[...snapshot.newBeans, ...snapshot.updatedBeans],
				[...snapshot.newRoasters, ...snapshot.updatedRoasters]
			);
			// Bags from an older app get their saved grinds; a first import
			// with no grinder records creates them from the names.
			runGrinderMigration(library);
			const { kept, dropped: droppedShots } = history.insertMany(snapshot.newShots);

			// Phase 2 — photos, slow (an IndexedDB write each). A photo that
			// fails leaves its bag without one; importing the same file again
			// finishes it (the core binds a photo to a library bag that has none).
			progress = { done: 0, total: apply.photoBinds.length };
			let photosStored = 0;
			for (const bind of apply.photoBinds) {
				const bytes = read.photoBytes.get(bind.source);
				const ref = beanImageRefFor(bind.beanId);
				try {
					if (bytes) {
						await imageStore.put(ref, bytes);
						library.updateBean(bind.beanId, { imageRef: ref });
						photosStored += 1;
					}
				} catch {
					// IndexedDB failed (private mode, quota, …): keep going.
				}
				progress = { done: progress.done + 1, total: progress.total };
			}

			committed = {
				beansImported: snapshot.newBeans.length,
				shotsImported: kept.length,
				shotsDropped: droppedShots,
				duplicatesSkipped: snapshot.duplicatesSkipped,
				photosStored
			};
			pending = null;
			step = 'done';
		} catch (e) {
			step = 'error';
			errorMessage =
				e instanceof Error ? e.message : 'Import failed mid-commit.';
		}
	}
</script>

<div
	class="bd-scrim"
	onclick={onClose}
	onkeydown={(e) => e.key === 'Escape' && onClose()}
	role="button"
	tabindex="-1"
	aria-label="Close import"
></div>

<div class="bd-modal" role="dialog" aria-labelledby="bd-title">
	<header class="bd-head">
		<h2 class="bd-title" id="bd-title">Import beans</h2>
		<button class="bd-close" onclick={onClose} aria-label="Close">
			<XIcon aria-hidden="true" />
		</button>
	</header>

	{#if step === 'pick'}
		<div class="bd-drop-wrap">
			<FileDropZone
				icon="ph-duotone ph-file-zip"
				title="Drop a Crema or Beanconqueror export"
				accept=".zip,.jsonl,.json,application/zip,application/jsonl,application/json,image/*"
				onFiles={ingestFiles}
			>
				{#snippet subtitle()}
					A Crema library <code>.crema.zip</code> brings back bags, roasters and photos
					(an older <code>.jsonl</code> works too, without photos). A Beanconqueror
					<code>.zip</code> (or its <code>.json</code>) brings bags, roasters, brews and
					photos; drop the photo files with it if they sit beside the zip. V60 /
					AeroPress / French-press brews import as Brew Log entries. A damaged or
					incomplete file is refused whole.
				{/snippet}
			</FileDropZone>
			<p class="bd-rule">{LIBRARY_IMPORT_RULE}</p>
		</div>
	{:else if step === 'parsing'}
		<div class="bd-status">
			<SpinnerGapIcon class="bd-spinner" aria-hidden="true" />
			Parsing your archive…
		</div>
	{:else if step === 'committing'}
		<div class="bd-status bd-status-progress">
			<SpinnerGapIcon class="bd-spinner" aria-hidden="true" />
			<div class="bd-progress-text">
				{#if progress.total > 0}
					Saving photo {progress.done} of {progress.total}…
				{:else}
					Saving import…
				{/if}
			</div>
			{#if progress.total > 0}
				<div
					class="bd-progress-bar"
					role="progressbar"
					aria-valuemin="0"
					aria-valuemax={progress.total}
					aria-valuenow={progress.done}
				>
					<div
						class="bd-progress-fill"
						style:width="{Math.round((progress.done / progress.total) * 100)}%"
					></div>
				</div>
			{/if}
		</div>
	{:else if step === 'error'}
		<div class="bd-status bd-status-err">
			<WarningIcon aria-hidden="true" />
			<div>
				<div class="bd-status-title">Couldn't read that file</div>
				<div>{errorMessage}</div>
			</div>
			<button class="bd-btn" onclick={() => (step = 'pick')}>Try again</button>
		</div>
	{:else if step === 'preview' && preview}
		<div class="bd-preview">
			<div class="bd-stat">
				<div class="bd-stat-n">{preview.newBeans.length}</div>
				<div class="bd-stat-label">beans to import</div>
			</div>
			<div class="bd-stat">
				<div class="bd-stat-n">{preview.newRoasters.length}</div>
				<div class="bd-stat-label">new roasters</div>
			</div>
			<div class="bd-stat">
				<div class="bd-stat-n">{preview.newShots.length}</div>
				<div class="bd-stat-label">espresso shots</div>
			</div>
			{#if preview.photosMatched > 0}
				<div class="bd-stat">
					<div class="bd-stat-n">{preview.photosMatched}</div>
					<div class="bd-stat-label">bag photos</div>
				</div>
			{/if}
			{#if preview.updatedBeans.length > 0}
				<div class="bd-stat">
					<div class="bd-stat-n">{preview.updatedBeans.length}</div>
					<div class="bd-stat-label">beans updated</div>
				</div>
			{/if}
			{#if preview.duplicatesSkipped > 0}
				<div class="bd-stat">
					<div class="bd-stat-n">{preview.duplicatesSkipped}</div>
					<div class="bd-stat-label">skipped (duplicates)</div>
				</div>
			{/if}
			{#if preview.shotDuplicatesSkipped > 0}
				<div class="bd-stat">
					<div class="bd-stat-n">{preview.shotDuplicatesSkipped}</div>
					<div class="bd-stat-label">shots already imported</div>
				</div>
			{/if}
		</div>
		{#if preview.brewsImported > 0 || preview.nonEspressoBrewsSkipped > 0 || preview.brewsDanglingPreparation > 0 || preview.droppedCategories.length > 0 || preview.photosReferenced > preview.photosFound}
			<div class="bd-dropped">
				<InfoIcon aria-hidden="true" />
				<div>
					<div class="bd-dropped-title">Also in this archive:</div>
					<ul>
						{#if preview.nonEspressoBrewsSkipped > 0}
							<li>
								{preview.nonEspressoBrewsSkipped} non-espresso brew{preview.nonEspressoBrewsSkipped === 1 ? '' : 's'}
								(V60 / AeroPress / etc.)
							</li>
						{/if}
						{#if preview.brewsImported > 0}
							<!-- Not "not migrated" — the happy inverse. Rendered in
							     this box so the brew accounting reads in one place. -->
							<li class="bd-dropped-ok">
								{preview.brewsImported} non-espresso brew{preview.brewsImported === 1 ? '' : 's'}
								(V60 / AeroPress / …) import as Brew Log entries
							</li>
						{/if}
						{#if preview.brewsDanglingPreparation > 0}
							<li>
								{preview.brewsDanglingPreparation} brew{preview.brewsDanglingPreparation === 1 ? '' : 's'}
								with missing preparation reference
							</li>
						{/if}
						{#if preview.photosReferenced > 0 && preview.photosFound < preview.photosReferenced}
							<li>
								{preview.photosReferenced - preview.photosFound} bag photo{preview.photosReferenced - preview.photosFound === 1 ? '' : 's'}
								not found alongside the ZIP — drop the photo files together next time
							</li>
						{/if}
						{#each preview.droppedCategories as cat (cat)}
							<li>{cat}</li>
						{/each}
					</ul>
				</div>
			</div>
		{/if}
		<div class="bd-foot">
			<button class="bd-btn" onclick={onClose}>Cancel</button>
			<button
				class="bd-btn bd-btn-primary"
				onclick={commit}
				disabled={step !== 'preview'}
			>
				Import {importCount(preview)} item{importCount(preview) === 1 ? '' : 's'}
			</button>
		</div>
	{:else if step === 'done' && committed}
		<div class="bd-status">
			<CheckCircleIcon weight="fill" aria-hidden="true" />
			<div>
				<div class="bd-status-title">
					Imported {committed.beansImported} bean{committed.beansImported === 1 ? '' : 's'}
					{#if committed.shotsImported > 0}
						and {committed.shotsImported} shot{committed.shotsImported === 1 ? '' : 's'}
					{/if}
					{#if committed.photosStored > 0}
						(plus {committed.photosStored} photo{committed.photosStored === 1 ? '' : 's'})
					{/if}
				</div>
				{#if committed.shotsDropped > 0}
					<div>{historyDroppedNotice(committed.shotsDropped, history.capacity).trim()}</div>
				{/if}
				{#if committed.duplicatesSkipped > 0}
					<div>Skipped {committed.duplicatesSkipped} duplicate bean{committed.duplicatesSkipped === 1 ? '' : 's'}.</div>
				{/if}
			</div>
			<button class="bd-btn bd-btn-primary" onclick={onClose}>Done</button>
		</div>
	{/if}
</div>

<style>
	.bd-scrim {
		position: fixed;
		inset: 0;
		background: rgba(0, 0, 0, 0.5);
		z-index: 70;
	}
	.bd-modal {
		position: fixed;
		top: 50%;
		left: 50%;
		transform: translate(-50%, -50%);
		width: min(560px, calc(100vw - 32px));
		max-height: calc(100vh - 64px);
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: var(--radius-lg, 14px);
		z-index: 71;
		display: flex;
		flex-direction: column;
		overflow: hidden;
	}
	.bd-head {
		display: flex;
		justify-content: space-between;
		align-items: center;
		padding: 16px 20px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.bd-title {
		font-family: var(--font-sans);
		font-size: 16px;
		font-weight: 600;
		margin: 0;
		color: var(--fg-1);
	}
	.bd-close {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		cursor: pointer;
		padding: 4px;
	}
	.bd-drop-wrap {
		margin: 20px;
	}
	.bd-rule {
		margin: 10px 2px 0;
		font-family: var(--font-sans);
		font-size: 12px;
		line-height: 1.45;
		color: var(--fg-3);
	}
	.bd-status {
		padding: 24px;
		display: flex;
		gap: 12px;
		align-items: center;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
	}
	.bd-status :global(svg) {
		font-size: 24px;
		color: var(--fg-accent);
	}
	.bd-status-err :global(svg) {
		color: var(--danger);
	}
	.bd-status-title {
		font-weight: 600;
	}
	:global(.bd-spinner) {
		animation: bd-spin 1.1s linear infinite;
	}
	@keyframes bd-spin {
		from { transform: rotate(0); }
		to { transform: rotate(360deg); }
	}
	.bd-status-progress {
		flex-direction: column;
		align-items: stretch;
		gap: 10px;
		padding: 28px 24px;
	}
	.bd-status-progress :global(svg) {
		align-self: center;
	}
	.bd-progress-text {
		text-align: center;
		color: rgba(var(--tint-rgb), 0.7);
	}
	.bd-progress-bar {
		height: 6px;
		border-radius: 999px;
		background: rgba(var(--tint-rgb), 0.12);
		overflow: hidden;
	}
	.bd-progress-fill {
		height: 100%;
		background: var(--copper-400);
		transition: width 120ms var(--ease);
	}
	.bd-preview {
		display: flex;
		gap: 24px;
		padding: 20px 24px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.bd-stat {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.bd-stat-n {
		font-family: var(--font-mono);
		font-size: 28px;
		font-weight: 700;
		color: var(--fg-1);
	}
	.bd-stat-label {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-3);
		text-transform: uppercase;
		letter-spacing: var(--track-allcaps);
	}
	.bd-dropped {
		display: flex;
		gap: 8px;
		padding: 14px 24px;
		background: rgba(var(--tint-rgb), 0.04);
		font-family: var(--font-sans);
		font-size: 12px;
		color: rgba(var(--tint-rgb), 0.7);
	}
	.bd-dropped :global(svg) {
		color: var(--warning);
		font-size: 16px;
	}
	.bd-dropped-title {
		font-weight: 600;
		margin-bottom: 4px;
	}
	.bd-dropped ul {
		margin: 0;
		padding-left: 18px;
		font-size: 11px;
	}
	/* The happy line in the accounting box — brews landing, not dropping. */
	.bd-dropped-ok {
		color: var(--success, #5c8a4c);
	}
	.bd-foot {
		display: flex;
		gap: 8px;
		justify-content: flex-end;
		padding: 16px 20px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.bd-btn {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
		border-radius: var(--radius-pill);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 13px;
		padding: 8px 16px;
		cursor: pointer;
	}
	.bd-btn-primary {
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
		border-color: transparent;
	}
	.bd-btn:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.bd-btn-primary:hover {
		background: var(--copper-600);
	}
</style>
