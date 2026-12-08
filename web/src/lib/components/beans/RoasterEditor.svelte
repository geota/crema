<script lang="ts">
	import ArrowLeftIcon from 'phosphor-svelte/lib/ArrowLeftIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import { scrollBehavior } from '#lib/a11y/motion.js';
	/**
	 * `RoasterEditor` — standalone page editor for a {@link Roaster} row.
	 *
	 * Lighter than {@link BeanEditPage} (5 fields, no rail / TOC / blocks),
	 * but uses the same form primitives so the two editors read as one
	 * design family:
	 *
	 *   ┌─ topbar: ← Beans · eyebrow · title · Cancel / Save ─────┐
	 *   ├─ centered single-column form (max-width 720)            │
	 *   │   • Visualizer catalogue search (linked accounts only)  │
	 *   │   • Name (required)                                    │
	 *   │   • Website (URL — http(s) only)                       │
	 *   │   • Logo URL + 32×32 preview                            │
	 *   │   • City + Country (two-column row)                     │
	 *   │   • Notes (textarea)                                    │
	 *   └─────────────────────────────────────────────────────────┘
	 *
	 * Used by `/beans/roasters/new` (`isNew={true}`) and
	 * `/beans/roasters/[id]/edit` (`isNew={false}`). Save always saves;
	 * required-field gating highlights the Name row on first submit when
	 * empty (mirroring {@link BeanEditPage}). The Save button is always
	 * clickable.
	 *
	 * Both modes hold a draft and write once on Save; Cancel discards it
	 * (save-boundaries review F2, as the bean editor). An existing roaster's
	 * Save applies only the fields changed here onto the row as it is now
	 * (`mergeRoasterEdit`, the core's three-way merge), so a sync during the
	 * edit stands. Leaving with unsaved changes asks first.
	 *
	 * URL validation reuses {@link BeanEditPage}'s rule: a bare http(s)
	 * URL passes; everything else (javascript:, data:, mailto:, file:)
	 * fails. The `Logo URL` field uses the same gate so a broken image
	 * URL is caught at save rather than rendering a sad-cloud thumbnail.
	 */
	import { tick, untrack } from 'svelte';
	import { leaveEditor } from '#lib/beans/editor-nav.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import { resolve } from '$app/paths';
	import { getBeanStore, mergeRoasterEdit, roasterMarkTone, type Roaster } from '#lib/bean/index.js';
	import RoasterDeleteSplit from './RoasterDeleteSplit.svelte';
	import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { DISCARD_CHANGES, guardUnsavedChanges, sameRecord } from '#lib/beans/unsaved-guard.js';
	import CatalogueSearch from './CatalogueSearch.svelte';
	import {
		catalogueFillStatus,
		runCatalogueRoasterPick,
		type CatalogueRoaster
	} from '#lib/bean/catalogue.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { useVisualizerConnection } from '#lib/visualizer/useVisualizerConnection.svelte.js';

	let {
		roaster,
		isNew = false
	}: {
		roaster: Roaster;
		isNew?: boolean;
	} = $props();

	const library = getBeanStore();

	// ── Draft state (both modes) ───────────────────────────────────────
	/** The roaster as the editor opened on it: what Save measures the edits from. */
	const base: Roaster = untrack(() => JSON.parse(JSON.stringify(roaster)) as Roaster);
	let draftRecord = $state<Roaster>(untrack(() => ({ ...roaster })));
	const current: Roaster = $derived(draftRecord);
	/** Anything here Save would write (Cancel and leaving ask only then). */
	const dirty = $derived(!sameRecord(draftRecord, base));

	// Bean count for the page subtitle — follows the store.
	const beanCount = $derived(library.beans.filter((b) => b.roasterId === current.id).length);

	const mt = $derived(roasterMarkTone(current));

	// ── Patch + commit ────────────────────────────────────────────────
	function patch(p: Partial<Roaster>): void {
		draftRecord = { ...draftRecord, ...p };
	}

	// ── Visualizer catalogue search (linked accounts only) ─────────────
	// Same flow as the bean form: a pick fills empty fields at once; when a
	// filled field would change, "Keep mine" / "Use catalogue" decides
	// (dismiss = apply nothing). The pick sets `catalogueRoasterId` — never
	// `canonicalRoasterId`, the local duplicate-of pointer.
	const appCtx = getCremaAppContext();
	const viz = useVisualizerConnection();
	let pickedLabel = $state<string | null>(null);
	let catalogueStatus = $state<string | null>(null);
	const catalogueLinkLabel = $derived(current.catalogueRoasterId ? pickedLabel ?? 'Visualizer catalogue' : null);

	async function searchCatalogueRoasters(query: string) {
		const services = appCtx().services;
		if (!services) throw new Error('Visualizer is not available.');
		return services.beans.searchCatalogueRoasters(query);
	}

	async function applyCatalogueRoaster(entry: CatalogueRoaster): Promise<void> {
		const r = await runCatalogueRoasterPick(() => current, entry);
		if (r === null) return; // dismissed — nothing changes
		patch({
			name: r.roaster.name,
			website: r.roaster.website ?? null,
			country: r.roaster.country ?? null,
			catalogueRoasterId: r.roaster.catalogueRoasterId ?? null
		});
		pickedLabel = entry.name;
		catalogueStatus = catalogueFillStatus(r.filled.length);
	}

	function unlinkCatalogueRoaster(): void {
		patch({ catalogueRoasterId: null });
		pickedLabel = null;
		catalogueStatus = null;
	}

	// ── Validation ────────────────────────────────────────────────────
	let attempted = $state(false);
	let nameInputEl = $state<HTMLInputElement | null>(null);

	const isNameMissing = $derived(!current.name.trim());

	/** Same http(s) gate as BeanEditPage — accepts empty, http://, https://. */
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

	const isWebsiteInvalid = $derived(!isValidHttpUrl(current.website));
	const isLogoInvalid = $derived(!isValidHttpUrl(current.imageUrl));
	let websiteTouched = $state(false);
	let logoTouched = $state(false);

	// Logo preview — falls back to the deterministic mark on load error so
	// a typo'd URL doesn't render a broken-image glyph.
	let logoLoadFailed = $state(false);
	$effect(() => {
		// Reset the failed flag whenever the URL changes so a corrected
		// URL gets another chance to load.
		void current.imageUrl;
		logoLoadFailed = false;
	});

	async function save(): Promise<void> {
		attempted = true;
		websiteTouched = true;
		logoTouched = true;
		await tick();

		// Required-field gate: Name must be filled.
		if (isNameMissing) {
			nameInputEl?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
			nameInputEl?.focus();
			return;
		}
		// URL gates run last so the rest of the form is at least named first.
		if (isWebsiteInvalid || isLogoInvalid) {
			const id = isWebsiteInvalid ? 'rd-website-input' : 'rd-logo-input';
			const el = document.getElementById(id) as HTMLInputElement | null;
			el?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
			el?.focus();
			return;
		}

		const name = draftRecord.name === base.name ? base.name : draftRecord.name.trim();
		if (isNew) {
			const persisted: Roaster = {
				...draftRecord,
				name,
				updatedAt: Date.now()
			};
			library.upsertRoaster(persisted);
		} else {
			// The fields changed here, onto the row as it is now.
			const stored = library.getRoaster(base.id);
			if (stored) {
				let merged: Roaster;
				try {
					merged = mergeRoasterEdit(base, { ...draftRecord, name }, stored);
				} catch (e) {
					toast.error(`Could not save the roaster: ${e instanceof Error ? e.message : String(e)}`);
					return;
				}
				if (!sameRecord(merged, stored)) library.saveEditedRoaster(merged);
			}
		}
		// The `?tab=roasters` query keeps the Roasters tab pinned on return so
		// the user lands where they came from rather than getting bumped
		// to the Bags tab.
		guard.release();
		leaveEditor(resolve('beans?tab=roasters'));
	}

	// Leaving any other way than Save / Cancel / Delete asks first.
	const guard = guardUnsavedChanges(() => dirty);

	function back(): void {
		leaveEditor(resolve('beans?tab=roasters'));
	}

	/** Cancel: drop the draft (asking first when there is one) and leave. */
	async function discard(): Promise<void> {
		if (dirty && !(await confirmAction({ type: 'discardChanges' }, DISCARD_CHANGES))) return;
		guard.release();
		back();
	}

	// Android's editor bar replaces the top bar at phone width.
	usePhoneBar(() =>
		phoneLayout.current
			? {
					title: current.name || 'Untitled roaster',
					back: {
						label: 'Back to Beans',
						onBack: back,
						breadcrumb: isNew ? 'New roaster' : 'Edit roaster'
					},
					actions: [
						{ id: 'cancel', label: 'Cancel', text: 'Cancel', onclick: () => void discard() },
						{ id: 'save', label: 'Save', text: 'Save', primary: true, onclick: () => void save() }
					]
				}
			: {}
	);

	function onRoasterDeleted(): void {
		guard.release();
		leaveEditor(resolve('beans?tab=roasters'));
	}
