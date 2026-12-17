<script lang="ts">
	/**
	 * `SaverPhotoRows` — the screensaver's photo rows (SS3, #841), shown in
	 * Display › Screensaver when the background is Photos
	 * (`screensaver-modes.md` "Settings rows", "Web: a folder handle, or a
	 * copied folder").
	 *
	 *  - **Chrome, Edge:** the linked folder: Choose / Change, Check now,
	 *    Forget, "Allow" when the browser asks again, and the advice to
	 *    install Crema (an installed Crema keeps the folder without asking).
	 *  - **Safari, Firefox:** the copied folder: Import a folder / Import
	 *    again, Forget, and the notes on what may remove the copies.
	 *  - **Slideshow photos:** the folder's photos, newest first, with "New"
	 *    and "Unavailable" badges and "Mark new photos seen". Read-only: to
	 *    remove a photo, remove it from the folder.
	 */
	import type { Attachment } from 'svelte/attachments';
	import { getSaverPhotoLibrary, type SaverPhotoLibrary } from '#lib/saver/photo-library.svelte.js';
	import type { SaverPhoto } from '#lib/saver/photo-types.js';
	import { saverPhotoCap } from '#lib/saver/rules.js';
	import StRow from './StRow.svelte';
	import StButton from './StButton.svelte';

	let { library = getSaverPhotoLibrary() }: { library?: SaverPhotoLibrary } = $props();

	const folder = $derived(library.folder);
	const live = $derived(library.mode === 'live');
	const photos = $derived(folder.kind === 'ready' ? folder.photos : []);
	const newCount = $derived(photos.filter((p) => library.newPhotos.has(p.key)).length);
	const unavailableCount = $derived(photos.filter((p) => library.unavailable.has(p.key)).length);

	let busy = $state(false);
	let picker = $state<HTMLInputElement>();

	/** Run a row action; the picker and the permission prompt are asked
	 *  synchronously inside `run`, while the click still counts. */
	function act(run: () => Promise<unknown>): void {
		if (busy) return;
		busy = true;
		// A refusal (a factory reset under way) needs no message: the tab reloads.
		run()
			.catch(() => {})
			.finally(() => (busy = false));
	}

	const count = (n: number): string => n.toLocaleString();
	const clock = (ms: number): string =>
		new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });

	/** "24 photos", "Showing the newest 500 of 1,240" or "No photos in X". */
	function photoCount(state: typeof folder, copied: boolean): string {
		if (state.kind !== 'ready') return '';
		if (state.photos.length === 0) return `No photos in ${state.name}`;
		if (state.total > saverPhotoCap()) return `Showing the newest ${count(state.photos.length)} of ${count(state.total)}`;
		const n = state.photos.length;
		return copied ? `Copied ${count(n)} ${n === 1 ? 'photo' : 'photos'}` : `${count(n)} ${n === 1 ? 'photo' : 'photos'}`;
	}

	const folderTitle = $derived(
		folder.kind === 'ready' || folder.kind === 'needsPermission' || folder.kind === 'missing'
			? `Folder · ${folder.name}`
			: 'Folder'
	);
	const folderSub = $derived.by(() => {
		switch (folder.kind) {
			case 'loading':
				return 'Reading…';
			case 'none':
				return 'Choose a folder under Pictures. New photos appear by themselves.';
			case 'needsPermission':
				return 'The browser needs your OK to read this folder again. The saver shows the clock until then.';
			case 'missing':
				return 'Folder not found · Choose again';
			case 'ready':
				return [photoCount(folder, false), `checked ${clock(folder.checkedAtMs)}`, newCount > 0 ? `${newCount} new` : '']
					.filter(Boolean)
					.join(' · ');
		}
	});

	const importSub = $derived.by(() => {
		const progress = library.importing;
		if (progress) return `Copying ${count(progress.done)} of ${count(progress.total)}…`;
		if (folder.kind === 'loading') return 'Reading…';
		if (folder.kind !== 'ready') return "This browser can't link a folder, so Crema copies its photos into its own storage.";
		return `${photoCount(folder, true)} · import again to add new ones`;
	});
	const importNote = $derived.by(() => {
		const last = library.lastImport;
		if (!last) return '';
		if (last.error === 'quota') return 'Storage is full. The photos copied before were kept.';
		if (last.error === 'unsupported') return library.unsupportedReason ?? "This browser can't store photos for Crema.";
		if (last.error) return "Couldn't copy the photos. The photos copied before were kept.";
		if (last.skipped > 0) return `${count(last.skipped)} ${last.skipped === 1 ? "photo isn't" : "photos aren't"} supported here and weren't copied.`;
		return '';
	});

	/** Safari (not an installed Crema) clears site data after 7 days without a visit. */
	const safari =
		typeof navigator !== 'undefined' &&
		/Safari\//.test(navigator.userAgent) &&
		!/Chrome|Chromium|CriOS|FxiOS|EdgiOS|Edg\/|Android/.test(navigator.userAgent);
	const installed =
		typeof window !== 'undefined' &&
		((typeof window.matchMedia === 'function' && window.matchMedia('(display-mode: standalone)').matches) ||
			(navigator as Navigator & { standalone?: boolean }).standalone === true);

	function onPicked(): void {
		const input = picker;
		const files = input?.files ? Array.from(input.files) : [];
		if (input) input.value = '';
		if (files.length > 0) act(() => library.importFiles(files));
	}

	/** Load a thumbnail when it scrolls near; free it when it goes. */
	function thumbnail(photo: SaverPhoto): Attachment<HTMLImageElement> {
		return (img) => {
			let url: string | null = null;
			let gone = false;
			const load = (): void => {
				void library.thumbnail(photo).then((blob) => {
					if (gone || !blob) return;
					url = URL.createObjectURL(blob);
					img.src = url;
				});
			};
			let watch: IntersectionObserver | undefined;
			if (typeof IntersectionObserver === 'function') {
				watch = new IntersectionObserver(
					(seen) => {
						if (!seen.some((e) => e.isIntersecting)) return;
						watch?.disconnect();
						load();
					},
					{ rootMargin: '200px' }
				);
				watch.observe(img);
			} else {
				load();
			}
			return () => {
				gone = true;
				watch?.disconnect();
				if (url) URL.revokeObjectURL(url);
			};
		};
	}
