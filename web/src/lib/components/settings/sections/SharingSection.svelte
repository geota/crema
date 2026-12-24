<script lang="ts">
	import { BackupDestination } from '#lib/core/crema-core.js';
	import { MERGE_RULE } from '#lib/bean/import-rules.js';
	import ArrowSquareOutIcon from 'phosphor-svelte/lib/ArrowSquareOutIcon';
	import ChatsCircleIcon from 'phosphor-svelte/lib/ChatsCircleIcon';
	import CubeIcon from 'phosphor-svelte/lib/CubeIcon';
	import GearIcon from 'phosphor-svelte/lib/GearIcon';
	import HouseIcon from 'phosphor-svelte/lib/HouseIcon';
	import LinkIcon from 'phosphor-svelte/lib/LinkIcon';
	import SignOutIcon from 'phosphor-svelte/lib/SignOutIcon';
	/**
	 * Sharing section — every cloud destination, plus backup / restore.
	 *
	 * The big visual Visualizer card lives here and owns the entire
	 * connection life-cycle: sign in / out, fetching the user's account
	 * identity, the "Test" health-check. Once connected,
	 * `BeanSyncSection` renders below with the actual sync controls. The
	 * Decent account card is `DecentAccountCard`; this section owns the
	 * one-time catch-up offer (`CatchUpRow`) for both destinations and the
	 * shared `ActivityLog`.
	 */
	import { onMount } from 'svelte';
	import { getHistoryStore } from '#lib/history/index.js';
	import { shotHistoryJsonl } from '#lib/history/crema-jsonl.js';
	import { getHistoryReads, liveRows } from '#lib/history/reads.svelte.js';
	import { liveSyncRows } from '#lib/history/sync-view.js';
	import { downloadBlob } from '#lib/utils/download.js';
	import {
		clearVisualizerPremiumCache,
		isVisualizerOauthConfigured,
		revokeVisualizerToken,
		startVisualizerLogin,
		type VisualizerAccount
	} from '#lib/bean/index.js';
	import {
		directionPushes,
		onSyncConfigChange,
		readSyncConfig,
		takeVisualizerJustConnected,
		updateSyncConfig
	} from '#lib/visualizer/index.js';
	import { uploadsHeld } from '#lib/visualizer/sync-config.js';
	import { answerAccountChange, applyAccount, settleEmptyAccountChange } from '#lib/services/visualizer-account.js';
	import { VISUALIZER_RECONNECT_LINE } from '#lib/shell/visualizer-notices.js';
	import { useVisualizerConnection } from '#lib/visualizer/useVisualizerConnection.svelte.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import StSectionHead from '../StSectionHead.svelte';
	import StGroup from '../StGroup.svelte';
	import StRow from '../StRow.svelte';
	import StButton from '../StButton.svelte';
	import StSelect from '../StSelect.svelte';
	import StToggle from '../StToggle.svelte';
	import BeanSyncSection from './BeanSyncSection.svelte';
	import ActivityLog from './ActivityLog.svelte';
	import CatchUpRow from './CatchUpRow.svelte';
	import DecentAccountCard from './DecentAccountCard.svelte';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { describeUnsyncedStop } from '#lib/services/shot-sync.js';
	import { type SharingPrivacy } from '#lib/settings/index.js';
	import {
		backupFileName,
		backupNote as runBackup,
		backupOutcome,
		exportBackup,
		buildBackupFile,
		noteBackupMade,
		driveBackupRefusal,
		driveBackupFailure,
		describeBackupGaps,
		describeBackup,
		applyHeldRestoreChanges,
		describeHeldRestoreChanges,
		webSingletons,
		type HeldRestoreChanges,
		type RestoreMode
	} from '#lib/backup/index.js';
	import type { BackupProgress } from '#lib/backup/stream.js';
	import { confirmActionWith, confirmDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { planNow, prepareBackupFile, runRestore } from '#lib/restore/engine.js';
	import { RestorePicks, restoreFlow as runRestoreFlow, type RestorePick } from '#lib/restore/flow.js';
	import { getDriveAuthStore } from '#lib/drive/store.svelte.js';
	import StorageSection from './StorageSection.svelte';
	import { credentialsStoredUnencrypted } from '#lib/security/credential-status.js';
	import {
		describeDecentDrain,
		isDecentLinked,
		onDecentAccountChange,
		readDecentAccount,
		unsentDecentShots,
		uploadUnsentDecentShots
	} from '#lib/decent/index.js';
	import { getMachineReadout } from '#lib/state/index.js';
	import { backupDate, backupSubtitle } from '#lib/drive/backup-list.js';
	import { downloadBackup, listBackups, uploadBackup, type DriveFile } from '#lib/drive/rest.js';

	const history = getHistoryStore();
	const appCtx = getCremaAppContext();
	const viz = useVisualizerConnection();
	const oauthConfigured = isVisualizerOauthConfigured();

	let account = $state<VisualizerAccount | null>(null);
	let accountError = $state<string | null>(null);
	let signingIn = $state(false);
	let testStatus = $state<
		| { kind: 'idle' }
		| { kind: 'testing' }
		| { kind: 'ok'; message: string }
		| { kind: 'error'; message: string }
	>({ kind: 'idle' });
	/** Cached premium-tier flag, kept in sync with the persisted config so
	   the eyebrow line picks up Test results without a reload. */
	let premium = $state<boolean | null>(readSyncConfig().premium);
	/** Reactive snapshot of the sync-config, so the Upload-options controls
	   reflect a change made elsewhere (the prefs now live in the sync-config). */
	let syncCfg = $state(readSyncConfig());

	// Fetch the account the first time we observe a connection — the helper's
	// mount seed or a later sign-in. Guarded on account/error so it loads once
	// per connect and never retries a failure into a loop. (Replaces the old
	// onMount seed-then-load; the connection gate itself now lives in
	// `useVisualizerConnection`.)
	$effect(() => {
		if (viz.connected && account === null && accountError === null) void loadAccount();
	});

	onMount(() =>
		onSyncConfigChange((next) => {
			premium = next.premium;
			syncCfg = next;
		})
	);

	// ── Decent account (geota/crema#84) ─────────────────────────────────
	// The card itself (sign-in / out, status, auto-upload toggle) is
	// `DecentAccountCard`; this section keeps the account state because the
	// catch-up offer below needs it.
	const machine = getMachineReadout();
	let decent = $state(readDecentAccount());
	const decentLinked = $derived(isDecentLinked(decent));
	const liveSerial = $derived(machine.serialNumber);
	onMount(() => onDecentAccountChange((next) => (decent = next)));

	/** A stored sign-in sits in localStorage unencrypted (no Web Crypto key in
	 *  this browser) — said out loud rather than silently (review 05 P3-6).
	 *  Re-read whenever either account changes. */
	const signInsUnencrypted = $derived.by(() => {
		void viz.connected;
		void decent;
		return credentialsStoredUnencrypted();
	});

	// ── Catch-up offer ──────────────────────────────────────────────────
	// The moment a destination becomes able to receive shots is when the
	// user is thinking about it — offer the existing shots once, inline,
	// instead of a permanent "upload unsent" row. Raised from the handlers
	// where that happens (sign-in, auto-upload on, shot push direction on,
	// a Visualizer sign-in landing back here); "Not now" dismisses it.
	type CatchUp = { destination: 'Visualizer' | 'Decent'; count: number };
	let catchUp = $state<CatchUp | null>(null);
	let catchUpBusy = $state<{ done: number; total: number } | null>(null);

	function vizBacklogCount(): number {
		return history.loaded ? history.visualizerBacklog.length : 0;
	}
	/** Offer the Visualizer catch-up if shots would now auto-upload there. */
	function offerVisualizerCatchUp(): void {
		const cfg = readSyncConfig();
		if (!directionPushes(cfg.direction.shots) || !cfg.autoUpload || uploadsHeld(cfg)) return;
		const count = vizBacklogCount();
		if (count > 0) catchUp = { destination: 'Visualizer', count };
	}
	/** Offer the Decent catch-up if shots would now auto-upload there. */
	function offerDecentCatchUp(): void {
		const acct = readDecentAccount();
		if (!isDecentLinked(acct) || !acct.autoUpload || acct.needsReauth) return;
		if (!history.loaded) return;
		const count = unsentDecentShots(liveSyncRows(history)).length;
		if (count > 0) catchUp = { destination: 'Decent', count };
	}
	function setVisualizerAutoUpload(on: boolean): void {
		updateSyncConfig({ autoUpload: on });
		if (on) offerVisualizerCatchUp();
	}
	// A Visualizer sign-in just completed (the OAuth callback flagged it).
	onMount(() => {
		const justConnected = takeVisualizerJustConnected();
		void (async () => {
			// A different account with nothing to upload has nothing to ask.
			await settleEmptyAccountChange(history);
			if (justConnected) offerVisualizerCatchUp();
		})();
	});

	/** The user's answer: yes uploads the backlog, no keeps those shots off this account. */
	async function answerChange(upload: boolean): Promise<void> {
		answerAccountChange(upload);
		if (!upload) return;
		catchUp = { destination: 'Visualizer', count: vizBacklogCount() };
		await runCatchUp();
	}

	async function runCatchUp(): Promise<void> {
		const offer = catchUp;
		if (!offer || catchUpBusy) return;
		catchUpBusy = { done: 0, total: offer.count };
		try {
			if (offer.destination === 'Visualizer') {
				const api = appCtx().services;
				if (api) {
					const result = await api.shots.uploadUnsynced(history);
					await api.queue.drain();
					const notice = describeUnsyncedStop(result);
					if (notice) toast[notice.kind](notice.message);
				}
			} else {
				const result = await uploadUnsentDecentShots({
					onProgress: (done, total) => (catchUpBusy = { done, total })
				});
				const notice = describeDecentDrain(result);
				if (notice) toast[notice.kind](notice.message);
			}
		} catch (err) {
			toast.error(`Upload failed: ${err instanceof Error ? err.message : String(err)}`);
		} finally {
			catchUpBusy = null;
			catchUp = null;
		}
	}

	async function loadAccount(): Promise<void> {
		const api = appCtx().services;
		if (!api) return;
		accountError = null;
		try {
			account = await api.beans.fetchAccount();
			// Settles a hold the sign-in left, or a change no one has seen yet.
			if (account.id) applyAccount(account.id);
		} catch (e) {
			accountError = e instanceof Error ? e.message : String(e);
		}
	}

	async function signIn(): Promise<void> {
		if (!oauthConfigured) return;
		signingIn = true;
		try {
			await startVisualizerLogin({ returnTo: '/settings' });
		} catch (e) {
			console.error('[Crema] startVisualizerLogin failed:', e);
			signingIn = false;
		}
	}

	async function disconnect(): Promise<void> {
		const api = appCtx().services;
		if (api) {
			const tokens = await api.tokens.getTokens();
			if (tokens?.accessToken) await revokeVisualizerToken(tokens.accessToken);
			await api.tokens.clearTokens();
		}
		// Tier flag is per-account — a fresh sign-in (or the same account
		// after a tier change on visualizer.coffee) shouldn't inherit it.
		clearVisualizerPremiumCache();
		updateSyncConfig({ needsReconnect: false, accountUnconfirmed: false });
		// Reflect the disconnect optimistically. `clearTokens` above also fires
		// the connection subscription, but that echoes back a tick later; setting
		// it here keeps the card snappy (the echo is then a redundant no-op).
		viz.connected = false;
		account = null;
		accountError = null;
		testStatus = { kind: 'idle' };
	}

	async function testNow(): Promise<void> {
		const api = appCtx().services;
		if (!api) return;
		testStatus = { kind: 'testing' };
		const r = await api.beans.testConnection();
		if (r.ok) {
			testStatus = {
				kind: 'ok',
				message:
					r.premium === false
						? 'Connected — free tier (read-only sync for beans / roasters).'
						: r.premium === true
							? 'Connected — Supporter tier (full sync).'
							: 'Connected — tier could not be verified (will retry on next Sync).'
			};
		} else {
			testStatus = { kind: 'error', message: r.error };
		}
	}

	/** Card eyebrow — connection state + account identity + public/private
	   profile state + cached tier. Stays put when transient status
	   (test results, errors) takes over the meta line.

	   - public/private comes from `MeResponse.public`; the API has no
	     `PATCH /me`, so it's display-only — the user toggles it on
	     visualizer.coffee. Omitted when an older `/me` cache lacks the
	     field.
	   - The tier segment reads the cached `premium` flag. It's
	     `null` until the first probe (initial load on a fresh sign-in)
	     and we omit the suffix in that case rather than show a
	     potentially-wrong label. Click "Test" to populate it. */
	const cardEyebrow = $derived.by(() => {
		if (!viz.connected) {
			if (syncCfg.needsReconnect) return 'Sign-in ended';
			return oauthConfigured ? 'Not connected' : 'OAuth not configured';
		}
		if (!account) {
			return accountError ? 'Connected · profile unavailable' : 'Connected';
		}
		const visibility =
			typeof account.public === 'boolean'
				? account.public
					? ' · public profile'
					: ' · private'
				: '';
		const tier =
			premium === true ? ' · Premium' : premium === false ? ' · Free' : '';
		return `Connected · ${account.name}${visibility}${tier}`;
	});

	/** Status message shown in the card meta line — transient. */
	const cardStatus = $derived.by(() => {
		if (!viz.connected) {
			if (!oauthConfigured) {
				return 'Set `VITE_VISUALIZER_CLIENT_ID` in `web/.env.local` and restart the dev server.';
			}
			if (syncCfg.needsReconnect) return VISUALIZER_RECONNECT_LINE;
			return 'Free community service for sharing and comparing espresso shots';
		}
		if (testStatus.kind === 'testing') return 'Testing…';
		if (testStatus.kind === 'ok') return testStatus.message;
		if (testStatus.kind === 'error') return testStatus.message;
		if (accountError) return `Couldn't fetch your profile: ${accountError}`;
		return 'Signed in';
	});

	/** Export the local shot history as the core's Crema `crema/v1` JSONL —
	 *  the file Android's shot import reads too (F10). */
	async function exportHistory(): Promise<void> {
		// Not loaded is not empty: an export now would hold no shots. Say so (REVIEW-472 N4).
		const stillLoading = (): void => void toast.info('The shot history is still loading, so nothing was exported. Try again in a moment.');
		if (!history.loaded) return stillLoading();
		// The rows carry no samples (#310 P4w): each shot goes whole, loaded a
		// batch at a time. A read that fails stops the export, so no file goes
		// out with empty curves. Every live row, from one state (#310 W3).
		let ids: string[];
		try {
			ids = (await getHistoryReads().answer(liveRows())).map((s) => s.id);
		} catch {
			return stillLoading();
		}
		const whole = [];
		try {
			for (let i = 0; i < ids.length; i += 25) whole.push(...(await history.loadMany(ids.slice(i, i + 25))));
		} catch {
			toast.error('The shot history couldn’t be read, so nothing was exported. Try again.');
			return;
		}
		const blob = new Blob([shotHistoryJsonl(whole, Date.now(), __APP_VERSION__)], {
			type: 'application/x-ndjson'
		});
		downloadBlob('crema-history.crema.jsonl', blob);
	}

	/** Brief inline feedback for the Back-up action (shown under that row). */
	let backupNote = $state<string | null>(null);
	/** Brief inline feedback for a Restore (shown under the Merge / Replace rows,
	 *  where the user clicks — not under "Back up everything"). */
	let restoreNote = $state<string | null>(null);

	/** The running backup's cancel, file or Drive; null when none runs. */
	let backupRun = $state<AbortController | null>(null);

	/** "Building backup… 120 of 300 shots", for a walk's progress. */
	function progressLine(p: BackupProgress): string {
		return p.shotsTotal > 0 ? `Building backup… ${p.shotsWritten} of ${p.shotsTotal} shots` : 'Building backup…';
	}

	/** Build + download a full `crema-backup/v1` bundle of everything local. */
	async function backUp(): Promise<void> {
		if (backupRun) return;
		const run = new AbortController();
		backupRun = run;
		backupNote = 'Building backup…';
		try {
			backupNote = await runBackup(() =>
				exportBackup(undefined, {
					signal: run.signal,
					onProgress: (p) => (backupNote = progressLine(p))
				})
			);
		} finally {
			backupRun = null;
		}
	}

	let restoreInput = $state<HTMLInputElement | null>(null);
	let pendingRestoreMode = $state<RestoreMode>('merge');

	/** Open the file picker for a restore. A Replace asks after the pick, with
	 *  the real numbers. */
	function pickRestore(mode: RestoreMode): void {
		pendingRestoreMode = mode;
		if (restoreInput) {
			restoreInput.value = '';
			restoreInput.click();
		}
	}

	/**
	 * A restore never applies the webhook or wider Visualizer sharing on its
	 * own — a backup can come from someone else (review 05 P3-1). Show exactly
	 * what it would change (the full webhook URL) and apply only on OK.
	 * Resolves whether the held changes were applied.
	 */
	async function confirmHeldRestoreChanges(held: HeldRestoreChanges | null): Promise<boolean> {
		if (!held) return false;
		const ok = await confirmDialog({
			title: 'Apply sharing settings from this backup?',
			message:
				'The backup also wants to:\n' +
				describeHeldRestoreChanges(held) +
				'\n\nOnly apply these if the backup is yours. Your data was restored either way.',
			confirmLabel: 'Apply',
			cancelLabel: 'Keep mine'
		});
		if (ok) applyHeldRestoreChanges(held);
		return ok;
	}

	/** Restores picked from a file or Drive: the newest pick wins (#413, #425). */
	const restorePicks = new RestorePicks();

	/** Plan, report, run (`#lib/restore/flow`), then the held sharing changes. */
	async function restoreFlow(
		file: Blob,
		mode: RestoreMode,
		name: string,
		say: (line: string) => void
	): Promise<string> {
		const pick = restorePicks.start();
		try {
			return await restorePick(pick, file, mode, name, say);
		} finally {
			pick.end();
		}
	}

	async function restorePick(
		pick: RestorePick,
		file: Blob,
		mode: RestoreMode,
		name: string,
		say: (line: string) => void
	): Promise<string> {
		// Read a piece at a time and checked before the plan (#310 P2w-b).
		const prepared = await prepareBackupFile(file, name);
		const singletons = webSingletons();
		const { line, outcome } = await runRestoreFlow(mode, {
			plan: (revive) => planNow(prepared, mode, revive),
			run: (revive, expected) =>
				runRestore(prepared, mode, { reviveDeleted: revive, expected }, { singletons: singletons.sink }),
			// The action's gate from the core's table, rendered by the confirm adapter (#608).
			confirm: ({ action, ...o }) => confirmActionWith(action, o),
			// To Drive when it's connected, as Android does; else to a file.
			backUp: () => (drive.connected ? driveBackupOutcome(say) : backupOutcome()),
			backUpTo: () => (drive.connected ? BackupDestination.Drive : BackupDestination.File),
			say,
			// The newest pick wins (#413, #425): a newer one at its report or running.
			superseded: pick.superseded,
			reported: pick.reported
		});
		const held = outcome ? singletons.held() : null;
		if (held && !(await confirmHeldRestoreChanges(held))) {
			return line + ' Kept your webhook / Visualizer sharing settings.';
		}
		return line;
	}

	/** Read the chosen `.crema` file and restore it (merge or replace). */
	async function onRestoreFile(event: Event): Promise<void> {
		const file = (event.target as HTMLInputElement).files?.[0];
		if (!file) return;
		try {
			const say = (line: string) => (restoreNote = line);
			restoreNote = await restoreFlow(file, pendingRestoreMode, file.name, say);
		} catch (err) {
			restoreNote = err instanceof Error ? `Restore failed: ${err.message}` : 'Restore failed.';
		}
	}

	// ── Google Drive backup ──────────────────────────────────────────────
	const drive = getDriveAuthStore();
	let driveNote = $state<string | null>(null);
	let driveBusy = $state(false);

	async function driveConnect(): Promise<void> {
		driveBusy = true;
		driveNote = 'Connecting Google Drive…';
		try {
			await drive.connect();
			driveNote = null;
		} catch (err) {
			driveNote = err instanceof Error ? err.message : 'Could not connect Google Drive.';
		} finally {
			driveBusy = false;
		}
	}

	/** Build the .crema.zip bundle + upload a fresh (timestamped) copy to Drive. */
	async function driveBackup(): Promise<void> {
		driveBusy = true;
		driveNote = 'Building backup…';
		try {
			driveNote = await driveBackupLine((line) => (driveNote = line));
		} finally {
			driveBusy = false;
		}
	}

	/**
	 * {@link driveBackup}'s build and upload, its progress to `say`: the line
	 * saying how it went. Also a Replace restore's "Back up to Drive first".
	 */
	async function driveBackupLine(say: (line: string) => void): Promise<string> {
		return (await driveBackupOutcome(say)).line;
	}

	/** A Drive backup, and whether it was uploaded whole (`ok`). */
	async function driveBackupOutcome(say: (line: string) => void): Promise<{ ok: boolean; line: string }> {
		let uploading = false;
		try {
			const run = new AbortController();
			backupRun = run;
			const built = await buildBackupFile(undefined, {
				signal: run.signal,
				onProgress: (p) => say(progressLine(p))
			});
			if (!built) return { ok: false, line: 'Nothing to back up yet.' };
			try {
				const refusal = driveBackupRefusal(built.contents);
				if (refusal) return { ok: false, line: refusal };
				say('Backing up to Drive…');
				const token = await drive.accessToken();
				uploading = true;
				await uploadBackup(token, backupFileName(), built.file, 'application/zip', run.signal);
				noteBackupMade();
				return {
					ok: true,
					line: `Backed up to Drive — ${describeBackup(built.contents)}.${describeBackupGaps(built.contents)}`
				};
			} finally {
				await built.release();
			}
		} catch (err) {
			return { ok: false, line: driveBackupFailure(err, uploading) };
		} finally {
			backupRun = null;
		}
	}

	/** The backups to pick from, newest first, while the list is open. */
	let driveFiles = $state<DriveFile[] | null>(null);

	/** List what's in Drive: any backup can be restored, not just the newest. */
	async function driveChoose(): Promise<void> {
		driveBusy = true;
		driveNote = 'Fetching from Drive…';
		try {
			const files = await listBackups(await drive.accessToken());
			driveFiles = files.length > 0 ? files : null;
			driveNote = files.length > 0 ? null : 'No backups found in Drive.';
		} catch (err) {
			driveNote = err instanceof Error ? `Drive list failed: ${err.message}` : 'Drive list failed.';
		} finally {
			driveBusy = false;
		}
	}

	/** Restore the backup `file`, merge or replace, through the same report. */
	async function driveRestore(file: DriveFile, mode: RestoreMode): Promise<void> {
		driveBusy = true;
		driveNote = 'Fetching from Drive…';
		try {
			const token = await drive.accessToken();
			const backup = await downloadBackup(token, file.id);
			driveFiles = null;
			driveNote = await restoreFlow(backup, mode, file.name, (line) => (driveNote = line));
		} catch (err) {
			driveNote = err instanceof Error ? `Drive restore failed: ${err.message}` : 'Drive restore failed.';
		} finally {
			driveBusy = false;
		}
	}

	/** Opens Settings › Sharing › Home automation (#828). */
	let { openHomeAutomation }: { openHomeAutomation: () => void } = $props();
</script>

<StSectionHead
	eyebrow="Third-party"
	title="Sharing"
	sub="Crema is local-only — there's no Crema account. Shots and profiles live on this device. Connect Visualizer if you want to back up, share, or compare shots online."
/>
{#if signInsUnencrypted}
	<p class="st-signin-unencrypted" role="status">
		This browser can't encrypt saved sign-ins, so your Visualizer or Decent sign-in is stored
		unencrypted on this device. Sign out on shared devices.
	</p>
{/if}

<!-- Visualizer card — owns the full connection life-cycle (sign in / out,
     account identity, Test). Once `connected`, BeanSyncSection below
     handles the actual sync controls + log. -->
<div class="st-visualizer">
	<div class="st-visualizer-glyph">
		<svg viewBox="0 0 48 48" width="40" height="40" aria-hidden="true">
			<path
				d="M 4 36 Q 12 8, 24 24 T 44 12"
				fill="none"
				stroke="var(--copper-400)"
				stroke-width="2.5"
				stroke-linecap="round"
			/>
			<circle cx="24" cy="24" r="3.5" fill="var(--copper-400)" />
			<circle cx="44" cy="12" r="2.5" fill="rgba(var(--tint-rgb), 0.6)" />
			<circle cx="4" cy="36" r="2.5" fill="rgba(var(--tint-rgb), 0.6)" />
		</svg>
	</div>
	<div class="st-visualizer-info">
		<div
			class="t-eyebrow"
			style="color:{viz.connected
				? 'var(--copper-400)'
				: oauthConfigured
					? 'rgba(var(--tint-rgb), 0.5)'
					: 'var(--warning)'}"
		>
			{cardEyebrow}
		</div>
		<div class="st-visualizer-name">visualizer.coffee</div>
		<div class="st-visualizer-meta">
			{#if !viz.connected && !oauthConfigured}
				Set <code>VITE_VISUALIZER_CLIENT_ID</code> in <code>web/.env.local</code> and restart the dev server.
			{:else}
				{cardStatus}
			{/if}
		</div>
		<div class="st-visualizer-meta-row">
			<!-- Public/private is settable only on visualizer.coffee — the
			     spec has no `PATCH /me`, so Crema only displays the state.
			     The visualizer.coffee link below is the change path. -->
			<a
				class="st-visualizer-link"
				href="https://visualizer.coffee"
				target="_blank"
				rel="noreferrer noopener"
			>
				visualizer.coffee <ArrowSquareOutIcon aria-hidden="true" />
			</a>
		</div>
	</div>
	<div class="st-visualizer-actions">
		{#if viz.connected}
			<StButton
				label={testStatus.kind === 'testing' ? 'Testing…' : 'Test'}
				icon="plugs-connected"
				disabled={testStatus.kind === 'testing'}
				onClick={testNow}
			/>
			<button type="button" class="st-btn st-btn-danger" onclick={disconnect}>
				<SignOutIcon aria-hidden="true" />Disconnect
			</button>
		{:else}
			<StButton
				label={signingIn ? 'Redirecting…' : syncCfg.needsReconnect ? 'Reconnect' : 'Sign in'}
				icon="sign-in"
				variant="primary"
				disabled={!oauthConfigured || signingIn}
				onClick={signIn}
			/>
			{#if syncCfg.needsReconnect}
				<StButton label="Forget" onClick={disconnect} />
			{/if}
		{/if}
	</div>
</div>

<!-- Connected-state sync controls (the shared activity log renders below the cards). -->
{#if viz.connected}
	<BeanSyncSection onShotPushEnabled={offerVisualizerCatchUp} />
	{#if syncCfg.accountUnconfirmed}
		<StGroup title="Account">
			<StRow
				title="Checking your account"
				sub="Crema can't yet confirm which Visualizer account this is, so nothing syncs. It keeps trying."
			>
				{#snippet control()}{/snippet}
			</StRow>
		</StGroup>
	{:else if syncCfg.accountChangeAsk}
		<StGroup title="Account">
			<StRow
				title="This is a different Visualizer account"
				sub={`Upload the ${vizBacklogCount()} shot(s) on this device to ${account?.name ?? 'it'}? Not now keeps them off this account. New shots still upload.`}
			>
				{#snippet control()}
					<StButton label="Not now" onClick={() => answerChange(false)} />
					<StButton label="Upload" icon="cloud-arrow-up" variant="primary" onClick={() => answerChange(true)} />
				{/snippet}
			</StRow>
		</StGroup>
	{/if}
	{#if catchUp?.destination === 'Visualizer'}
		<StGroup title="Catch up">
			{@render catchUpRow(catchUp)}
		</StGroup>
	{/if}

	<!-- Upload options — the three settings buildShotPayload has always
	     applied on the wire (privacy / include profile / include notes);
	     surfaced here so they're no longer invisible defaults. The privacy
	     value is the DEFAULT for new uploads — each shot can override it
	     from the History detail's Sharing block. -->
	<StGroup title="Upload options" sub="Defaults applied to every shot upload.">
		<StRow
			title="Auto-upload finished shots"
			sub="Push each shot to Visualizer when it completes. Off = upload manually from History."
		>
			{#snippet control()}
				<StToggle on={syncCfg.autoUpload} onChange={setVisualizerAutoUpload} />
			{/snippet}
		</StRow>
		<StRow
			title="Default privacy"
			sub="Who can see uploaded shots. Public = community feed; unlisted = direct link only; private = just you. Individual shots can override this in History."
		>
			{#snippet control()}
				<StSelect
					value={syncCfg.privacy}
					options={[
						{ value: 'public', label: 'Public' },
						{ value: 'unlisted', label: 'Unlisted' },
						{ value: 'private', label: 'Private' }
					]}
					onChange={(v) => updateSyncConfig({ privacy: v as SharingPrivacy })}
				/>
			{/snippet}
		</StRow>
		<StRow
			title="Include profile"
			sub="Attach the full recipe (every segment) to uploads. Off = share the telemetry, keep the recipe."
		>
			{#snippet control()}
				<StToggle
					on={syncCfg.includeProfile}
					onChange={(v) => updateSyncConfig({ includeProfile: v })}
				/>
			{/snippet}
		</StRow>
		<StRow
			title="Include tasting notes"
			sub="Attach your journal text to uploads. Ratings and numbers always ride along."
		>
			{#snippet control()}
				<StToggle
					on={syncCfg.includeNotes}
					onChange={(v) => updateSyncConfig({ includeNotes: v })}
				/>
			{/snippet}
		</StRow>
	</StGroup>
{/if}

<DecentAccountCard
	account={decent}
	{liveSerial}
	onLinked={offerDecentCatchUp}
	onAutoUploadEnabled={offerDecentCatchUp}
>
	{#if catchUp?.destination === 'Decent'}
		{@render catchUpRow(catchUp)}
	{/if}
</DecentAccountCard>

{#snippet catchUpRow(offer: CatchUp)}
	<CatchUpRow
		destination={offer.destination}
		count={offer.count}
		progress={catchUpBusy}
		onUpload={() => void runCatchUp()}
		onDismiss={() => (catchUp = null)}
	/>
{/snippet}

<!-- One activity log across every destination. -->
{#if viz.connected || decentLinked}
	<ActivityLog />
{/if}

<StGroup
	title="Backup & restore"
	sub="One file with all your custom profiles, beans, roasters, shots and settings — keep it safe or move it to another device."
>
	<StRow
		title="Back up everything"
		sub={backupNote ??
			'Download a .crema.zip bundle of everything on this device — including bean photos.'}
	>
		{#snippet control()}
			{#if backupRun && !driveBusy}
				<StButton label="Cancel" icon="x" onClick={() => backupRun?.abort()} />
			{:else}
				<StButton
					label="Back up"
					icon="download-simple"
					variant="primary"
					disabled={backupRun != null || !history.loaded}
					onClick={backUp}
				/>
			{/if}
		{/snippet}
	</StRow>
	<StRow
		title="Restore — merge"
		sub={restoreNote ?? MERGE_RULE}
	>
		{#snippet control()}
			<StButton label="Merge" icon="upload-simple" onClick={() => void pickRestore('merge')} />
		{/snippet}
	</StRow>
	<StRow
		title="Restore — replace"
		sub={restoreNote ?? "Make this device match a backup. You'll see what changes first."}
	>
		{#snippet control()}
			<StButton label="Replace" icon="trash" onClick={() => void pickRestore('wipe')} />
		{/snippet}
	</StRow>
</StGroup>

<StorageSection />

<input
	bind:this={restoreInput}
	type="file"
	accept=".crema.zip,.zip,application/zip,.crema.jsonl,.jsonl,.ndjson,.crema,application/x-ndjson,application/json"
	onchange={onRestoreFile}
	style="display: none"
/>

<StGroup
	title="Google Drive"
	sub={driveNote ??
		(drive.connected
			? 'Back up to your Drive or restore a backup from it. Crema only sees the files it created.'
			: drive.configured
				? 'Connect Google Drive to back up online (drive.file — Crema only sees its own backups).'
				: 'Set VITE_GOOGLE_DRIVE_CLIENT_ID in web/.env.local to enable Drive backup.')}
>
	{#if drive.connected}
		<StRow title="Back up to Drive" sub="Upload a fresh bundle to your Google Drive.">
			{#snippet control()}
				{#if backupRun && driveBusy}
					<StButton label="Cancel" icon="x" onClick={() => backupRun?.abort()} />
				{:else}
					<StButton
						label={driveBusy ? 'Working…' : 'Back up'}
						icon="cloud-arrow-up"
						variant="primary"
						disabled={driveBusy || backupRun != null}
						onClick={driveBackup}
					/>
				{/if}
			{/snippet}
		</StRow>
		<StRow title="Restore from Drive" sub="Choose a backup to merge or replace.">
			{#snippet control()}
				<StButton
					label={driveBusy ? 'Working…' : 'Restore…'}
					icon="cloud-arrow-down"
					disabled={driveBusy}
					onClick={driveChoose}
				/>
			{/snippet}
		</StRow>
		{#each driveFiles ?? [] as file (file.id)}
			<StRow title={backupDate(file)} sub={backupSubtitle(file)}>
				{#snippet control()}
					<StButton
						label="Merge"
						icon="cloud-arrow-down"
						disabled={driveBusy}
						onClick={() => driveRestore(file, 'merge')}
					/>
					<StButton
						label="Replace"
						icon="trash"
						disabled={driveBusy}
						onClick={() => driveRestore(file, 'wipe')}
					/>
				{/snippet}
			</StRow>
		{/each}
		<StRow title="Disconnect Google Drive" sub="Forget the Drive sign-in on this device.">
			{#snippet control()}
				<StButton
					label="Disconnect"
					icon="sign-out"
					onClick={() => {
						driveFiles = null;
						void drive.signOut();
					}}
				/>
			{/snippet}
		</StRow>
	{:else}
		<StRow title="Connect Google Drive" sub="Sign in to enable online backup.">
			{#snippet control()}
				<StButton
					label="Connect"
					icon="sign-in"
					variant="primary"
					disabled={!drive.configured}
					onClick={driveConnect}
				/>
			{/snippet}
		</StRow>
	{/if}
</StGroup>

<StGroup title="Local export" sub="Download a copy of your local data.">
	<StRow
		title="History export"
		sub="One-shot download of your entire shot history as JSON. Useful for spreadsheets and other tools."
	>
		{#snippet control()}
			<StButton label="Export" icon="download-simple" disabled={!history.loaded} onClick={exportHistory} />
		{/snippet}
	</StRow>
</StGroup>

<div class="st-otherint">
	<div class="st-group-title">Other integrations</div>
	<div class="st-otherint-grid">
		<div class="st-otherint-card">
			<ChatsCircleIcon weight="duotone" aria-hidden="true" />
			<div class="st-otherint-title">DecentForum</div>
			<div class="st-otherint-sub">
				Share a profile from the library straight to a forum post.
			</div>
			<button type="button" class="st-btn st-btn-secondary" disabled>
				<LinkIcon aria-hidden="true" />Connect
			</button>
		</div>
		<div class="st-otherint-card">
			<CubeIcon weight="duotone" aria-hidden="true" />
			<div class="st-otherint-title">Insight</div>
			<div class="st-otherint-sub">
				Decent's profile marketplace. Import and rate profiles.
			</div>
			<button type="button" class="st-btn st-btn-secondary" disabled>
				<LinkIcon aria-hidden="true" />Connect
			</button>
		</div>
		<div class="st-otherint-card">
			<HouseIcon weight="duotone" aria-hidden="true" />
			<div class="st-otherint-title">Home automation</div>
			<div class="st-otherint-sub">Publish the DE1 to your MQTT broker: Home Assistant, openHAB, Node-RED.</div>
			<button type="button" class="st-btn st-btn-secondary" onclick={openHomeAutomation}>
				<GearIcon aria-hidden="true" />Set up
			</button>
		</div>
	</div>
</div>
