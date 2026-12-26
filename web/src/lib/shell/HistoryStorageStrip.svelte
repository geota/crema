<script lang="ts">
	/**
	 * `HistoryStorageStrip` — stays up while the shot history's storage needs
	 * the user (#310 P3w, SPEC §1 and §6):
	 *
	 * - **lost**: the store was made and is gone. Nothing migrates silently and
	 *   nothing writes to it; each way back is an explicit choice: the daily
	 *   rows snapshot, a backup, the old copy (with its date and count), or
	 *   starting empty.
	 * - **not stored** (#1361): a finished shot the recipe page couldn't store.
	 *   Only this page has it, and it is tried again until it is stored.
	 * - **unavailable**: the store won't open now. New shots are kept aside in
	 *   the pending journal. Crema tries again by itself (`opening.svelte.ts`),
	 *   and Try again does it now. One a newer Crema wrote needs that Crema.
	 * - **unsaved**: a shot's curve couldn't be written (storage full). It's
	 *   in memory and goes with each later save; Download keeps a copy now.
	 * - **nearly full** (95% of the browser's quota): stays while it lasts,
	 *   with Back up and Free up space (#310 P6w).
	 * - **getting full** (80%): one notice with the same, until dismissed;
	 *   it comes back only after use drops below 80% and climbs again.
	 * - **back up** (#487): the last backup is two weeks old and there are
	 *   newer shots, or there was never one; Dismiss puts it off for as long
	 *   again (`#lib/backup/reminder.svelte.js`).
	 *
	 * While anything is unsaved, closing the tab asks first.
	 *
	 * `restart` is the failed start's (#1343): nothing runs there, so once the
	 * history is back Crema starts again, on `to` when given.
	 */
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import Icon from '#lib/icons/Icon.svelte';
	import { getHistoryStore } from '#lib/history/index.js';
	import { exportStoredShotAsV2Json } from '#lib/history/v2-export.js';
	import { shotFilename } from '#lib/history/model.js';
	import { downloadBlob } from '#lib/utils/download.js';
	import { confirmAction, confirmDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { confirmText } from '#lib/components/shared/confirm-copy.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { getStorageWatch } from '#lib/history/storage-watch.svelte.js';
	import { getHistoryReads, shotSpan } from '#lib/history/reads.svelte.js';
	import { historyOpening } from '#lib/history/opening.svelte.js';
	import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';
	import { recipeChangesHeld } from '#lib/history-db/recipe-capture.js';
	import { getBackupReminder } from '#lib/backup/reminder.svelte.js';

	let { restart }: { restart?: (to?: string) => void } = $props();

	const history = getHistoryStore();
	const watch = getStorageWatch();
	onMount(() => watch.start());
	// After each save: rows changed, so storage may have too (at most every 30 s).
	$effect(() => {
		if (!history.loaded) return;
		void history.rowsVersion;
		watch.checkSoon();
	});
	const usedPct = $derived(
		watch.usage != null && watch.quota ? Math.min(100, Math.round((watch.usage / watch.quota) * 100)) : null
	);
	const toStorage = () => void goto('/settings#sharing');
	const reminder = getBackupReminder();
	onMount(() => reminder.start());
	const span = getHistoryReads().watch(() => (history.health === 'ok' ? shotSpan() : null), null, history);
	const backupDue = $derived(reminder.dueFor(span.value));
	let busy = $state(false);
	let snapshots = $state<{ name: string; at: number; rows: number }[]>([]);

	$effect(() => {
		if (history.health !== 'lost') return;
		void history.snapshotInfo().then((s) => (snapshots = s));
	});

	onMount(() => {
		const warn = (e: BeforeUnloadEvent) => {
			if (!history.hasUnsaved && !recipeChangesHeld()) return;
			e.preventDefault();
			e.returnValue = '';
		};
		window.addEventListener('beforeunload', warn);
		return () => window.removeEventListener('beforeunload', warn);
	});

	const dateOf = (ms: number) => (ms > 0 ? new Date(ms).toLocaleDateString() : 'an earlier day');

	async function run(what: () => Promise<unknown>, done: string, to?: string): Promise<unknown> {
		if (busy) return false;
		busy = true;
		try {
			const result = await what();
			if (result && history.health === 'ok') {
				toast.success(done);
				// Curves the archive held damaged: said, never used (#420 FC-N5).
				const lost = history.lastRecovery?.notRestored ?? 0;
				if (lost > 0) {
					const message = `${lost === 1 ? 'One shot’s curve' : `${lost} shots’ curves`} couldn’t be restored: ${lost === 1 ? 'its archive file was' : 'their archive files were'} damaged. Those shots keep their rows without a curve.`;
					// A restart takes a toast down before anyone reads it.
					if (restart) await confirmDialog({ title: 'Some curves are missing', message, confirmLabel: 'Continue' });
					else toast.error(message, 10000);
				}
				restart?.(to);
			}
			else toast.error(history.storageError ?? 'That didn’t work. Try another way.');
			return result;
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
			return false;
		} finally {
			busy = false;
		}
	}

	async function startEmpty(): Promise<void> {
		const ok = await confirmAction({ type: 'startEmptyHistory' }, confirmText({ type: 'startEmptyHistory' }));
		if (ok) await run(() => history.startEmpty(), 'History starts empty.');
	}

	async function restoreBackup(): Promise<void> {
		const ok = await confirmDialog({
			title: 'Restore a backup?',
			message: 'This starts an empty history, then opens Settings to restore a backup into it.',
			confirmLabel: 'Continue'
		});
		if (!ok) return;
		const result = await run(() => history.startEmpty(), 'Choose a backup to restore.', '/settings#sharing');
		if (result && history.health === 'ok' && !restart) void goto('/settings#sharing');
	}

	/** What the curve archive holds, as far as this browser allows one (#420 FC-N3). */
	$effect(() => {
		if (history.health === 'lost') void history.countArchiveNow();
	});
	const archiveLine = $derived.by(() => {
		const a = history.archiveStatus;
		if (a === undefined) return 'Counting the curves the curve archive holds…';
		if (!a) {
			return 'This browser keeps no curve archive: a recovery brings back rows without curves, apart from the shots this tab opened or recorded last.';
		}
		const still = history.archiveCaughtUp ? '' : ' The archive was still being filled when the history went, so some may be missing.';
		return `Curves come back for shots already archived (${a.files} curves), whichever you choose.${still}`;
	});

	function downloadUnsaved(): void {
		for (const shot of history.unsavedRows()) {
			const blob = new Blob([exportStoredShotAsV2Json(shot, { fullSeries: true })], { type: 'application/json' });
			downloadBlob(shotFilename(shot), blob);
		}
	}
</script>

{#if bootedRecipeApp()?.recipeShotNotStored}
	<div class="hs-strip" role="alert" data-testid="shot-not-stored">
		<Icon cls="ph ph-warning-circle" aria-hidden="true" />
		<span class="hs-label">
			A shot isn’t saved: this browser couldn’t store it. Keep Crema open. It will save once there’s room.
		</span>
		<div class="hs-actions">
			<button type="button" class="hs-btn" onclick={toStorage}>Free up space</button>
		</div>
	</div>
{/if}
{#if history.health === 'lost'}
	<div class="hs-strip" role="alert">
		<Icon cls="ph ph-warning-circle" aria-hidden="true" />
		<span class="hs-label">
			{#if history.markerUnreadable}
				Crema can’t tell where your shot history is kept in this browser. Nothing has been changed. Choose how to go on.
			{:else}
				Your shot history’s storage is missing from this browser. Nothing has been changed. Choose how to get it back.
			{/if}
			{#if history.unsavedShots.length > 0}
				{history.unsavedShots.length === 1 ? 'One shot is' : `${history.unsavedShots.length} shots are`} only in this tab: keep it open until you choose, and they go into what you choose. {archiveLine}
			{/if}
		</span>
		<div class="hs-actions">
			{#each snapshots as snap (snap.name)}
				<button type="button" class="hs-btn" disabled={busy} onclick={() => void run(() => history.recoverSnapshot(snap.name), 'History restored from the daily copy.')}>
					Daily copy ({dateOf(snap.at)}, {snap.rows} shots; curves from the archive where it has them)
				</button>
			{/each}
			{#if snapshots.length > 1 && !history.onStage2}
				<button type="button" class="hs-btn" disabled={busy} onclick={() => void run(() => history.recoverSnapshot('all'), 'History restored from every daily copy.')}>
					Recover from all copies (merged, newest first; curves from the archive where it has them)
				</button>
			{/if}
			<button type="button" class="hs-btn" disabled={busy} onclick={() => void restoreBackup()}>Restore a backup</button>
			{#if history.oldCopy && history.oldCopy.rows > 0}
				<button type="button" class="hs-btn" disabled={busy} onclick={() => void run(() => history.recoverOldCopy(), 'History recovered from the old copy.')}>
					Old copy ({dateOf(history.oldCopy.at)}, {history.oldCopy.rows} shots)
				</button>
			{/if}
			<button type="button" class="hs-btn" disabled={busy} onclick={() => void startEmpty()}>Start empty</button>
			{#if history.unsavedShots.length > 0}
				<button type="button" class="hs-btn" onclick={downloadUnsaved}>
					{history.unsavedShots.length === 1 ? 'Download this shot' : 'Download these shots'}
				</button>
			{/if}
		</div>
	</div>
{:else if history.health === 'unavailable'}
	<div class="hs-strip" role="alert">
		<Icon cls="ph ph-warning-circle" aria-hidden="true" />
		<span class="hs-label">
			{#if historyOpening().phase === 'newer'}
				A newer Crema wrote your shot history. Update Crema to open it. New shots are kept aside until then.
			{:else}
				Your shot history can’t be opened right now. New shots are kept aside until it can. Crema keeps trying.
			{/if}
		</span>
		<button type="button" class="hs-btn" disabled={busy} onclick={() => void run(() => history.tryAgain(), 'Shot history is back.')}>
			Try again
		</button>
	</div>
{:else if history.unsavedShots.length > 0}
	<div class="hs-strip" role="alert">
		<Icon cls="ph ph-warning-circle" aria-hidden="true" />
		<span class="hs-label">
			{history.unsavedShots.length === 1
				? 'This shot’s curve isn’t saved: storage is full.'
				: `${history.unsavedShots.length} shots’ curves aren’t saved: storage is full.`}
			It will save once there’s room.
		</span>
		<div class="hs-actions">
			<button type="button" class="hs-btn" onclick={downloadUnsaved}>
				{history.unsavedShots.length === 1 ? 'Download this shot' : 'Download these shots'}
			</button>
			<button type="button" class="hs-btn" onclick={toStorage}>Free up space</button>
		</div>
	</div>
{:else if watch.level === 'nearly-full'}
	<div class="hs-strip" role="alert" data-testid="storage-nearly-full">
		<Icon cls="ph ph-warning-circle" aria-hidden="true" />
		<span class="hs-label">
			Storage is nearly full{usedPct != null ? ` (${usedPct}% of what this browser allows Crema)` : ''}. New shots
			may not save. Back up, then free up space. Nothing is deleted on its own.
		</span>
		<div class="hs-actions">
			<button type="button" class="hs-btn" onclick={toStorage}>Back up</button>
			<button type="button" class="hs-btn" onclick={toStorage}>Free up space</button>
		</div>
	</div>
{:else if watch.gettingFullNotice}
	<div class="hs-strip" role="status" data-testid="storage-getting-full">
		<Icon cls="ph ph-info" aria-hidden="true" />
		<span class="hs-label">
			Storage is getting full{usedPct != null ? ` (${usedPct}% of what this browser allows Crema)` : ''}. Back up, and
			free up space if you need room. Nothing is deleted on its own.
		</span>
		<div class="hs-actions">
			<button type="button" class="hs-btn" onclick={toStorage}>Back up</button>
			<button type="button" class="hs-btn" onclick={toStorage}>Free up space</button>
			<button type="button" class="hs-btn" onclick={() => watch.dismissGettingFull()}>Dismiss</button>
		</div>
	</div>
{:else if backupDue}
	<div class="hs-strip" role="status" data-testid="backup-reminder">
		<Icon cls="ph ph-info" aria-hidden="true" />
		<span class="hs-label">{reminder.message}</span>
		<div class="hs-actions">
			<button type="button" class="hs-btn" onclick={toStorage}>Back up</button>
			<button type="button" class="hs-btn" onclick={() => reminder.dismiss()}>Dismiss</button>
		</div>
	</div>
{/if}

<style>
	.hs-strip {
		position: sticky;
		top: var(--ptop-clear, 0px);
		z-index: 30;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 10px;
		padding: 8px 16px;
		background: var(--bg-surface-2);
		border-bottom: 1px solid var(--hairline);
		color: var(--fg-2);
		font-family: var(--font-sans);
		font-size: 13px;
	}
	.hs-label {
		flex: 1 1 240px;
		min-width: 0;
	}
	.hs-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
	}
	.hs-btn {
		flex: 0 0 auto;
		min-height: 32px;
		padding: 4px 12px;
		border: 1px solid var(--hairline-strong);
		border-radius: 999px;
		background: var(--bg-surface);
		color: var(--fg-1);
		font: inherit;
		font-weight: 600;
		cursor: pointer;
	}
	.hs-btn:hover {
		border-color: var(--copper-400);
	}
	.hs-btn:focus-visible {
		outline: 2px solid var(--copper-400);
		outline-offset: 2px;
	}
	.hs-btn:disabled {
		opacity: 0.6;
		cursor: default;
	}
</style>