</script>

<div class="rd-page">
	<!-- Topbar -->
	{#if !phoneLayout.current}
	<header class="rd-bar">
		<button class="rd-back" onclick={back}>
			<ArrowLeftIcon aria-hidden="true" /> Beans
		</button>
		<div class="rd-bar-mid">
			<div class="t-eyebrow">{isNew ? 'New roaster' : 'Edit roaster'}</div>
			<div class="rd-bar-name">{current.name || 'Untitled roaster'}</div>
		</div>
		<div class="rd-bar-actions">
			<button class="rd-btn rd-btn-ghost" onclick={discard}>Cancel</button>
			<button class="rd-btn rd-btn-primary" onclick={save}>
				<CheckIcon aria-hidden="true" />
				Save
			</button>
		</div>
	</header>
	{/if}

	<div class="rd-main">
		<!-- Hero — the same gradient avatar as the bean editor's photo slot,
		     but using the live logo URL when present (falls back to the
		     deterministic mark on null / load error). -->
		<section class="rd-hero">
			<div class="rd-hero-mark" style="--tone: {mt.tone}">
				{#if current.imageUrl && !logoLoadFailed}
					<img
						src={current.imageUrl}
						alt=""
						onerror={() => logoLoadFailed = true}
					/>
				{:else}
					<span class="rd-hero-glyph">{mt.mark}</span>
				{/if}
			</div>
			<div class="rd-hero-text">
				<div class="t-eyebrow">Roastery</div>
				<div class="rd-hero-name">{current.name || 'Untitled roaster'}</div>
				{#if !isNew}
					<div class="rd-hero-sub">
						{beanCount} bag{beanCount === 1 ? '' : 's'} in the library
					</div>
				{/if}
			</div>
		</section>

		<!-- Form -->
		<section class="rd-form">
			{#if viz.connected}
				<div class="rd-frow">
					<div class="rd-frow-l">
						<div class="rd-frow-label">Visualizer catalogue</div>
						<div class="rd-frow-sub">
							Find this roaster to fill in the details. You're asked before anything you
							typed is replaced.
						</div>
					</div>
					<div class="rd-frow-r">
						<CatalogueSearch
							search={searchCatalogueRoasters}
							subline={(r) => r.country ?? ''}
							onPick={applyCatalogueRoaster}
							placeholder="Roaster name"
							listId="catalogue-roaster-results"
							linkedLabel={catalogueLinkLabel}
							linkedTitle="Synced roasters link to this Visualizer catalogue roaster"
							onUnlink={unlinkCatalogueRoaster}
							status={catalogueStatus}
						/>
					</div>
				</div>
			{/if}
			<!-- Name -->
			<div class="rd-frow">
				<div class="rd-frow-l">
					<div class="rd-frow-label">Name <span class="rd-req">*</span></div>
				</div>
				<div class="rd-frow-r">
					<input
						bind:this={nameInputEl}
						class="rd-input"
						class:is-invalid={attempted && isNameMissing}
						value={current.name}
						placeholder="e.g. Counter Culture Coffee"
						autocomplete="off"
						oninput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
					/>
					{#if attempted && isNameMissing}
						<div class="rd-required">Required</div>
					{/if}
				</div>
			</div>

			<!-- Website -->
			<div class="rd-frow">
				<div class="rd-frow-l">
					<div class="rd-frow-label">Website</div>
					<div class="rd-frow-sub">Where to buy again — opens in a new tab.</div>
				</div>
				<div class="rd-frow-r">
					<input
						id="rd-website-input"
						class="rd-input"
						class:is-invalid={(websiteTouched || attempted) && isWebsiteInvalid}
						type="url"
						inputmode="url"
						autocomplete="url"
						aria-invalid={(websiteTouched || attempted) && isWebsiteInvalid}
						value={current.website ?? ''}
						placeholder="https://counterculturecoffee.com"
						oninput={(e) => patch({ website: (e.currentTarget as HTMLInputElement).value || null })}
						onblur={() => websiteTouched = true}
					/>
					{#if (websiteTouched || attempted) && isWebsiteInvalid}
						<div class="rd-required">Must start with https:// or http://</div>
					{/if}
				</div>
			</div>

			<!-- Logo URL + preview -->
			<div class="rd-frow">
				<div class="rd-frow-l">
					<div class="rd-frow-label">Logo URL</div>
					<div class="rd-frow-sub">
						32×32 thumbnail on the roaster card. Falls back to the mark on load
						error.
					</div>
				</div>
				<div class="rd-frow-r">
					<div class="rd-logo-row">
						<input
							id="rd-logo-input"
							class="rd-input rd-logo-input"
							class:is-invalid={(logoTouched || attempted) && isLogoInvalid}
							type="url"
							inputmode="url"
							autocomplete="url"
							aria-invalid={(logoTouched || attempted) && isLogoInvalid}
							value={current.imageUrl ?? ''}
							placeholder="https://…/logo.png"
							oninput={(e) =>
								patch({
								imageUrl: (e.currentTarget as HTMLInputElement).value || null
							})}
							onblur={() => logoTouched = true}
						/>
						<div class="rd-logo-preview" style="--tone: {mt.tone}">
							{#if current.imageUrl && !logoLoadFailed}
								<img
									src={current.imageUrl}
									alt="logo preview"
									onerror={() => logoLoadFailed = true}
								/>
							{:else}
								<span class="rd-logo-mark">{mt.mark}</span>
							{/if}
						</div>
					</div>
					{#if (logoTouched || attempted) && isLogoInvalid}
						<div class="rd-required">Must start with https:// or http://</div>
					{/if}
				</div>
			</div>

			<!-- City + Country -->
			<div class="rd-frow">
				<div class="rd-frow-l">
					<div class="rd-frow-label">Location</div>
					<div class="rd-frow-sub">City stays local; country also drives the Roasters tab region filter.</div>
				</div>
				<div class="rd-frow-r">
					<div class="rd-grid2">
						<input
							class="rd-input"
							value={current.city ?? ''}
							placeholder="Portland"
							autocomplete="address-level2"
							oninput={(e) =>
								patch({
									city: (e.currentTarget as HTMLInputElement).value || null
								})}
						/>
						<input
							class="rd-input"
							value={current.country ?? ''}
							placeholder="USA"
							autocomplete="country-name"
							oninput={(e) =>
								patch({
									country: (e.currentTarget as HTMLInputElement).value || null
								})}
						/>
					</div>
				</div>
			</div>

			<!-- Notes -->
			<div class="rd-frow">
				<div class="rd-frow-l">
					<div class="rd-frow-label">Notes</div>
					<div class="rd-frow-sub">
						Free-form, private to you — never pushed to Visualizer.
					</div>
				</div>
				<div class="rd-frow-r">
					<textarea
						class="rd-input rd-textarea"
						rows="4"
						value={current.notes}
						placeholder="Favourite single origins, subscription cadence, contact…"
						oninput={(e) =>
							patch({
								notes: (e.currentTarget as HTMLTextAreaElement).value
							})}
					></textarea>
				</div>
			</div>
		</section>

		<div class="rd-foot">
			{#if !isNew}
				<div class="rd-foot-del">
					<RoasterDeleteSplit
						roasterId={current.id}
						roasterName={current.name}
						linkedBeanCount={beanCount}
						label="Delete roaster"
						size="md"
						onDeleted={onRoasterDeleted}
					/>
				</div>
			{/if}
			<button class="rd-btn rd-btn-ghost" onclick={discard}>Cancel</button>
			<button class="rd-btn rd-btn-primary rd-btn-lg" onclick={save}>
				<CheckIcon aria-hidden="true" />
				Save
			</button>
		</div>
	</div>
</div>

<style>
	.rd-page {
		min-height: 100vh;
		background: var(--bg-page);
		color: var(--fg-1);
		display: flex;
		flex-direction: column;
	}

	/* Topbar — mirrors BeanEditPage. */
	.rd-bar {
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
	.rd-back {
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
	.rd-back:hover {
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.06);
	}
	.rd-bar-mid {
		flex: 1 1 auto;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.rd-bar-name {
		font-family: var(--font-serif);
		font-size: 16px;
		font-weight: 500;
		color: var(--fg-1);
		letter-spacing: -0.01em;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.rd-bar-actions {
		display: inline-flex;
		gap: 8px;
		align-items: center;
	}

	.rd-btn {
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
	.rd-btn-ghost {
		background: rgba(var(--tint-rgb), 0.04);
		border-color: rgba(var(--tint-rgb), 0.1);
		color: var(--fg-1);
	}
	.rd-btn-ghost:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.rd-btn-primary {
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
	}
	.rd-btn-primary:hover {
		background: var(--copper-600);
	}
	.rd-btn-lg {
		padding: 10px 22px;
		font-size: 14px;
	}

	/* Main column — centred, narrower than BeanEditPage since the form is
	   ~5 fields rather than ~25. */
	.rd-main {
		max-width: 720px;
		width: 100%;
		margin: 0 auto;
		padding: 28px var(--page-pad-x, 24px) 60px;
		display: flex;
		flex-direction: column;
		gap: 24px;
	}

	/* Hero — small avatar + heading. The avatar mirrors the bean editor's
	   `.be-photo-drop` gradient pattern so the two pages share a visual
	   language. */
	.rd-hero {
		display: grid;
		grid-template-columns: 96px 1fr;
		gap: 18px;
		align-items: center;
	}
	.rd-hero-mark {
		width: 96px;
		height: 96px;
		border-radius: var(--radius-md);
		background:
			linear-gradient(135deg, color-mix(in srgb, var(--tone) 88%, transparent), var(--tone)),
			var(--tone);
		display: flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
		box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.08);
	}
	.rd-hero-mark img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.rd-hero-glyph {
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 44px;
		color: rgba(255, 255, 255, 0.94);
		letter-spacing: -0.02em;
	}
	.rd-hero-text {
		display: flex;
		flex-direction: column;
		gap: 4px;
		min-width: 0;
	}
	.rd-hero-name {
		font-family: var(--font-serif);
		font-size: 22px;
		font-weight: 500;
		color: var(--fg-1);
		letter-spacing: -0.01em;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.rd-hero-sub {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
	}

	/* Form rows — mirror BeanEditPage's `.be-frow` so the two pages have
	   matching label / control geometry. */
	.rd-form {
		display: flex;
		flex-direction: column;
		gap: 18px;
		padding: 20px;
		background: rgba(var(--tint-rgb), 0.03);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-md);
	}
	.rd-frow {
		display: grid;
		grid-template-columns: minmax(160px, 200px) 1fr;
		gap: 16px;
		align-items: start;
	}
	@media (max-width: 640px) {
		.rd-frow {
			grid-template-columns: 1fr;
			gap: 6px;
		}
	}
	.rd-frow-l {
		display: flex;
		flex-direction: column;
		gap: 2px;
		padding-top: 8px;
	}
	.rd-frow-label {
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.rd-frow-sub {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-muted);
		line-height: 1.4;
	}
	.rd-req {
		color: var(--danger);
	}
	.rd-frow-r {
		display: flex;
		flex-direction: column;
		gap: 4px;
		min-width: 0;
	}
	.rd-required {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--danger);
	}

	.rd-input {
		background: var(--bg-page);
		border: 1px solid var(--field-border);
		border-radius: var(--radius-sm);
		padding: 9px 12px;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
		width: 100%;
		min-width: 0;
		transition: border-color var(--dur-1) var(--ease);
	}
	.rd-input:focus {
		outline: 0;
		border-color: var(--copper-400);
	}
	.rd-input.is-invalid {
		border-color: var(--danger);
	}
	.rd-textarea {
		font-family: var(--font-sans);
		min-height: 96px;
		resize: vertical;
	}

	/* Two-column row for City + Country. Wraps on narrow viewports. */
	.rd-grid2 {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 10px;
	}
	@media (max-width: 480px) {
		.rd-grid2 {
			grid-template-columns: 1fr;
		}
	}

	/* Logo URL row — input + preview thumbnail. The thumbnail sits flush
	   right at 32×32 so the URL input keeps the rest of the row width. */
	.rd-logo-row {
		display: flex;
		gap: 10px;
		align-items: center;
	}
	.rd-logo-input {
		flex: 1 1 auto;
		min-width: 0;
	}
	.rd-logo-preview {
		flex: 0 0 32px;
		width: 32px;
		height: 32px;
		border-radius: var(--radius-sm);
		background:
			linear-gradient(135deg, color-mix(in srgb, var(--tone) 88%, transparent), var(--tone)),
			var(--tone);
		display: inline-flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
		box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.08);
	}
	.rd-logo-preview img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.rd-logo-mark {
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 14px;
		color: rgba(255, 255, 255, 0.92);
		letter-spacing: -0.02em;
	}

	/* Foot — actions + (in edit mode) a delete button anchored left. */
	.rd-foot {
		display: flex;
		gap: 8px;
		align-items: center;
		padding-top: 8px;
	}
	/* Pushes the delete control to the left edge; Cancel/Save stay right. */
	.rd-foot-del {
		margin-right: auto;
	}
</style>