</script>

{#if library.unsupportedReason}
	<StRow title="Photos" sub={library.unsupportedReason}>
		{#snippet control()}{/snippet}
	</StRow>
{:else if live}
	<StRow title={folderTitle} sub={folderSub}>
		{#snippet control()}
			<div class="saver-buttons">
				{#if folder.kind === 'none' || folder.kind === 'loading'}
					<StButton
						label="Choose folder"
						variant="primary"
						disabled={busy || folder.kind === 'loading'}
						onClick={() => act(() => library.chooseFolder())}
					/>
				{:else if folder.kind === 'needsPermission'}
					<StButton label="Allow" variant="primary" disabled={busy} onClick={() => act(() => library.allow())} />
					<StButton label="Change" disabled={busy} onClick={() => act(() => library.chooseFolder())} />
					<StButton label="Forget" disabled={busy} onClick={() => act(() => library.forget())} />
				{:else if folder.kind === 'missing'}
					<StButton
						label="Choose again"
						variant="primary"
						disabled={busy}
						onClick={() => act(() => library.chooseFolder())}
					/>
					<StButton label="Forget" disabled={busy} onClick={() => act(() => library.forget())} />
				{:else}
					<StButton label="Change" disabled={busy} onClick={() => act(() => library.chooseFolder())} />
					<StButton label="Check now" disabled={busy} onClick={() => act(() => library.checkNow())} />
					<StButton label="Forget" disabled={busy} onClick={() => act(() => library.forget())} />
				{/if}
			</div>
		{/snippet}
	</StRow>
	{#if !installed && folder.kind !== 'none' && folder.kind !== 'loading'}
		<StRow title="Install Crema" sub="An installed Crema keeps folder access without asking again.">
			{#snippet control()}{/snippet}
		</StRow>
	{/if}
{:else}
	<StRow title="Photos · copied from a folder" sub={importSub}>
		{#snippet control()}
			<div class="saver-buttons">
				<input
					bind:this={picker}
					class="saver-picker"
					type="file"
					accept="image/*"
					webkitdirectory
					multiple
					hidden
					onchange={onPicked}
				/>
				<StButton
					label={folder.kind === 'ready' ? 'Import again' : 'Import a folder'}
					variant={folder.kind === 'ready' ? 'secondary' : 'primary'}
					disabled={busy || folder.kind === 'loading'}
					onClick={() => picker?.click()}
				/>
				{#if folder.kind === 'ready'}
					<StButton label="Forget" disabled={busy} onClick={() => act(() => library.forget())} />
				{/if}
			</div>
		{/snippet}
		{#snippet hint()}{importNote}{/snippet}
	</StRow>
	{#if folder.kind === 'ready' && folder.photos.length > 0}
		{#if safari && !installed}
			<p class="saver-note is-warn">Safari may remove these if you don't open Crema for a week.</p>
		{:else if library.persisted === false}
			<p class="saver-note">The browser may remove these copies when it runs short of space.</p>
		{/if}
	{/if}
{/if}

{#if photos.length > 0}
	<div class="st-row saver-strip-row">
		<div class="st-row-text">
			<div class="st-row-title">Slideshow photos</div>
			<div class="st-row-sub">
				{['Newest first', newCount > 0 ? `${newCount} new` : '', unavailableCount > 0 ? `${unavailableCount} unavailable` : '']
					.filter(Boolean)
					.join(' · ')}
			</div>
		</div>
		<ul class="saver-strip" aria-label="Slideshow photos">
			{#each photos as photo (photo.key)}
				{@const isNew = library.newPhotos.has(photo.key)}
				{@const isUnavailable = library.unavailable.has(photo.key)}
				<li class="saver-thumb" title={photo.name}>
					<img alt={photo.name} {@attach thumbnail(photo)} />
					{#if isUnavailable}
						<span class="saver-badge is-unavailable">Unavailable</span>
					{:else if isNew}
						<span class="saver-badge">New</span>
					{/if}
				</li>
			{/each}
		</ul>
		{#if newCount > 0}
			<div class="saver-strip-actions">
				<StButton label="Mark new photos seen" onClick={() => library.acknowledgeNew()} />
			</div>
		{/if}
	</div>
{/if}

<style>
	.saver-buttons {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: 6px;
	}
	.saver-note {
		margin: 0;
		padding: 0 18px 12px;
		font-family: var(--font-sans);
		font-size: 11px;
		line-height: 1.45;
		color: var(--fg-muted);
	}
	.saver-note.is-warn {
		color: var(--warning);
	}
	/* The strip spans the row: the text above, the thumbnails under it. */
	.st-row.saver-strip-row {
		display: flex;
		flex-direction: column;
		align-items: stretch;
		gap: 10px;
	}
	.saver-strip {
		display: flex;
		gap: 8px;
		margin: 0;
		padding: 0 0 4px;
		list-style: none;
		overflow-x: auto;
		overscroll-behavior-x: contain;
	}
	.saver-thumb {
		position: relative;
		flex: 0 0 82px;
		width: 82px;
		height: 82px;
		border-radius: var(--radius-sm);
		overflow: hidden;
		background: rgba(var(--tint-rgb), 0.06);
	}
	.saver-thumb img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
		/* The name is the alt text: keep it off the tile until the image loads. */
		color: transparent;
		font-size: 0;
	}
	.saver-badge {
		position: absolute;
		left: 0;
		bottom: 0;
		padding: 2px 6px;
		border-top-right-radius: 6px;
		background: var(--bg-surface);
		color: var(--fg-accent);
		font-family: var(--font-sans);
		font-size: 10px;
		font-weight: 600;
	}
	.saver-badge.is-unavailable {
		color: var(--danger);
	}
	.saver-strip-actions {
		display: flex;
	}
</style>
