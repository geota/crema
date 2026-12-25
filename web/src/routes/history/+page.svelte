<script lang="ts">
	import {
		describeDecentDrain,
		isDecentLinked,
		liveMachineIdentity,
		onDecentAccountChange,
		readDecentAccount,
		unsentDecentShots,
		uploadAndReportDecent,
		uploadUnsentDecentShots,
		scheduleDecentReplaceAfterEdit
	} from '#lib/decent/index.js';
	import {
		shotUploadTargets,
		type UploadTarget
	} from '#lib/history/upload-targets.js';
	import { registerUploadBatch, reportUploadOutcome } from '#lib/history/upload-toast.js';
	import Icon from '#lib/icons/Icon.svelte';
	import ArrowsLeftRightIcon from 'phosphor-svelte/lib/ArrowsLeftRightIcon';
	import ChartLineIcon from 'phosphor-svelte/lib/ChartLineIcon';
	import MagnifyingGlassIcon from 'phosphor-svelte/lib/MagnifyingGlassIcon';
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import UploadSimpleIcon from 'phosphor-svelte/lib/UploadSimpleIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import { page } from '$app/state';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { leaveShot, openShot, phoneShotId } from '#lib/shell/phone-nav.js';
	import { usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import PhoneChipRow from '#lib/shell/PhoneChipRow.svelte';
	import PhoneDropdownPill from '#lib/shell/PhoneDropdownPill.svelte';
	import PhoneFab from '#lib/shell/PhoneFab.svelte';
	import PhoneOverflowSheet, { type OverflowItem } from '#lib/shell/PhoneOverflowSheet.svelte';
	import PhoneSearch from '#lib/shell/PhoneSearch.svelte';
	import PhoneSortPill from '#lib/shell/PhoneSortPill.svelte';
	import DotsThreeVerticalIcon from 'phosphor-svelte/lib/DotsThreeVerticalIcon';
	import DownloadSimpleIcon from 'phosphor-svelte/lib/DownloadSimpleIcon';
	import FunnelSimpleIcon from 'phosphor-svelte/lib/FunnelSimpleIcon';
	import FileCodeIcon from 'phosphor-svelte/lib/FileCodeIcon';
	import FileTextIcon from 'phosphor-svelte/lib/FileTextIcon';
	/**
	 * History — the `/history` route: the shot library, ported from
	 * `HistoryPage` in `history-page.jsx`.
	 *
	 * The stats strip, the filter strip (per-profile chips + a range selector)
	 * and the split pane — a scrollable `ShotRow` list and a `ShotDetail` pane.
	 * At phone width (≤ 600 px) the list and the detail are two screens, with
	 * real history entries between them (`#lib/shell/phone-nav`).
	 * That arrangement follows Android's `PhoneHistoryScreen` on the same state
	 * and handlers: bar actions, tiles, chips, day-grouped rows, floating Log
	 * brew.
	 *
	 * ## Real vs. stubbed
	 *
	 * The history is **real**: shots are recorded to `localStorage` by the
	 * orchestrator's `ShotCompleted` handler (`lib/state/app.svelte.ts`) and
	 * read here from the `lib/history` store — there is no mock data. The
	 * `ShotDetail` curve chart redraws the **stored** telemetry series. Tasting
	 * notes and the star rating are editable and persist to the same store.
	 *
	 * Until a shot has been pulled the page shows a genuine empty state.
	 *
	 * Save-as-profile from a history row is a planned follow-on.
	 */
	import {
		getHistoryStore,
		exportStoredShotAsV2Json,
		shotFilename,
		isBrewLog,
		methodOf,
		recentNames,
		COFFEE_FILTER_PREFIX,
		liveShot,
		historyDroppedNotice,
		selectedShot,
		shotStamp,
		shotTime,
		filterScopeKey,
		type SelectionPin
	} from '#lib/history/index.js';
	import type { AnyShot, ShotRow as Row, StoredShot } from '#lib/history/index.js';
	import { saveShotDraft, type ShotEditDraft, type ShotSaveOutcome } from '#lib/history/shot-edits.js';
	import { historyPageScroller } from '#lib/history/page-scroll.js';
	import { confirmDiscardChanges } from '#lib/beans/unsaved-guard.js';
	import { DetailHold } from '#lib/history/detail-hold.svelte.js';
	import { ShotRow, ShotDetail, CompareOverlay } from '#lib/components/history/index.js';
	import PhoneShotRow from '#lib/components/history/PhoneShotRow.svelte';
	import VirtualShotList from '#lib/components/history/VirtualShotList.svelte';
	import { arrayItems } from '#lib/components/history/virtual-window.js';
	import { RunRows, runRowsRange } from '#lib/history/run-rows.svelte.js';
	import { HistoryListModel } from '#lib/history/list-model.svelte.js';
	import type { SortDir, SortField } from '#lib/history/list-filter.js';
	import {
		fallbackRowHeights,
		listItems,
		rowHeight,
		rowSamples,
		ROW_GAP,
		setRowHeight,
		RECIPE_RATIO_FROM,
		STACK_BELOW,
		type ListItem
	} from '#lib/history/list-items.js';
	import {
		HISTORY_RANGES,
		minuteBucket,
		msToNextMinute,
		rangeCutoff,
		type HistoryRange
	} from '#lib/history/range.js';
	import ShotImportDialog from '#lib/components/history/ShotImportDialog.svelte';
	import LogBrewDialog from '#lib/components/brewlog/LogBrewDialog.svelte';
	import { methodLabel, type LogBrewPrefill } from '#lib/brew/methods.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { getSettingsStore, convertWeight } from '#lib/settings/index.js';
	import { getCaptureStore, captureJsonl } from '#lib/capture/index.js';
	import { nextFreeName } from '#lib/capture/zip-names.js';
	import { downloadBlob, filenameStamp } from '#lib/utils/download.js';
	import { strToU8 } from 'fflate';
	import { writeZip } from '#lib/utils/zip.js';
	import FilterPills from '#lib/components/shared/FilterPills.svelte';
	import SortPill from '#lib/components/shared/SortPill.svelte';
	import SplitButton from '#lib/components/shared/SplitButton.svelte';
	import { getBeanStore } from '#lib/bean/index.js';
	import { promptBagEmpty } from '#lib/bean/bag-empty-prompt.js';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { onMount, tick, untrack } from 'svelte';
	import { appendSyncLog, readSyncConfig } from '#lib/visualizer/index.js';
	import { uploadPending } from '#lib/history/store.svelte.js';
	import { p3RowsOf } from '#lib/history/p3-rows.js';
	import { getHistoryReads, liveRows, rowsListed } from '#lib/history/reads.svelte.js';
	import { shotHistoryJsonl } from '#lib/history/crema-jsonl.js';
	import type { HistoryQuery } from '#lib/history-db/window.svelte.js';
	import { canDeleteRemote, canPushShots as canPushShotsNow } from '#lib/visualizer/sync-config.js';
	import { markShotEdits } from '#lib/visualizer/pending-edits.js';
	import { readQueue } from '#lib/services/queue-store.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { describeUnsyncedStop } from '#lib/services/shot-sync.js';
	import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { deleteShotText, shotWhen } from '#lib/components/shared/confirm-copy.js';
	import { recallView } from '#lib/state/view-memory.js';
	import { persistView, useScrollMemory } from '#lib/state/use-view-memory.svelte.js';
	import { historyDb } from '#lib/history-db/start.js';
	import { HistoryDbError, type ClientStatus } from '#lib/history-db/client.js';
	import type { RunEdit } from '#lib/history-db/protocol.js';
	import { maySearch, MIN_SEARCH_CHARS } from '#lib/history-db/window.svelte.js';
	import { DevOracle, loadReference, ORACLE_ON } from '#lib/history-db/oracle.js';
	import { IndexList } from '#lib/history/index-list.svelte.js';
	import { dayEdges, fieldOfSortKey, historyLive, historyQuery } from '#lib/history/index-query.js';
	import { ListKind, sortKeys } from '#lib/bean/list-view.js';
	import { splitFilterPills } from '#lib/history/filter-pills.js';
	import HiddenByFiltersNote from '#lib/components/history/HiddenByFiltersNote.svelte';
	import { getCustomMethodStore } from '#lib/brew/custom-methods.svelte.js';
	import { COFFEE_FILTER_PREFIX as COFFEE_PREFIX } from '#lib/history/search.js';
	import { RECIPE_BOOT_ENABLED } from '#lib/state/app-boot.svelte.js';
	import SaveAsRecipeSheet from '#lib/components/recipes/SaveAsRecipeSheet.svelte';
	import UpdateRecipeSheet from '#lib/components/recipes/UpdateRecipeSheet.svelte';
	import { mintRecipeId, recipeFromPlan, runShotIds, saveAsRecipePlan, type RecipeDocJson, type RunRecordJson, type SaveSource } from '#lib/brew/recipe-doc.js';
	import { legacyRunSection, runSection } from '#lib/history/run-detail.js';
	import { brewRecipe, mayBrewRecipe } from '#lib/brew/load-verdict.js';
	import { getRecipeStore, isBuiltinRecipe } from '#lib/brew/recipes.svelte.js';
	import RecipeDocEditor from '#lib/components/recipes/RecipeDocEditor.svelte';
	import { passesChip, type HistoryChip } from '#lib/history/list-filter.js';

	const store = getHistoryStore();
	const historyReads = getHistoryReads();
	const appCtx = getCremaAppContext();
	const settings = getSettingsStore();
	const beanLibrary = getBeanStore();

	/**
	 * Resolve a shot's effective tag list for filter facets / matching.
	 * Reads `shot.tags` first (the persisted single-source-of-truth),
	 * then falls back to the live bean's tags via the snapshot's
	 * `beanId` FK. Historical shots that completed before bean tags
	 * propagated to `shot.tags` (and shots whose bean tags were edited
	 * later) still surface their bean tags in the /history filter —
	 * read-only, no persistence side effect.
	 *
	 * Live-bean lookup is acceptable here ONLY because this is a pure
	 * UI filter — it never writes the result back into the snapshot,
	 * so a later bean rename / retag doesn't rewrite history.
	 */
	function effectiveShotTags(shot: AnyShot): readonly string[] {
		if (shot.tags && shot.tags.length > 0) return shot.tags;
		const beanId = shot.bean?.beanId ?? null;
		if (!beanId) return [];
		return beanLibrary.getBean(beanId)?.tags ?? [];
	}

	/**
	 * Outcome of the most recent import — `null` when no import has been
	 * attempted in this session, a banner-shaped object otherwise. Picked
	 * up by the toast strip below the page header.
	 */
	let importBanner = $state<
		| { kind: 'success'; message: string }
		| { kind: 'error'; message: string }
		| null
	>(null);
	/** Whether an import is currently running — disables the picker. */
	let importing = $state(false);

	/**
	 * Hand-off from the hidden `<input type="file">` to the CremaApp
	 * importer. Iterates the picked files so the user can drop a whole
	 * `history/` folder once and add every shot in one click.
	 */
	/**
	 * Whether a bulk export is in flight — the zip path is async (each
	 * shot's raw capture is an IndexedDB lookup) so the button shows a
	 * spinner while the archive builds.
	 */
	let exporting = $state(false);

	/**
	 * Bulk Export — two formats surfaced via the Export split-button:
	 *
	 * - **Community v2 (default click)** — every shot collapses into
	 *   one `.jsonl` file with one community-v2 JSON per line. Small,
	 *   single-file, re-importable by every DE1 app.
	 * - **Replayable capture** — `.zip` of per-shot `.jsonl` raw BLE
	 *   captures. Shots without raw bytes (imports, pre-recorder)
	 *   are skipped with a count logged.
	 */
	/**
	 * History's main export (#625), as Android's: the Crema `crema/v1` file
	 * (`shotHistoryJsonl`, the one Settings › Sharing writes and both shells
	 * import), of every shot or of the ones the current filter lists.
	 */
	async function exportCrema(scope: 'all' | 'filter'): Promise<void> {
		if (shots.length === 0 || exporting) return;
		exporting = true;
		try {
			const query =
				scope === 'all'
					? liveRows()
					: rowsListed(JSON.parse(indexQueryKey) as HistoryQuery, () => model.filtered);
			const ids = (await historyReads.answer(query)).map((s) => s.id);
			const whole = [];
			for (let i = 0; i < ids.length; i += 25) whole.push(...(await store.loadMany(ids.slice(i, i + 25))));
			const blob = new Blob([shotHistoryJsonl(whole, Date.now(), __APP_VERSION__)], {
				type: 'application/x-ndjson'
			});
			downloadBlob(`crema-history-${filenameStamp()}.crema.jsonl`, blob);
		} catch (err) {
			console.error('History export failed', err);
			toast.error(`Export failed: ${err instanceof Error ? err.message : String(err)}`);
		} finally {
			exporting = false;
		}
	}

	async function exportAllCommunity(): Promise<void> {
		if (shots.length === 0 || exporting) return;
		exporting = true;
		try {
			await exportAllAsV2Jsonl();
		} catch (err) {
			console.error('History export failed', err);
			toast.error(`Export failed: ${err instanceof Error ? err.message : String(err)}`);
		} finally {
			exporting = false;
		}
	}
	async function exportAllReplay(): Promise<void> {
		if (shots.length === 0 || exporting) return;
		exporting = true;
		try {
			await exportAllAsReplayZip();
		} catch (err) {
			console.error('History replay export failed', err);
			toast.error(`Export failed: ${err instanceof Error ? err.message : String(err)}`);
		} finally {
			exporting = false;
		}
	}

	/**
	 * The rows carry no samples (#310 P4w): each shot is loaded whole, a batch
	 * at a time. A read that fails stops the export, so no file goes out with
	 * empty curves.
	 */
	async function exportAllAsV2Jsonl(): Promise<void> {
		// Every live row, by a query, whole and from one state (#310 W3).
		const ids = (await historyReads.answer(liveRows())).map((s) => s.id);
		const lines: string[] = [];
		for (let i = 0; i < ids.length; i += 25) {
			for (const whole of await store.loadMany(ids.slice(i, i + 25))) {
				lines.push(JSON.stringify(JSON.parse(exportStoredShotAsV2Json(whole))));
			}
		}
		const jsonl = lines.join('\n');
		const blob = new Blob([jsonl], { type: 'application/x-ndjson' });
		downloadBlob(`crema-history-${filenameStamp()}.jsonl`, blob);
	}

	/**
	 * Walk every recorded shot, fetch its raw BLE capture from
	 * IndexedDB, and pack the captured ones into a single `.zip` of
	 * `.jsonl` files. Shots with no capture (imports + pre-recorder
	 * shots) are SKIPPED so the archive stays a pure replay bundle —
	 * mixing v2 JSON in would confuse downstream tools that expect
	 * `.jsonl` everywhere. The skipped count surfaces in a toast so the
	 * user knows how many shots had no replayable bytes.
	 *
	 * Filename inside the zip is `{shotStamp}.jsonl`, where the stamp
	 * comes from `shotFilename` minus its `.shot.json` suffix; two shots in
	 * one second get `-2`, `-3` … so neither replaces the other (#885).
	 */
	async function exportAllAsReplayZip(): Promise<void> {
		const captureStore = getCaptureStore();
		// fflate's `zip` takes a plain `{ filename: Uint8Array }` map +
		// a callback. Pre-resolve every shot's bytes serially so the
		// IndexedDB awaits don't fight the zip's worker.
		const files: Record<string, Uint8Array> = {};
		const taken = new Set<string>();
		let skipped = 0;
		// Every live row, by a query, whole and from one state (#310 W3).
		for (const shot of await historyReads.answer(liveRows())) {
			const entries = await captureStore.get(shot.id).catch(() => null);
			if (!entries || entries.length === 0) {
				skipped += 1;
				continue;
			}
			const base = shotFilename(shot).replace(/\.shot\.json$/, '');
			files[nextFreeName(`${base}.jsonl`, taken)] = strToU8(captureJsonl(entries));
		}
		const included = Object.keys(files).length;
		if (included === 0) {
			toast.info(
				`No replayable captures found — ${skipped} shot${
					skipped === 1 ? '' : 's'
				} have no raw bytes. Use the Export menu's "Community v2" option for those.`
			);
			return;
		}
		const zipped = await writeZip(files);
		const blob = new Blob([new Uint8Array(zipped)], { type: 'application/zip' });
		downloadBlob(`crema-history-${filenameStamp()}.zip`, blob);
		toast.success(
			`Exported ${included} replayable shot${included === 1 ? '' : 's'}` +
				(skipped > 0
					? `; skipped ${skipped} without raw bytes (imported or pre-recorder).`
					: '.')
		);
	}

	let importOpen = $state(false);

	async function runImport(files: File[]): Promise<void> {
		const app = appCtx().app;
		if (!app || files.length === 0) return;
		importing = true;
		importBanner = null;
		let imported = 0;
		let dropped = 0;
		const errors: string[] = [];
		for (const file of files) {
			const { record, imported: count, dropped: cut, error } = await app.importShotFile(file);
			if (record) {
				imported += count;
				dropped += cut;
			} else if (error) {
				errors.push(error);
			}
		}
		importing = false;
		if (imported > 0 && errors.length === 0) {
			importBanner = {
				kind: 'success',
				message: `Imported ${imported} shot${imported === 1 ? '' : 's'}.${historyDroppedNotice(dropped, store.capacity)}`
			};
		} else if (imported > 0) {
			importBanner = {
				kind: 'success',
				message: `Imported ${imported} of ${imported + errors.length}. ${errors[0]}${historyDroppedNotice(dropped, store.capacity)}`
			};
		} else {
			importBanner = {
				kind: 'error',
				message: errors[0] ?? 'No shots imported.'
			};
		}
	}

	// ── Visualizer upload state ──────────────────────────────────────────
	let syncConfig = $state(readSyncConfig());
	let uploadingAll = $state(false);
	/**
	 * Connection gate (Option 3, T-16). `TokenVault.getTokens !== null`, read
	 * through the runtime into a `$state` — the old `isConnected()` was likewise
	 * a non-reactive read evaluated at mount + on each sync-state refresh.
	 */
	let connected = $state(false);
	/** Reactive count of queued shot ops — drives the pip + Upload-all label. */
	let pendingShotIds = $state<Set<string>>(
		new Set(readQueue().entries.filter((q) => q.entity === 'shot').map((q) => q.id))
	);
	async function refreshConnected(): Promise<void> {
		connected = (await appCtx().services?.tokens.isConnected()) ?? false;
	}
	// SV1: a sign-in / sign-out from any surface propagates here (the
	// subscription's first emission also seeds the current state).
	$effect(() => appCtx().services?.tokens.onConnectionChange((c) => (connected = c)));
	function refreshSyncState(): void {
		syncConfig = readSyncConfig();
		pendingShotIds = new Set(
			readQueue().entries.filter((q) => q.entity === 'shot').map((q) => q.id)
		);
		void refreshConnected();
	}
	onMount(() => {
		void refreshConnected();
		// Deep links: `?bean=<id>` scopes the list to one bag (the bean
		// drawer's "See all N shots"), `?shot=<id>` pre-selects a shot
		// (the Brew dial-in card's tap-through). Read once on mount —
		// filters stay plain page state afterwards.
		const url = new URL(window.location.href);
		const beanParam = url.searchParams.get('bean');
		if (beanParam) filterBean = beanParam;
		const shotParam = url.searchParams.get('shot');
		if (shotParam) {
			// An explicit selection: it wins over a filter remembered from the
			// last visit until the user changes a filter (see selectedShot).
			selectedId = shotParam;
			pin = { id: shotParam, scope: filterScope };
			void revealWhenListed(shotParam);
		}
	});
	/**
	 * Bring a row picked from elsewhere (a deep link, a just-saved brew) into
	 * the wide list's view, once the rows are in and the list's remembered
	 * place is back: the list draws only the rows near its viewport, and this
	 * one can be far down. A phone opens its detail screen instead, and focus
	 * return scrolls it in on Back.
	 */
	async function revealWhenListed(id: string): Promise<void> {
		await store.ready.catch(() => {});
		await tick();
		await listMemory.settled();
		// Through the index, the row's place is a query: wait for it (W2).
		if (indexList) await indexList.indexOf(id);
		await tick();
		if (!phoneLayout.current) shotList?.reveal(id);
	}
	/**
	 * Pip for the per-row indicator, across every enabled destination: on
	 * all of them → uploaded; on some → partial; queued → pending; none
	 * enabled → local. The title spells out which is which.
	 */
	function pipFor(shot: AnyShot): { pip: 'uploaded' | 'partial' | 'pending' | 'local'; title: string } {
		// Brew Log rows are local-only (issue #10): no destination, no pip state.
		if (isBrewLog(shot)) return { pip: 'local', title: 'Brew Log — stays on this device' };
		// A replay is recorded, never uploaded (core `upload_refused_shot`, #488 batch 6).
		if (shot.replay) return { pip: 'local', title: 'Replay — never uploaded' };
		const enabled = uploadTargetsFor(shot).filter((t) => t.enabled);
		if (pendingShotIds.has(shot.id)) return { pip: 'pending', title: 'Upload pending — will retry' };
		if (enabled.length === 0) {
			return {
				pip: 'local',
				title: shot.visualizerId || shot.decentId ? 'Uploaded earlier — no destination enabled now' : 'Local only'
			};
		}
		const on = enabled.filter((t) => t.uploaded).map((t) => t.name);
		const off = enabled.filter((t) => !t.uploaded).map((t) => t.name);
		const title = [on.length ? `On ${on.join(' + ')}` : '', off.length ? `not on ${off.join(' + ')}` : '']
			.filter(Boolean)
			.join(' · ');
		return { pip: off.length === 0 ? 'uploaded' : 'partial', title: title || 'Local only' };
	}
	/** Are we connected + push-enabled? Gates the "Upload all" button. */
	// The core's `can_push_shots` (#628): signed in, the shots direction pushes, uploads not held.
	const canPushShots = $derived(canPushShotsNow(connected, syncConfig));

	/**
	 * Best-effort: mirror a History-panel edit (rating / notes / privacy /
	 * tags / bean / grinder) onto the shot's already-uploaded Visualizer
	 * copy. Gated like every push (connected + shots direction pushes) and
	 * a no-op for never-uploaded shots; success and failure both land in
	 * the sync activity log.
	 */
	function syncEditToVisualizer(id: string): void {
		if (!canPushShots) return;
		const shot = store.get(id);
		if (!shot?.visualizerId || shot.deletedAt != null) return;
		const api = appCtx().services;
		if (!api) return;
		const name = shot.profileName ?? 'Shot';
		void api.shots
			.patchEdited(store, id)
			.then(() =>
				appendSyncLog({ direction: 'push', entity: 'shot', id, name, at: Date.now() })
			)
			.catch((e) =>
				appendSyncLog({
					direction: 'push',
					entity: 'shot',
					id,
					name,
					at: Date.now(),
					error: e instanceof Error ? e.message : String(e)
				})
			);
	}
	/**
	 * Manual per-shot upload / re-upload — the detail pane's "Upload to
	 * Visualizer" action (issue #44 follow-up). The facade uploads, binds
	 * the returned id, writes the sync log and reports to the shot's toast
	 * batch itself. A missing runtime or an unexpected rejection is reported
	 * as a failure here, so the batch never waits out its timeout.
	 */
	async function uploadShotToVisualizer(id: string): Promise<void> {
		const api = appCtx().services;
		if (!api) {
			reportUploadOutcome(id, 'Visualizer', { kind: 'failed', message: 'Visualizer is not ready yet' });
			return;
		}
		try {
			await api.shots.uploadOne(id);
		} catch (e) {
			console.warn('[Crema] Visualizer upload threw:', e);
			reportUploadOutcome(id, 'Visualizer', {
				kind: 'failed',
				message: e instanceof Error ? e.message : String(e)
			});
		}
	}
	let decentAccount = $state(readDecentAccount());
	onMount(() => onDecentAccountChange((next) => (decentAccount = next)));
	const decentLinked = $derived(isDecentLinked(decentAccount) && !decentAccount.needsReauth);

	/**
	 * The cloud destinations for a shot — one row per service the user can
	 * enable in Settings → Sharing, with whether it is on and whether this
	 * shot is already there. The detail folds these into a single Upload
	 * menu entry (`uploadMenuEntry`) plus a Share / View row per holder.
	 */
	function uploadTargetsFor(shot: AnyShot): UploadTarget[] {
		return shotUploadTargets(shot, { visualizer: canPushShots, decent: decentLinked });
	}
	/** Push one shot to the chosen destinations (the menu picked them) — one toast for all. */
	function uploadShotTo(id: string, targets: UploadTarget[]): void {
		registerUploadBatch(
			id,
			targets.map((t) => t.name),
			{ manual: true }
		);
		for (const t of targets) {
			if (t.id === 'visualizer') void uploadShotToVisualizer(id);
			// Never rejects: an unexpected throw is reported to the batch as a failure.
			else if (t.id === 'decent') void uploadAndReportDecent(id, { manual: true, replace: !!store.get(id)?.decentId });
		}
	}
	// ── Brew Log dialog state (issue #10) ────────────────────────────────
	let logBrewOpen = $state(false);
	let logBrewPrefill = $state<LogBrewPrefill | undefined>(undefined);
	/** Log brew: the form, blank. */
	function openLogBrew(): void {
		logBrewPrefill = undefined;
		logBrewOpen = true;
	}
	/** "Log again" — re-open the form seeded from a prior brew, dated now. */
	function logAgain(shot: AnyShot): void {
		logBrewPrefill = {
			method: methodOf(shot) ?? 'espresso',
			// No bag on the prior brew → the form opens on the active bag.
			beanId: shot.bean?.beanId ?? undefined,
			dose: shot.metadata.dose ?? null,
			waterG: shot.metadata.waterG ?? null,
			yieldOut: shot.metadata.yieldOut ?? null,
			grinderSetting: shot.metadata.grinderSetting ?? null,
			tempC: shot.brewTempTarget ?? null,
			durationMs: shot.record.duration > 0 ? shot.record.duration : null
		};
		logBrewOpen = true;
	}

	/** Push the whole backlog to every enabled destination. */
	async function uploadMissing(): Promise<void> {
		if (uploadingAll || missingTotal === 0) return;
		const api = appCtx().services;
		uploadingAll = true;
		try {
			if (canPushShots && api) {
				// `shots.uploadUnsynced` reproduces the old per-shot loop: upload +
				// bind + sync-log each unsynced shot, routing recoverable failures to
				// the retry queue; then drain whatever it enqueued. Single-flight, so a
				// Settings catch-up already running is joined, not repeated.
				const result = await api.shots.uploadUnsynced(store);
				await api.queue.drain();
				const notice = describeUnsyncedStop(result);
				if (notice) toast[notice.kind](notice.message);
			}
			if (decentUnsentIds.size > 0) {
				// Shares one drain lock with the Settings catch-up.
				const notice = describeDecentDrain(await uploadUnsentDecentShots());
				if (notice) toast[notice.kind](notice.message);
			}
		} catch (err) {
			toast.error(`Upload failed: ${err instanceof Error ? err.message : String(err)}`);
		} finally {
			refreshSyncState();
			uploadingAll = false;
		}
	}

	// ── The detail's edits ───────────────────────────────────────────────
	// By the id `ShotDetail` was rendered for, never `selected`. A shot deleted
	// under the screen (a background sync) is a tombstone by then: its Save is
	// dropped.
	/**
	 * Shot detail's one Save (X43): every pending field at once, as one row
	 * write, one bag settle, one set of Visualizer marks, one Visualizer sync
	 * and one Decent re-send (`saveShotEdits`). A Save that changes nothing
	 * writes and sends nothing. One over a field changed in another tab since
	 * the draft began (`base`) writes nothing and says so (PR #1014 review 6).
	 */
	function saveEdits(id: string, draft: ShotEditDraft, base: AnyShot): ShotSaveOutcome {
		const outcome = saveShotDraft(
			id,
			draft,
			base,
			{ history: store, beans: beanLibrary },
			{
				mark: (marks) => {
					if (store.get(id)?.visualizerId) markShotEdits(id, marks);
				},
				visualizer: () => syncEditToVisualizer(id),
				decent: () => scheduleDecentReplaceAfterEdit(id),
				bagEmptied: (beanId) => void promptBagEmpty(beanId)
			}
		);
		if (outcome.kind === 'conflict' || outcome.kind === 'refused') toast.error(outcome.message);
		// A new date can move the brew out of the range: its detail stays open
		// until a filter changes, the same way a just-saved brew's does.
		if (outcome.kind === 'saved' && outcome.changed.has('facts') && draft.completedAt !== undefined) {
			selectedId = id;
			pin = { id, scope: filterScope };
		}
		return outcome;
	}
	function deleteById(id: string, opts: { remote: boolean }): void {
		const shot = liveShot(store.get(id));
		if (shot) void handleDelete(shot, opts);
	}
	function logAgainById(id: string): void {
		const shot = liveShot(store.get(id));
		if (shot) logAgain(shot);
	}

	/**
	 * Delete a shot. `remote: false` removes it from the local history only
	 * (a synced shot is tombstoned so it never re-pulls; an unsynced one is
	 * hard-removed). `remote: true` additionally enqueues a Visualizer DELETE
	 * and drains it now, so the uploaded copy is removed too.
	 */
	async function handleDelete(shot: AnyShot, opts: { remote: boolean }): Promise<void> {
		const name = shot.profileName ?? (methodOf(shot) ? methodLabel(methodOf(shot), shot.brewMethodLabel) : 'Shot');
		const text = deleteShotText(
			{ name, when: shot.completedAt ? shotWhen(shot.completedAt) : null, pinned: shot.pinned === true },
			opts.remote
		);
		if (!(await confirmAction({ type: 'deleteShot' }, text))) return;
		const visualizerId = shot.visualizerId ?? null;
		const wasSelected = selected?.id === shot.id;
		const onDetailScreen = phoneDetail && phoneShot === shot.id;
		store.delete(shot.id, { deleteRemote: opts.remote });
		if (onDetailScreen) leaveShot();
		const api = appCtx().services;
		if (opts.remote && visualizerId && api) {
			try {
				await api.queue.enqueue({ entity: 'shot', id: shot.id, op: 'delete', visualizerId });
				await api.queue.drain();
			} catch (e) {
				console.error('[history] Visualizer delete failed', e);
			}
		}
		// Drop the selection so the detail pane falls back to the next shot.
		if (wasSelected) selectedId = null;
		refreshSyncState();
	}

	// ── Sort state ───────────────────────────────────────────────────────
	let sortField = $state<SortField>('completedAt');
	let sortDir = $state<SortDir>('desc');
	/**
	 * Picking a NEW field reapplies that field's default direction so e.g.
	 * "Bean" defaults to A→Z instead of inheriting the previous field's
	 * descending preference. Flipping direction on the same field threads
	 * through.
	 */
	function onSortChange(next: { field: string; direction: SortDir }): void {
		const previousField = sortField;
		sortField = next.field as SortField;
		sortDir = next.field !== previousField ? (DEFAULT_DIR[sortField] ?? next.direction) : next.direction;
	}
	/** The core's six sort keys, labels and icons (#641), as Android draws them. */
	const sortOptions: { field: SortField; label: string; icon: string }[] = sortKeys(ListKind.Shots).keys.flatMap(
		(k) => {
			const field = fieldOfSortKey(k.key);
			return field ? [{ field, label: k.label, icon: k.icon }] : [];
		}
	);
	/**
	 * Default direction per field so a fresh pick lands on the obvious
	 * choice — newest-first for date, highest-first for rating, a-z for
	 * the strings — instead of inheriting the previous field's direction.
	 */
	const DEFAULT_DIR: Record<SortField, SortDir> = {
		completedAt: 'desc',
		rating: 'desc',
		profileName: 'asc',
		beanName: 'asc',
		yield: 'desc',
		time: 'desc'
	};

	// ── Filter / search state ────────────────────────────────────────────
	/** The search query. */
	let q = $state('');
	/** The active profile filter — `all` or a profile name. */
	let filterProfile = $state('all');
	/** Only pinned shots (#311). */
	let pinnedOnly = $state(false);
	/** All · Shots · Recipes (recipes-unified §4.6, Q5), on the recipe boot. */
	let chip = $state<HistoryChip>('all');
	const CHIPS: { id: HistoryChip; label: string }[] = [
		{ id: 'all', label: 'All' },
		{ id: 'shots', label: 'Shots' },
		{ id: 'recipes', label: 'Recipes' }
	];

	// ── Save as recipe (recipes-unified §6.1, R11) ──────────────────────
	let saveFrom = $state<{ source: SaveSource; from: string } | null>(null);
	/** A recipe made from one part, open unsaved in the editor. */
	let saveEditing = $state<RecipeDocJson | null>(null);
	/** The recipe opened from the Recipe section's Edit (§4.6). */
	let recipeEditing = $state.raw<RecipeDocJson | null>(null);
	/**
	 * Save row `id` as a recipe: the Includes sheet for a shot, or a hand brew
	 * with its marks. With one part only (a lone shot) there is nothing to
	 * choose, so the recipe opens in the editor straight away (as Android).
	 * A run whose recipe was deleted saves the copy the run kept (§4.6).
	 */
	async function saveAsRecipeById(id: string): Promise<void> {
		const shot = await store.loadShot(id);
		if (!shot) return;
		const brew = methodOf(shot) != null;
		const time = shotTime(shot.completedAt);
		let source: SaveSource = brew ? { kind: 'handBrew', shot } : { kind: 'shot', shot };
		const run = shot.run ? await store.loadRun(shot.run.runId) : null;
		if (run && recipes.isGone(run.recipeId)) {
			try {
				saveAsRecipePlan({ kind: 'run', run });
				source = { kind: 'run', run };
			} catch {
				// A copy this build can't read: the row itself still saves.
			}
		}
		try {
			const plan = saveAsRecipePlan(source);
			if (plan.rows.length === 1) {
				saveEditing = recipeFromPlan(plan, [true], mintRecipeId(), Date.now());
				return;
			}
		} catch {
			// The sheet says why it can't.
		}
		saveFrom = { source, from: brew ? `the brew at ${time}` : `the shot at ${time}` };
	}

	// ── Update … from this (recipes-unified §4.6, #863) ─────────────────
	const recipes = getRecipeStore();
	/** The selected row's run, once read. */
	let runOfRow = $state.raw<{ runId: string; run: RunRecordJson | null } | null>(null);
	let updateFrom = $state.raw<{ rowId: string; run: RunRecordJson; shots: unknown[]; from: string } | null>(null);

	async function openUpdate(row: Row): Promise<void> {
		if (!row.run) return;
		try {
			const run = await store.loadRun(row.run.runId);
			if (!run) throw new Error("This run's record couldn't be read");
			// A shot deleted since only leaves its own differences out.
			const shots = (await store.loadMany(runShotIds(run))).filter((s) => s.deletedAt == null);
			if (selected?.id !== row.id) return;
			updateFrom = {
				rowId: row.id,
				run,
				// The numbers, not the curves.
				shots: shots.map(({ id, yieldTarget, preinfuseTarget, metadata }) => ({ id, yieldTarget, preinfuseTarget, metadata })),
				from: shotTime(row.completedAt)
			};
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		}
	}
	/**
	 * The active bean filter — `all` or a bean id, matched against the
	 * shot's frozen bean-snapshot id. Single-select like the profile
	 * filter; deep-linkable via `?bean=<id>` so the bean drawer's
	 * "See all N shots" lands scoped to that bag.
	 */
	let filterBean = $state('all');
	/**
	 * The active brew-method filter — `all` or a normalized method
	 * (`espresso` covers machine shots + manual espresso logs). The
	 * facet group only renders once a second method exists in history,
	 * so espresso-only users never see it (issue #10).
	 */
	let filterMethod = $state('all');
	/**
	 * Tags the user has pinned on. AND semantics (a shot matches when
	 * every selected tag is in its `tags` array) — mirrors `/profiles`
	 * and `/beans`. An empty list means "no tag filter applied".
	 */
	let selectedTags = $state<string[]>([]);
	/** The active date-range filter, one of {@link HISTORY_RANGES}. */
	let range = $state<HistoryRange>('all');
	/** The selected shot's id. */
	let selectedId = $state<string | null>(null);
	/**
	 * Set when the selection was explicit (a `?shot=` deep link, a just-saved
	 * brew log) rather than browsed — see {@link selectedShot}.
	 */
	let pin = $state<SelectionPin | null>(null);

	// ── Keep this view across round trips (#123) ─────────────────────────
	// Search, filters, sort and the selected shot come back after leaving for
	// another page (Load on Brew, a bean's drawer, the sidebar) or a reload;
	// the deep links (`?bean=` / `?shot=`, read in onMount) still win. The
	// shot list keeps its scroll per filter — to the same shot even if rows
	// were added or deleted — and the page keeps its own scroll (the stacked
	// narrow layout puts the detail below the list).
	{
		const saved = recallView<{
			sortField: SortField;
			sortDir: SortDir;
			q: string;
			filterProfile: string;
			filterBean: string;
			filterMethod: string;
			selectedTags: string[];
			range: HistoryRange;
			selectedId: string | null;
			pinnedOnly?: boolean;
		}>('history', {
			sortField: 'completedAt',
			sortDir: 'desc',
			q: '',
			filterProfile: 'all',
			filterBean: 'all',
			filterMethod: 'all',
			selectedTags: [],
			range: 'all',
			selectedId: null
		});
		sortField = saved.sortField;
		sortDir = saved.sortDir;
		q = saved.q;
		filterProfile = saved.filterProfile;
		filterBean = saved.filterBean;
		filterMethod = saved.filterMethod;
		selectedTags = saved.selectedTags;
		range = saved.range;
		selectedId = saved.selectedId;
		pinnedOnly = saved.pinnedOnly === true;
	}
	persistView('history', () => ({
		sortField,
		sortDir,
		q,
		filterProfile,
		filterBean,
		filterMethod,
		selectedTags,
		range,
		selectedId,
		pinnedOnly
	}));
	/** The shot list's scroller (`.hi-list`), bound once the list renders. */
	let listEl = $state<HTMLElement>();
	/** The page itself: the scroller at phone width, where the list has none. */
	let pageEl = $state<HTMLElement>();
	/** The windowed list: scroll memory and focus return reach rows it hasn't rendered through it. */
	let shotList = $state<ReturnType<typeof VirtualShotList<ListItem>>>();
	const listMemory = useScrollMemory({
		// A phone detail is a view of its own, so it opens at its top and the
		// list comes back to its place.
		key: () =>
			phoneDetail
				? `history/detail|${phoneShot}`
				: `history/list|${filterProfile}|${filterBean}|${filterMethod}|${selectedTags.join(',')}|${range}|${pinnedOnly ? 'pinned' : ''}|${chip}|${sortField}-${sortDir}`,
		container: () => (phoneLayout.current ? pageEl : listEl),
		scrollToKey: (key) => (phoneDetail ? null : (shotList?.scrollTopForKey(key) ?? null))
	});
	// The page's own place on a wide layout: `.hi-page` scrolls itself now (its
	// header is sticky), not the window (PR #1014 review 15). On a phone the
	// memory above has it.
	useScrollMemory({
		key: () => 'history/page',
		pixelOnly: true,
		container: () => historyPageScroller(phoneLayout.current, pageEl)
	});

	/**
	 * The current minute, ticking by itself so a range and the day headings stay
	 * right on a page left open past midnight (Android `rememberMinuteBucket`).
	 */
	let nowBucket = $state(minuteBucket(Date.now()));
	$effect(() => {
		let timer: ReturnType<typeof setTimeout>;
		const tick = (): void => {
			const now = Date.now();
			nowBucket = minuteBucket(now);
			timer = setTimeout(tick, msToNextMinute(now));
		};
		tick();
		return () => clearTimeout(timer);
	});

	// The page's derivations are keyed on versions, not on the rows (#310 P5w,
	// SPEC decision 5): a star tap reruns no filter and rebuilds no facet. The
	// rows they hold are as of the last change to the set, the order or a
	// facet field; whatever shows a row reads the current one by id.
	const model = new HistoryListModel({
		// Not loaded is not empty (#310): nothing here reads the rows until they're in.
		// The in-memory list: `index_fallback`'s, and the derivations the index
		// doesn't answer yet (#310 W2, W3), over P3w's rows.
		// While the store can't be used, the shots that wait for it (#1343).
		rows: () => (store.loaded ? p3RowsOf(store).live : store.waitingRows),
		get: (id) => (store.loaded || store.waitingRows.length > 0 ? store.get(id) : undefined),
		query: () => q,
		filters: () => ({
			cutoff: rangeCutoff(range, nowBucket),
			profile: filterProfile,
			pinnedOnly,
			chip,
			bean: filterBean,
			method: filterMethod,
			tags: selectedTags,
			sortField,
			sortDir
		}),
		tagsOf: (s) => effectiveShotTags(s),
		liveCoffee: (beanId) => liveCoffee(beanId),
		// The search reads them as the index does (#644).
		live: () => live,
		// Reading the index, the list, facets and stats come from it (#310 W2).
		active: () => indexList === null
	});
	/** Every recorded shot, newest first, as of the last list change. */
	const shots = $derived(model.shots);
	/** The current copy of a row the derivations hold: a rating or note may have moved since. */
	function current(row: Row): Row {
		return (store.loaded || store.waitingRows.length > 0 ? store.get(row.id) : undefined) ?? row;
	}

	// ── The stage-1 index (#310 W2, SPEC §3, §7) ──────────────────────────
	// History's list, search, stats, facets, day groups, scroll memory and
	// `?shot=` read `history-index.db` through a window, while the store's rows
	// stay in memory for everything else. While the index can't answer (its
	// owner is behind, frozen or another build: `index_fallback`, S2) or the
	// store isn't on `crema-history`, the in-memory path serves, as before.
	const db = historyDb();
	let dbStatus = $state.raw<ClientStatus | null>(db?.status ?? null);
	$effect(() => db?.onStatus((st) => (dbStatus = st)));
	/** The live libraries the index's queries read, from the bean store and the custom methods. */
	const live = $derived(
		historyLive({
			beans: beanLibrary.beans,
			roaster: (id) => beanLibrary.getRoaster(id),
			methods: getCustomMethodStore().everything
		})
	);
	const liveKey = $derived(JSON.stringify(live));
	/** The live libraries as the index last took them. */
	let liveSent = $state<string | null>(null);
	$effect(() => {
		const key = liveKey;
		if (!db || dbStatus?.health !== 'ok') return;
		void db.live(JSON.parse(key)).then(
			() => (liveSent = key),
			() => {}
		);
	});
	const indexCan = $derived(
		!!db && dbStatus?.health === 'ok' && store.loaded && store.health === 'ok' && liveSent !== null
	);
	/** The query, as text, so the window is made again only when it changes. */
	const indexQueryKey = $derived(
		JSON.stringify(
			historyQuery({
				text: model.query,
				cutoff: rangeCutoff(range, nowBucket),
				profile: filterProfile,
				pinnedOnly,
				chip,
				bean: filterBean,
				method: filterMethod,
				tags: selectedTags,
				sortField,
				sortDir
			})
		)
	);
	/** Day headings at phone width under the date sort, and their edges. */
	const headings = $derived(phoneLayout.current && sortField === 'completedAt');
	const edgesKey = $derived(headings ? dayEdges(new Date(nowBucket)).join(',') : '');
	/** The dev oracle (dev and tests only): each index answer against the core's reference rules. */
	let oracle = $state.raw<DevOracle<Row> | null>(null);
	if (ORACLE_ON && db) {
		void loadReference().then((fns) => {
			if (!fns) return;
			oracle = new DevOracle<Row>(fns, {
				rows: () => p3RowsOf(store).raw,
				idOf: (r) => r.id,
				completedAtOf: (r) => r.completedAt,
				live: () => live,
				inStep: () => store.inStep,
				read: (name, arg) => db.read(name, arg),
				throttleMs: import.meta.env.MODE === 'test' ? 0 : 1_000
			});
		});
	}
	let indexWindow = $state.raw<IndexList | null>(null);
	$effect(() => {
		if (!indexCan || !db) {
			indexWindow = null;
			return;
		}
		const q = JSON.parse(indexQueryKey);
		const edges = edgesKey ? edgesKey.split(',').map(Number) : null;
		const list = untrack(
			() =>
				new IndexList({
					query: q,
					reads: db,
					headings: edges !== null,
					edges,
					current,
					onAnswer: (a) => oracle?.check(a)
				})
		);
		indexWindow = list;
		return () => list.destroy();
	});
	/** The window, while it answers: null is the in-memory path. */
	const indexList = $derived(indexWindow && !indexWindow.window.failed ? indexWindow : null);
	/** The rows the list shows: the index's count, or the in-memory list's length. */
	const listCount = $derived(indexList ? indexList.count : model.filtered.length);
	/** A search under 3 characters does nothing, on the index and in memory alike (owner question 3, #644). */
	const searchTooShort = $derived(q.trim() !== '' && !maySearch(q));

	/**
	 * Shots a Decent catch-up would actually send — `unsentDecentShots`
	 * applies the same eligibility as the push (≥ 5 s, not refused before,
	 * not pulled from Visualizer, a serial known: stamped on the shot, else
	 * a connected DE1), so the count never promises an upload that would be
	 * skipped.
	 */
	const decentUnsentIds = $derived(
		decentLinked
			? new Set(
					unsentDecentShots(shots, {
						hasLiveMachine: liveMachineIdentity() !== null,
						rejectedShotIds: decentAccount.rejectedShotIds
					}).map((s) => s.id)
				)
			: new Set<string>()
	);
	const visualizerBacklogIds = $derived.by(() => {
		// The legacy backend's series load moves the backlog without moving a
		// row; it is capped at 300, so it reads the store directly.
		if (store.health === 'legacy') return new Set(store.visualizerBacklog.map((s) => s.id));
		void model.versions.list;
		return untrack(() => new Set(store.visualizerBacklog.map((s) => s.id)));
	});
	/** The catch-up backlog: shots missing from at least one ENABLED destination, per destination. */
	const missingByDestination = $derived.by(() => {
		const out: { name: string; count: number }[] = [];
		if (canPushShots) {
			const n = visualizerBacklogIds.size;
			if (n > 0) out.push({ name: 'Visualizer', count: n });
		}
		if (decentUnsentIds.size > 0) out.push({ name: 'Decent', count: decentUnsentIds.size });
		return out;
	});
	const missingTotal = $derived(
		shots.filter(
			(s) => (canPushShots && visualizerBacklogIds.has(s.id)) || decentUnsentIds.has(s.id)
		).length
	);
	const missingTitle = $derived(
		missingByDestination.map((d) => `${d.count} not on ${d.name}`).join(' · ')
	);

	/** Names already used for the shot editor's barista / drinker suggestions. */
	const baristaSuggestions = $derived(recentNames(shots, 'barista'));
	const drinkerSuggestions = $derived(recentNames(shots, 'drinker'));

	/** The index's facets beside the query (each over it minus its own dimension, SPEC §7). */
	const facets = $derived(indexList?.window.facets ?? null);
	const profilesInUse = $derived(facets ? facets.profiles.map(([name]) => name) : model.profilesInUse);
	const profileCounts = $derived(facets ? new Map(facets.profiles) : model.profileCounts);
	/** Distinct brew methods, counted, for the Method facet group: rendered only when 2+ exist. */
	const methodsInUse = $derived(
		facets
			? facets.methods.map(([id, count]) => ({ id, count, label: methodLabel(id) }))
			: model.methodsInUse
	);

	/**
	 * A library bag's live name and roaster for {@link shotCoffee}. A roaster
	 * merged into another (`canonicalRoasterId`) answers with the one it was
	 * merged into, so both rows' bags count as one coffee.
	 */
	function liveCoffee(beanId: string): { name: string; roaster: string | null } | null {
		const bean = beanLibrary.getBean(beanId);
		if (!bean) return null;
		let roaster = bean.roasterId ? beanLibrary.getRoaster(bean.roasterId) : null;
		if (roaster?.canonicalRoasterId) roaster = beanLibrary.getRoaster(roaster.canonicalRoasterId) ?? roaster;
		return { name: bean.name, roaster: roaster?.name ?? null };
	}

	/** Distinct coffees, counted, for the bean filter pills (see `HistoryListModel.beansInUse`). */
	const beansInUse = $derived.by(() => {
		if (!facets) return model.beansInUse;
		const names = new Map<string, number>();
		for (const c of facets.coffees) {
			const n = (c.name ?? '').toLowerCase();
			names.set(n, (names.get(n) ?? 0) + 1);
		}
		return facets.coffees
			.map((c) => {
				const name = c.name ?? 'Unnamed bag';
				return {
					id: `${COFFEE_PREFIX}${c.coffeeKey}`,
					label: (names.get(name.toLowerCase()) ?? 0) > 1 && c.roaster ? `${name} · ${c.roaster}` : name,
					title: [c.roaster, c.bags > 1 ? `${c.bags} bags` : null].filter(Boolean).join(' · ') || undefined,
					count: c.count
				};
			})
			.sort((a, b) => b.count - a.count || a.label.localeCompare(b.label));
	});

	/**
	 * The single bag the filter is scoped to — set by the bean drawer's
	 * "See all N shots" deep link (`?bean=<id>`) — or `null` when the filter
	 * is off or names a whole coffee. Rendered as a "This bag" pill ahead of
	 * the coffees; tapping its coffee's pill widens to every bag.
	 */
	const scopedBag = $derived.by(() => {
		if (filterBean === 'all' || filterBean.startsWith(COFFEE_FILTER_PREFIX)) return null;
		const sample = shots.find((s) => s.bean?.beanId === filterBean);
		const label = beanLibrary.getBean(filterBean)?.name.trim() || sample?.bean?.name?.trim() || 'Unnamed bag';
		return { id: filterBean, label, count: shots.filter((s) => s.bean?.beanId === filterBean).length };
	});

	/** Distinct tags, counted, for the tag pills; read through `effectiveShotTags`. */
	const tagFacets = $derived(facets ? facets.tags.map(([tag, count]) => ({ tag, count })) : model.tagFacets);

	/**
	 * Pill list for the filter rail — wired through the shared
	 * `FilterPills` component. Two id-prefixed groups: `p:` (profile,
	 * single-select) and `t:` (custom tag, multi-select AND). The
	 * dispatcher routes by prefix; same shape as `/beans`.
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
	/** History's profile pills and "More…", split by the core (X10, #643). */
	const profileSplit = $derived(splitFilterPills(profilesInUse, filterProfile === 'all' ? null : filterProfile));
	/** The wide layout's "More…" shows the rest inline. */
	let profilesExpanded = $state(false);
	/** The phone's "More…" dropdown: the profiles past the pills. */
	const moreProfileOptions = $derived([
		{ id: '', label: 'More…' },
		...profileSplit.more.map((name) => ({ id: name, label: `${name} · ${profileCounts.get(name) ?? 0}` }))
	]);

	/** Every row the chip keeps: All's count, so it agrees with the stats. */
	const chipTotal = $derived(chip === 'all' ? shots.length : shots.filter((s) => passesChip(s, chip)).length);
	/** Whether a filter other than the chip is on. */
	const otherFilters = $derived(
		q.trim() !== '' || filterProfile !== 'all' || pinnedOnly || filterBean !== 'all' || filterMethod !== 'all' || selectedTags.length > 0 || range !== 'all'
	);
	/** The empty list's words: the chip's own when it is the only filter. */
	const emptyText = $derived(
		otherFilters || chip === 'all' ? 'No shots match.' : chip === 'recipes' ? 'No brews from a recipe yet.' : 'No shots yet.'
	);

	const filterPills = $derived.by(() => {
		const items: FilterPillItem[] = [
			{
				id: 'p:all',
				label: 'All',
				count: chipTotal,
				selected: filterProfile === 'all'
			}
		];
		// Pinned shots, once there are any (or while the filter is on).
		const pinnedCount = facets ? facets.pinned : model.pinnedCount;
		if (pinnedCount > 0 || pinnedOnly) {
			items.push({
				id: 'pin:',
				label: 'Pinned',
				count: pinnedCount,
				selected: pinnedOnly,
				title: 'Only pinned shots'
			});
		}
		// The six most used, the selected one, then "More…" (X10, #643).
		for (const name of profileSplit.pills) {
			items.push({
				id: `p:${name}`,
				label: name,
				count: profileCounts.get(name) ?? 0,
				selected: filterProfile === name
			});
		}
		if (profileSplit.more.length > 0) {
			if (profilesExpanded) {
				for (const name of profileSplit.more) {
					items.push({ id: `p:${name}`, label: name, count: profileCounts.get(name) ?? 0, selected: false });
				}
			}
			items.push({
				id: 'more:',
				label: profilesExpanded ? 'Fewer' : `More… ${profileSplit.more.length}`,
				title: profilesExpanded ? 'Show the six most used profiles' : 'Show every profile'
			});
		}
		if (methodsInUse.length > 1) {
			items.push({ id: '__divmethods', divider: true });
			items.push({ id: '__methods', groupLabel: 'Method' });
			for (const m of methodsInUse) {
				items.push({
					id: `m:${m.id}`,
					label: m.label,
					count: m.count,
					selected: filterMethod === m.id
				});
			}
		}
		if (beansInUse.length > 0 || scopedBag) {
			items.push({ id: '__divbeans', divider: true });
			items.push({ id: '__beans', groupLabel: 'Beans' });
			if (scopedBag) {
				items.push({
					id: `b:${scopedBag.id}`,
					label: `This bag · ${scopedBag.label}`,
					count: scopedBag.count,
					selected: true,
					title: 'Only this bag. Tap its coffee to see every bag.'
				});
			}
			for (const b of beansInUse) {
				items.push({
					id: `b:${b.id}`,
					label: b.label,
					count: b.count,
					selected: filterBean === b.id,
					title: b.title
				});
			}
		}
		if (tagFacets.length > 0) {
			items.push({ id: '__divtags', divider: true });
			items.push({ id: '__tags', groupLabel: 'Tags' });
			for (const t of tagFacets) {
				items.push({
					id: `t:${t.tag}`,
					label: t.tag,
					count: t.count,
					selected: selectedTags.includes(t.tag),
					custom: true
				});
			}
		}
		return items;
	});

	function onFilterPillClick(id: string): void {
		if (id === 'more:') {
			profilesExpanded = !profilesExpanded;
		} else if (id === 'pin:') {
			pinnedOnly = !pinnedOnly;
		} else if (id.startsWith('p:')) {
			const v = id.slice(2);
			filterProfile = v === 'all' ? 'all' : v;
		} else if (id.startsWith('b:')) {
			// Single-select with re-click-to-clear, like the roast pills on /beans.
			const v = id.slice(2);
			filterBean = filterBean === v ? 'all' : v;
		} else if (id.startsWith('m:')) {
			const v = id.slice(2);
			filterMethod = filterMethod === v ? 'all' : v;
		} else if (id.startsWith('t:')) {
			const t = id.slice(2);
			selectedTags = selectedTags.includes(t)
				? selectedTags.filter((x) => x !== t)
				: [...selectedTags, t];
		}
	}

	/** The filtered shot list the in-memory path renders (never read while the index answers). */
	const filtered = $derived(indexList ? [] : model.filtered);

	/** The filter inputs as one key: an explicit selection holds while it is unchanged. */
	const filterScope = $derived(
		filterScopeKey({
			q,
			profile: filterProfile,
			bean: filterBean,
			method: filterMethod,
			tags: selectedTags,
			range
		})
	);
	/**
	 * The shot on the phone detail screen, named by the history entry or a
	 * `?shot=` deep link rather than the selection: an explicit pick, so an edit
	 * that takes the shot out of the filtered list doesn't swap the screen.
	 */
	const phoneShot = $derived(phoneShotId());
	/**
	 * The selected shot record — the picked one while the filtered list
	 * still shows it, an explicit pick until a filter changes, else the first
	 * filtered shot ({@link selectedShot}).
	 */
	const selectedRow = $derived.by(() => {
		const explicit = {
			pin: phoneShot ? { id: phoneShot, scope: filterScope } : pin,
			scope: filterScope,
			lookup: (id: string) => liveShot(store.get(id))
		};
		// A detail with unsaved edits keeps its shot (X43).
		const held = phoneShot ? undefined : hold.held((id) => liveShot(store.get(id)));
		if (held) return held;
		const id = phoneShot ?? selectedId;
		const list = indexList;
		if (!list) return selectedShot(filtered, id, explicit);
		// Through the index (W2): the pick while the list holds it, an explicit
		// pick while its filter stands, else the first row.
		if (id) {
			const at = list.locate(id);
			// Still being looked up: keep showing it rather than flash another.
			if (at === 'pending' || at !== null) {
				const row = liveShot(store.get(id));
				if (row) return row;
			}
			const p = explicit.pin;
			if (p && p.id === id && p.scope === filterScope) {
				const pinned = explicit.lookup(id);
				if (pinned) return pinned;
			}
		}
		return list.first ?? undefined;
	});
	/** {@link selectedRow} as it is now: the detail shows an edit at once. */
	const selected = $derived(selectedRow ? current(selectedRow) : undefined);
	/** Moves when anything in the history changed: the run is read again. */
	let historyChanges = $state(0);
	$effect(() => db?.onChange(() => historyChanges++));
	const selectedRunId = $derived(RECIPE_BOOT_ENABLED ? (selected?.run?.runId ?? null) : null);
	$effect(() => {
		const runId = selectedRunId;
		if (!runId) return;
		void historyChanges;
		let stale = false;
		void store.loadRun(runId).then((run) => {
			if (!stale) runOfRow = { runId, run };
		});
		return () => (stale = true);
	});
	/** The recipe the selected row can update: its run's, live and the person's own. */
	const updatable = $derived.by(() => {
		const run = runOfRow && runOfRow.runId === selectedRunId ? runOfRow.run : null;
		if (!run || isBuiltinRecipe(run.recipeId)) return null;
		const doc = recipes.doc(run.recipeId);
		return doc ? { name: String(doc.name || run.recipeName || 'recipe') } : null;
	});
	/** A guided brew from before recipes (§4.5): its stage marks, once read. */
	let legacyRow = $state.raw<StoredShot | null>(null);
	const legacyId = $derived(
		RECIPE_BOOT_ENABLED && selected && !selected.run && selected.recipeName?.trim() ? selected.id : null
	);
	$effect(() => {
		const id = legacyId;
		if (!id) return;
		let stale = false;
		void store
			.loadShot(id)
			.then((s) => {
				if (!stale && s) legacyRow = s;
			})
			.catch(() => undefined);
		return () => (stale = true);
	});
	/** The selected row's Recipe section (§4.6); null = it has none, or its run can't be read. */
	const runView = $derived.by(() => {
		if (legacyId) return legacyRow?.id === legacyId ? legacyRunSection(legacyRow, recipes.detailRows) : null;
		const run = runOfRow && runOfRow.runId === selectedRunId ? runOfRow.run : null;
		return run && runSection(run, (id) => liveShot(store.get(id)), recipes.detailRows);
	});
	/** "Not part of a recipe" (§4.3): the shot out of its run, with Undo. `said` is the core's line. */
	async function takeOutOfRecipe(shotId: string, runId: string, said: string): Promise<void> {
		// Under the Recipes chip its row goes: the shot stays open.
		if (selected?.id === shotId) {
			selectedId = shotId;
			pin = { id: shotId, scope: filterScope };
		}
		await editRun({ kind: 'detachFromRun', shotId }, 'Couldn’t take the shot out of its recipe', () => {
			toast.action(said, 'Undo', () => void editRun({ kind: 'reattachToRun', runId, shotId }, 'Couldn’t put the shot back in its recipe'));
		});
	}
	/** One run edit. A failed one changed nothing: it says why, or can be tried again. */
	async function editRun(edit: RunEdit, failed: string, done?: () => void): Promise<void> {
		try {
			await store.editRun(edit);
		} catch (e) {
			if (e instanceof HistoryDbError && e.code === 'refused') toast.error(`${failed}: ${e.message}`);
			else toast.action(`${failed}.`, 'Try again', () => void editRun(edit, failed, done));
			return;
		}
		done?.();
	}
	const recipeRun = $derived.by(() => {
		const view = runView;
		if (!view) return null;
		const rowId = selected?.id;
		const runId = selectedRunId;
		const said = view.parts.find((p) => p.shotId != null && p.shotId === rowId)?.takeOut;
		const recipeId = runOfRow && runOfRow.runId === selectedRunId ? runOfRow.run?.recipeId : undefined;
		return {
			view,
			shotTime: (id: string): string | null => {
				const s = liveShot(store.get(id));
				return s ? shotTime(s.completedAt) : null;
			},
			openShot: openRunShot,
			mayMakeAgain: (): boolean => view.makeAgain != null && mayBrewRecipe(view.makeAgain, { kind: 'makeAgain' }),
			// Only picks: Brew's foot arms and starts it (§3.4).
			makeAgain: (): void => {
				if (view.makeAgain && brewRecipe(view.makeAgain, { kind: 'makeAgain' })) void goto(resolve('/'));
			},
			edit:
				updatable && recipeId
					? { name: updatable.name, open: () => void (recipeEditing = recipes.doc(recipeId)) }
					: null,
			takeOut: rowId && runId && said ? () => void takeOutOfRecipe(rowId, runId, said) : null
		};
	});
	// Another row (or Back on a phone) closes the sheet: nothing was written.
	$effect(() => {
		if (updateFrom && selected?.id !== updateFrom.rowId) updateFrom = null;
	});
	/** Showing the detail screen: false when the entry's shot no longer exists. */
	const phoneDetail = $derived(phoneShot !== null && selected?.id === phoneShot);
	// Leaving the detail screen hands focus back to the row it opened from,
	// once the list is back in its place: scrolled in first if it isn't
	// rendered (a `?shot=` deep link to a row far down).
	$effect(() => {
		if (!phoneDetail) return;
		const id = phoneShot as string;
		return () => {
			void listMemory.settled().then(() => shotList?.focusKey(id));
		};
	});

	// ── Stats (issue 48) ──────────────────────────────────────────────────
	// Scoped to the FILTERED set (reflects the active filter/range, not all-time).
	// Six tiles matching the Android tablet: Shots, total Weight, Avg weight, then
	// the three averages (ratio / time / rating). The aggregation rules live in
	// the core (`de1_domain::history_stats`, review #41) so both shells produce
	// identical numbers; only unit conversion + formatting stay here.
	// After paint, debounced by 300 ms, over the current ratings.
	const stats = $derived(indexList ? indexList.window.stats : model.stats);
	/** Total dry coffee consumed across the filtered brews, unit-converted
	 * — the inventory number the Brew Log exists for (issue #10; replaces
	 * the beverage-weight tile). */
	const beansUsed = $derived(
		stats?.beansUsedG != null
			? convertWeight(stats.beansUsedG, settings.current.weightUnit)
			: null
	);
	/** Mean yield weight across the filtered shots ("Avg weight"). */
	const avgYield = $derived(
		stats?.avgWeightG != null
			? convertWeight(stats.avgWeightG, settings.current.weightUnit)
			: null
	);
	/**
	 * Mixed-method view: the weight / ratio / time averages are
	 * espresso-scoped (core rule) — the tiles carry an "esp" tag so the
	 * numbers aren't misread as spanning the pourovers too.
	 */
	const espScoped = $derived(stats?.mixedMethods ?? false);
	/** Rows are "shots" only while the view is purely espresso. */
	const rowNoun = $derived.by(() => {
		if (indexList) {
			// The method facet is over the query minus its own filter.
			if (filterMethod !== 'all') return filterMethod === 'espresso' ? 'shot' : 'brew';
			return (facets?.methods ?? []).some(([m, n]) => m !== 'espresso' && n > 0) ? 'brew' : 'shot';
		}
		const nonEsp = filtered.some((s) => {
			const m = methodOf(s);
			return m != null && m !== 'espresso';
		});
		return nonEsp ? 'brew' : 'shot';
	});
	/** Mean brew ratio (yield ÷ dose) over filtered shots that recorded both. */
	const avgRatio = $derived(stats?.avgRatio ?? null);
	/** Mean shot duration, seconds. */
	const avgTime = $derived(stats?.avgTimeS != null ? Math.round(stats.avgTimeS) : null);
	/** "28s" under 90 s (espresso), "3:05" beyond (filter brews). */
	function formatStatTime(secs: number): string {
		if (secs < 90) return `${secs}s`;
		const m = Math.floor(secs / 60);
		return `${m}:${String(secs % 60).padStart(2, '0')}`;
	}
	/** Mean star rating across rated filtered shots. */
	const avgRating = $derived(stats?.avgRating != null ? stats.avgRating.toFixed(1) : null);
	/** The six tiles as Android words them: value over label, `· esp` when scoped. */
	const phoneStats = $derived.by(() => {
		const scoped = (label: string): string => (espScoped ? `${label} · esp` : label);
		const weight = (m: { value: string | number; unit: string } | null): string =>
			m ? `${m.value}${m.unit}` : '—';
		return [
			{ label: rowNoun === 'brew' ? 'Brews' : 'Shots', value: listCount === null ? '—' : `${listCount}` },
			{ label: 'Beans used', value: weight(beansUsed) },
			{ label: scoped('Avg weight'), value: weight(avgYield) },
			{ label: scoped('Avg ratio'), value: avgRatio != null ? `1:${avgRatio.toFixed(1)}` : '—' },
			{ label: scoped('Avg time'), value: avgTime != null ? formatStatTime(avgTime) : '—' },
			{ label: 'Avg rating', value: avgRating != null ? `${avgRating}★` : '—' }
		];
	});

	/**
	 * The shot opened from elsewhere is in the detail, but the filters keep it
	 * out of the list (X6, #629): the list says so, with a Clear.
	 */
	const hiddenByFilters = $derived.by(() => {
		// A held shot (unsaved edits, X43) stays in the detail like an opened one.
		const p = hold.heldId ? { id: hold.heldId } : pin?.scope === filterScope ? pin : null;
		if (!p || selected?.id !== p.id) return false;
		// The chip alone is a view, not a filter to clear.
		if (!otherFilters) return false;
		if (indexList) return indexList.locate(p.id) === null;
		return !filtered.some((r) => r.id === p.id);
	});
	/** Every filter back to its default, so a hidden opened shot lists again. */
	function clearFilters(): void {
		q = '';
		filterProfile = 'all';
		pinnedOnly = false;
		filterBean = 'all';
		filterMethod = 'all';
		selectedTags = [];
		range = 'all';
		chip = 'all';
	}

	/** Select a shot. */
	function select(id: string): void {
		selectedId = id;
		pin = null;
	}

	/**
	 * The open detail's unsaved edits (X43): their shot stays selected while
	 * they wait, and a pick that would replace the detail asks first.
	 */
	const hold = new DetailHold(confirmDiscardChanges);
	/** The open shot's detail: the phone bar's Save calls into its draft. */
	let shotDetail = $state<ReturnType<typeof ShotDetail>>();
	const afterDiscard = (go: () => void): Promise<boolean> => hold.afterDiscard(go);

	/** Open another shot of the selected row's run, also when the filters hide it. */
	function openRunShot(id: string): void {
		void afterDiscard(() => {
			selectedId = id;
			pin = { id, scope: filterScope };
			openShot(id);
		});
	}

	/** Tap a row: select it and, at phone width, open its detail screen. */
	function showShot(id: string): void {
		const show = (): void => {
			select(id);
			openShot(id);
		};
		if (id === selected?.id) show();
		else void afterDiscard(show);
	}

	// ── Compare state ────────────────────────────────────────────────────
	/**
	 * Hard cap on the number of shots that may be overlaid at once. Beyond
	 * five the lines stop being distinguishable; this matches the colour
	 * palette in `CompareOverlay`.
	 */
	const COMPARE_MAX = 5;
	/** Whether the list is in compare-select mode. */
	let selectMode = $state(false);
	/**
	 * Ids picked for compare. Insertion order is preserved (it drives the
	 * compare overlay's colour assignment), and stays sorted by selection
	 * time — first-picked = first colour.
	 */
	let selectedIds = $state<string[]>([]);
	/** Whether the compare overlay is open. */
	let compareOpen = $state(false);

	const selectedIdSet = $derived(new Set(selectedIds));

	/** Enter compare-select mode (or exit it if already in). */
	function toggleSelectMode(): void {
		if (selectMode) {
			selectMode = false;
			selectedIds = [];
		} else if (shots.length >= 2) {
			// The picker takes the detail's place.
			void afterDiscard(() => (selectMode = true));
		}
	}

	/** Pick or unpick a shot for compare, capped at {@link COMPARE_MAX}. */
	function toggleCompareSelection(id: string): void {
		if (selectedIdSet.has(id)) {
			selectedIds = selectedIds.filter((x) => x !== id);
		} else if (selectedIds.length < COMPARE_MAX) {
			selectedIds = [...selectedIds, id];
		}
	}

	/**
	 * The compared shots, whole: the rows carry no samples (#310 P4w), so the
	 * overlay draws once every selected shot has loaded.
	 */
	let compareWhole = $state.raw<StoredShot[] | null>(null);
	/** Open the compare overlay — only meaningful with ≥2 selected. */
	async function openCompare(): Promise<void> {
		if (selectedIds.length < 2) return;
		const ids = [...selectedIds];
		compareOpen = true;
		compareWhole = null;
		let whole: StoredShot[];
		try {
			whole = await store.loadMany(ids);
		} catch {
			if (compareOpen) toast.error('These shots couldn’t be loaded to compare. Try again.');
			compareOpen = false;
			return;
		}
		// Still the same pick: a later open, or a close, wins.
		if (!compareOpen || ids.join('\n') !== selectedIds.join('\n')) return;
		compareWhole = whole;
	}

	function closeCompare(): void {
		compareOpen = false;
		compareWhole = null;
	}

	/** The selected shots, in selection order, resolved from the store. */
	const compareShots = $derived(
		selectedIds
			.map((id) => store.get(id))
			.filter((s): s is NonNullable<typeof s> => s != null)
	);

	// ── Phone arrangement (≤ 600 px, Android `PhoneHistoryScreen`) ───────
	/** The search field opens from the bar, and stays open over a live query. */
	let searchOpen = $state(untrack(() => q !== ''));
	let exportSheetOpen = $state(false);
	/** The shot detail's ⋮ sheet: the bar holds the button, the detail the items. */
	let shotMenuOpen = $state(false);

	const exportItems = $derived<OverflowItem[]>([
		{
			id: 'crema-all',
			icon: DownloadSimpleIcon,
			label: 'All shots (.crema.jsonl)',
			sub: 'Every shot, in Crema’s format. Web and Android import it.',
			onclick: () => void exportCrema('all')
		},
		{
			id: 'crema-filter',
			icon: FunnelSimpleIcon,
			label: 'Current filter (.crema.jsonl)',
			sub: 'Only the shots the list shows now, in Crema’s format.',
			onclick: () => void exportCrema('filter')
		},
		{
			id: 'community',
			icon: FileTextIcon,
			label: 'Community v2 (.jsonl)',
			sub: 'Every shot, one JSON per line, portable across reaprime / Visualizer / de1app.',
			onclick: () => void exportAllCommunity()
		},
		{
			id: 'replay',
			icon: FileCodeIcon,
			label: 'Replayable captures (.zip)',
			sub: 'Per-shot raw BLE bytes. Imported shots are skipped (no raw bytes).',
			onclick: () => void exportAllReplay()
		}
	]);

	usePhoneBar(() => {
		if (phoneDetail && selected) {
			return {
				title: shotStamp(selected.completedAt),
				back: { label: 'Back to shot list', onBack: leaveShot },
				actions: [
					// The shot's one Save (X43), greyed until an edit differs; Discard
					// is in the ⋮ sheet.
					{
						id: 'save',
						label: 'Save shot edits',
						text: 'Save',
						primary: true,
						disabled: !hold.saveable,
						onclick: () => shotDetail?.saveEdits()
					},
					{
						id: 'more',
						label: 'More shot actions',
						icon: DotsThreeVerticalIcon,
						haspopup: 'dialog',
						onclick: () => (shotMenuOpen = true)
					}
				]
			};
		}
		if (selectMode) {
			return {
				title: 'Select shots',
				actions: [
					{ id: 'cancel', label: 'Cancel compare selection', icon: XIcon, onclick: toggleSelectMode }
				]
			};
		}
		return {
			actions: [
				{
					id: 'search',
					label: 'Search shots',
					icon: MagnifyingGlassIcon,
					accent: searchOpen,
					onclick: () => (searchOpen = !searchOpen)
				},
				{
					id: 'import',
					label: importing ? 'Importing shots' : 'Import shots',
					icon: UploadSimpleIcon,
					disabled: importing,
					haspopup: 'dialog',
					onclick: () => (importOpen = true)
				},
				{
					id: 'export',
					label: exporting ? 'Exporting shots' : 'Export shots',
					icon: DownloadSimpleIcon,
					disabled: shots.length === 0 || exporting,
					haspopup: 'dialog',
					onclick: () => (exportSheetOpen = true)
				},
				'settings'
			]
		};
	});

	/** The chips: profiles and tags. Method, bean and range are dropdown pills. */
	const phoneChips = $derived([
		...filterPills.filter((p) => p.id.startsWith('p:') || p.id.startsWith('t:') || p.id === 'pin:'),
		...(selectedTags.length > 0
			? [{ id: 'clear-tags', label: 'Clear tags', icon: 'ph ph-x', title: 'Clear all selected tag filters' }]
			: [])
	]);
	function onPhoneChip(id: string): void {
		if (id === 'clear-tags') selectedTags = [];
		else onFilterPillClick(id);
	}
	const methodOptions = $derived([
		{ id: 'all', label: 'All methods' },
		...methodsInUse.map((m) => ({ id: m.id, label: m.label }))
	]);
	const beanOptions = $derived([
		{ id: 'all', label: 'All beans' },
		...(scopedBag ? [{ id: scopedBag.id, label: `This bag · ${scopedBag.label}` }] : []),
		...beansInUse.map((b) => ({ id: b.id, label: b.label, title: b.title }))
	]);
	/**
	 * What the list draws: the rows, with day headings at phone width under the
	 * date sort. Rebuilt for a text change too, since a note gives a row its
	 * third line.
	 */
	const listed = $derived.by(() => {
		if (indexList) return [];
		void model.versions.text;
		const rows = filtered;
		const headings = phoneLayout.current && sortField === 'completedAt';
		const now = new Date(nowBucket);
		return untrack(() => listItems(rows, { headings, now, current }));
	});
	const listedItems = $derived(indexList ? indexList.items : arrayItems(listed));
	/** The items on screen, for the recipes their rows came from (§4.6, #1224). */
	let listRange = $state.raw({ start: 0, end: 0 });
	const runRange = $derived(runRowsRange(listRange.start, listRange.end, listedItems.count));
	const runRowsFrom = $derived(runRange.start);
	const runRowsTo = $derived(runRange.end);
	const runRows = RECIPE_BOOT_ENABLED
		? new RunRows({
				rows: () => {
					const rows: Row[] = [];
					for (let i = runRowsFrom; i < runRowsTo; i++) {
						const it = listedItems.at(i);
						if (it.kind === 'row') rows.push(current(it.row));
					}
					return rows;
				},
				library: () => recipes.detailRows,
				loadRuns: (ids) => store.loadRuns(ids),
				onChange: db ? (f) => db.onChange(f) : undefined
			})
		: null;
	/**
	 * Each item kind's height, measured from hidden samples so the rows grow
	 * with the text size (#423); the default-size heights until then.
	 */
	const rowHeights = $state(fallbackRowHeights());
	const rowSampleItems = $derived(rowSamples(phoneLayout.current));
	/** The wide rows on two lines: large text for the list's width (#423). */
	let rowsStacked = $state(false);
	/** The wide rows are too narrow for a recipe's ratio beside its name. */
	let rowsNarrow = $state(false);
</script>

<svelte:head>
	<title>Crema — History</title>
</svelte:head>

<div class="qcontain hi-page" bind:this={pageEl} data-phone-view={phoneDetail ? 'detail' : 'list'}>
	<!-- Header -->
	<div class="hi-head">
		<div>
			<div class="t-eyebrow phone-bar-eyebrow" style="color:var(--fg-3)">Library</div>
			<h1 class="t-page-title hi-title phone-bar-title">{rowNoun === 'brew' ? 'Brew history' : 'Shot history'}</h1>
			<div class="hi-sub">
				{shots.length}
				{shots.length === 1 ? rowNoun : `${rowNoun}s`} on this device
			</div>
		</div>
		{#if !phoneLayout.current}
		<div class="hi-head-r">
			<div class="hi-search">
				<MagnifyingGlassIcon aria-hidden="true" />
				<input
					bind:value={q}
					aria-label="Search shots"
					aria-describedby={searchTooShort ? 'hi-search-short' : undefined}
					placeholder="Search profile, notes…"
				/>
				{#if searchTooShort}
					<div class="hi-search-short" id="hi-search-short" role="status">Type at least {MIN_SEARCH_CHARS} letters</div>
				{/if}
			</div>
			<!-- Log brew — the Brew Log's manual-entry door (issue #10). -->
			<button
				class="st-btn st-btn-secondary"
				style="white-space: nowrap"
				onclick={openLogBrew}
				title="Log a brew made off the machine — pourover, AeroPress, French press…"
			>
				<PlusIcon aria-hidden="true" />
				<span>Log brew</span>
			</button>
			<!-- Import: opens the ShotImportDialog so users get a
			     draggable picker that matches the BeanImportDialog
			     pattern. The dialog calls `runImport` with the chosen
			     files; the banner below the header reports the result. -->
			<button
				class="st-btn st-btn-secondary"
				disabled={importing}
				onclick={() => (importOpen = true)}
				title="Import legacy de1app .shot or .shot.json files"
			>
				<UploadSimpleIcon aria-hidden="true" />
				<span>{importing ? 'Importing…' : 'Import'}</span>
			</button>
			<!-- Export split-button — primary fires community v2 bulk
			     export; caret surfaces the replay-capture zip variant.
			     Shares geometry with /beans via the SplitButton primitive. -->
			<SplitButton
				icon="ph ph-download-simple"
				label={exporting ? 'Exporting…' : 'Export'}
				title="Download every shot as one Crema .crema.jsonl file, the format web and Android import"
				disabled={shots.length === 0 || exporting}
				onPrimary={() => void exportCrema('all')}
				caretAriaLabel="Choose export format"
				menuHead="Export as"
				items={[
					{
						icon: 'ph-duotone ph-download-simple',
						title: 'All shots (.crema.jsonl)',
						sub: 'Every shot, in Crema’s format. Web and Android import it.',
						onclick: () => void exportCrema('all')
					},
					{
						icon: 'ph-duotone ph-funnel',
						title: 'Current filter (.crema.jsonl)',
						sub: 'Only the shots the list shows now, in Crema’s format.',
						onclick: () => void exportCrema('filter')
					},
					{
						icon: 'ph-duotone ph-file-text',
						title: 'Community v2 (.jsonl)',
						sub: 'Every shot, one JSON per line. Portable across reaprime / Visualizer / de1app.',
						onclick: () => void exportAllCommunity()
					},
					{
						icon: 'ph-duotone ph-file-zip',
						title: 'Replayable captures (.zip)',
						sub: 'Per-shot raw BLE bytes. Imports / pre-recorder shots are skipped (no raw bytes).',
						onclick: () => void exportAllReplay()
					}
				]}
			/>
			<!-- Catch-up: every shot missing from an enabled destination, in one
			     tap. Hidden at zero; the title gives the per-destination split. -->
			{#if missingTotal > 0}
				<button
					class="st-btn st-btn-secondary"
					disabled={uploadingAll}
					onclick={uploadMissing}
					title={missingTitle}
				>
					<Icon
						cls={uploadingAll ? 'ph ph-spinner-gap hi-spin' : 'ph ph-cloud-arrow-up'}
						aria-hidden="true"
					 />
					{uploadingAll ? 'Uploading…' : `Upload ${missingTotal}`}
				</button>
			{/if}
			{#if selectMode}
				<button
					class="st-btn st-btn-secondary"
					onclick={toggleSelectMode}
					title="Cancel compare selection"
				>
					<XIcon aria-hidden="true" /> Cancel
				</button>
				<button
					class="st-btn st-btn-primary"
					disabled={selectedIds.length < 2}
					onclick={openCompare}
					title={selectedIds.length < 2
						? 'Pick at least 2 shots to compare'
						: `Open compare overlay (${selectedIds.length} shots)`}
				>
					<ArrowsLeftRightIcon aria-hidden="true" />
					Compare ({selectedIds.length})
				</button>
			{:else}
				<button
					class="st-btn st-btn-secondary"
					disabled={shots.length < 2}
					onclick={toggleSelectMode}
					title={shots.length < 2
						? 'Need at least 2 shots to compare'
						: 'Pick 2–5 shots to overlay on one chart'}
				>
					<ArrowsLeftRightIcon aria-hidden="true" /> Compare
				</button>
			{/if}
		</div>
		{/if}
	</div>

	{#if importBanner}
		<div
			class="hi-import-banner"
			class:hi-import-banner-ok={importBanner.kind === 'success'}
			class:hi-import-banner-err={importBanner.kind === 'error'}
			role="status"
		>
			<Icon
				cls={importBanner.kind === 'success' ? 'ph ph-check-circle' : 'ph ph-warning'}
				aria-hidden="true"
			 />
			<span>{importBanner.message}</span>
			<button
				type="button"
				class="hi-import-banner-close"
				aria-label="Dismiss"
				onclick={() => (importBanner = null)}
			>
				<XIcon aria-hidden="true" />
			</button>
		</div>
	{/if}


	{#if !store.loaded && store.waitingRows.length > 0}
		<p class="hi-waiting" role="status" data-testid="history-waiting">
			Only shots that wait to be saved show here. Your other shots return when the history opens.
		</p>
	{/if}
	{#if !store.loaded && store.waitingRows.length === 0}
		<!-- Not loaded is not empty (#310): a skeleton until the rows land. -->
		<div class="hi-loading" role="status" aria-live="polite" aria-busy="true">
			{#each { length: 6 } as _, i (i)}
				<div class="hi-loading-row" aria-hidden="true"></div>
			{/each}
			<div class="hi-loading-label">
				{#if store.health === 'lost' || store.health === 'unavailable'}
					Shot history isn’t available right now.
				{:else if store.loadingSlowly}
					Still loading your shot history…
				{:else}
					Loading shot history…
				{/if}
			</div>
		</div>
	{:else if shots.length === 0}
		<!-- Empty state — no shots recorded yet. -->
		<div class="hi-empty-page">
			<div class="hi-empty-glyph"><ChartLineIcon aria-hidden="true" /></div>
			<div class="hi-empty-title">No shots recorded yet</div>
			<div class="hi-empty-sub">
				Pull a shot on the Brew page with a connected DE1 — when it completes it is
				saved here with its full telemetry curve.
			</div>
			<!-- Empty-state import CTA: the first time a user lands here
			     with no shots, surface the import path next to the
			     "pull a shot" instructions. Auto-disappears the moment
			     there's one shot in history. -->
			<button
				class="st-btn st-btn-secondary hi-empty-import"
				disabled={importing}
				onclick={() => (importOpen = true)}
				title="Import legacy de1app .shot or .shot.json files"
			>
				<UploadSimpleIcon aria-hidden="true" />
				<span>{importing ? 'Importing…' : 'Import from de1app'}</span>
			</button>
		</div>
	{:else}
		{#if RECIPE_BOOT_ENABLED}
			<!-- The run is the unit (recipes-unified §4.6): All · Shots · Recipes (Q5). -->
			<div class="hi-kind" class:hi-kind-phone={phoneLayout.current} role="group" aria-label="Show" data-testid="history-chips">
				{#each CHIPS as c (c.id)}
					<button type="button" class="hi-kind-chip" aria-pressed={chip === c.id} onclick={() => (chip = c.id)}>{c.label}</button>
				{/each}
			</div>
		{/if}
		{#if phoneLayout.current}
			<!-- Android's phone stack: six tiles 3 × 2, the chip strip with the
			     compare entry pinned at its end, then the search the bar opens.
			     While picking shots to compare, only the hint shows. -->
			{#if !selectMode}
				<div class="hi-pstats">
					{#each phoneStats as tile (tile.label)}
						<div class="hi-pstat">
							<span class="hi-pstat-v">{tile.value}</span>
							<span class="hi-pstat-l">{tile.label}</span>
						</div>
					{/each}
				</div>
				<div class="hi-pfilters">
					<PhoneChipRow label="Filter shots" chips={phoneChips} onselect={onPhoneChip}>
						{#snippet trailing()}
							{#if profileSplit.more.length > 0}
								<PhoneDropdownPill
									icon="ph ph-list-bullets"
									label="More profiles"
									options={moreProfileOptions}
									value=""
									onpick={(id) => {
										if (id) {
											filterProfile = id;
											pinnedOnly = false;
										}
									}}
								/>
							{/if}
							{#if methodsInUse.length > 1}
								<PhoneDropdownPill
									icon="ph ph-coffee"
									label="Brew method"
									options={methodOptions}
									value={filterMethod}
									onpick={(id) => (filterMethod = id)}
								/>
							{/if}
							{#if beanOptions.length > 1}
								<PhoneDropdownPill
									icon="ph ph-coffee-bean"
									label="Bean"
									options={beanOptions}
									value={filterBean}
									onpick={(id) => (filterBean = id)}
								/>
							{/if}
							<PhoneDropdownPill
								icon="ph ph-calendar"
								label="Range"
								options={HISTORY_RANGES}
								value={range}
								onpick={(id) => (range = id as typeof range)}
							/>
							<PhoneSortPill
								value={{ field: sortField, direction: sortDir }}
								options={sortOptions}
								onchange={onSortChange}
							/>
						{/snippet}
					</PhoneChipRow>
					{#if shots.length >= 2}
						<button
							type="button"
							class="hi-pcompare"
							aria-label="Compare shots"
							title="Pick 2–5 shots to overlay on one chart"
							onclick={toggleSelectMode}
						>
							<ArrowsLeftRightIcon aria-hidden="true" />
						</button>
					{/if}
				</div>
				{#if hiddenByFilters}
					<HiddenByFiltersNote onclear={clearFilters} />
				{/if}
				{#if searchOpen}
					<div class="hi-psearch">
						<PhoneSearch bind:value={q} label="Search shots" placeholder="Search profile, bean, notes" />
						{#if searchTooShort}
							<div class="hi-search-short" role="status">Type at least {MIN_SEARCH_CHARS} letters</div>
						{/if}
					</div>
				{/if}
				{#if missingTotal > 0}
					<div class="hi-pcatch" title={missingTitle}>
						<span>{missingTitle}</span>
						<button type="button" disabled={uploadingAll} onclick={uploadMissing}>
							<Icon
								cls={uploadingAll ? 'ph ph-spinner-gap hi-spin' : 'ph ph-cloud-arrow-up'}
								aria-hidden="true"
							/>
							{uploadingAll ? 'Uploading…' : `Upload ${missingTotal}`}
						</button>
					</div>
				{/if}
			{/if}
		{:else}
		<!-- Stats strip -->
		<div class="hi-stats">
			<div class="hi-stat">
				<div class="hi-stat-label">{rowNoun === 'brew' ? 'Brews' : 'Shots'}</div>
				<div class="hi-stat-val"><span>{listCount ?? '—'}</span><em>{rowNoun}s</em></div>
			</div>
			<div class="hi-stat">
				<div class="hi-stat-label">Beans used</div>
				<div class="hi-stat-val">
					<span>{beansUsed?.value ?? '—'}</span>{#if beansUsed != null}<em
							>{beansUsed.unit}</em
						>{/if}
				</div>
			</div>
			<div class="hi-stat">
				<div class="hi-stat-label">
					Avg weight{#if espScoped}<i class="hi-stat-scope">esp</i>{/if}
				</div>
				<div class="hi-stat-val">
					<span>{avgYield?.value ?? '—'}</span>{#if avgYield != null}<em>{avgYield.unit}</em>{/if}
				</div>
			</div>
			<div class="hi-stat">
				<div class="hi-stat-label">
					Avg ratio{#if espScoped}<i class="hi-stat-scope">esp</i>{/if}
				</div>
				<div class="hi-stat-val">
					<span>{avgRatio != null ? `1:${avgRatio.toFixed(1)}` : '—'}</span>
				</div>
			</div>
			<div class="hi-stat">
				<div class="hi-stat-label">
					Avg time{#if espScoped}<i class="hi-stat-scope">esp</i>{/if}
				</div>
				<div class="hi-stat-val">
					<span>{avgTime != null ? formatStatTime(avgTime) : '—'}</span>
				</div>
			</div>
			<div class="hi-stat">
				<div class="hi-stat-label">Avg rating</div>
				<div class="hi-stat-val"><span>{avgRating ?? '—'}</span></div>
			</div>
		</div>

		<!-- Filter strip — pills on the left, clear-tags chip + range
		     + SortPill on the right. Layout mirrors /profiles and /beans
		     so the visual rhythm matches across the three library pages. -->
		<div class="hi-filters">
			<div class="hi-prof-filters">
				<FilterPills pills={filterPills} onclick={onFilterPillClick} />
			</div>
			{#if selectedTags.length > 0}
				<button
					class="hi-chip-clear"
					onclick={() => (selectedTags = [])}
					title="Clear all selected tag filters"
				>
					<XIcon aria-hidden="true" /> Clear tags
				</button>
			{/if}
			<div class="pp-sort hi-range">
				<span class="t-eyebrow" style="color:var(--fg-muted)">Range</span>
				{#each HISTORY_RANGES as option (option.id)}
					<button
						class="pp-sort-opt"
						class:is-active={range === option.id}
						onclick={() => (range = option.id)}>{option.label}</button
					>
				{/each}
			</div>
			<div class="pp-sort">
				<SortPill
					value={{ field: sortField, direction: sortDir }}
					options={sortOptions}
					onchange={onSortChange}
				/>
			</div>
		</div>
		{#if hiddenByFilters}
			<HiddenByFiltersNote onclear={clearFilters} />
		{/if}
		{/if}

		<!-- Compare-select hint banner -->
		{#if selectMode}
			<div class="hi-select-banner" role="status">
				<ArrowsLeftRightIcon aria-hidden="true" />
				<span>
					Pick 2–{COMPARE_MAX} shots to overlay on one chart.
					{selectedIds.length === 0
						? 'Tap a row below.'
						: selectedIds.length < 2
							? `1 picked — tap another.`
							: `${selectedIds.length} picked — Compare when ready.`}
				</span>
			</div>
		{/if}

		<!-- Split pane: list + detail -->
		<div class="hi-split">
			<div class="hi-list" bind:this={listEl}>
				<VirtualShotList
					bind:this={shotList}
					items={listedItems}
					keyOf={(it) => it.key}
					heightOf={(it) =>
						rowHeight(it, phoneLayout.current, rowHeights, it.kind === 'row' && (!!it.recipe || (!!runRows && it.row.run != null)))}
					samples={rowSampleItems}
					onmeasure={(it, h) => setRowHeight(rowHeights, phoneLayout.current, it, h)}
					ontextwidth={(w) => {
						rowsStacked = w < STACK_BELOW;
						rowsNarrow = w < RECIPE_RATIO_FROM;
					}}
					scroller={() => (phoneLayout.current ? pageEl : listEl)}
					label={rowNoun === 'brew' ? 'Brews' : 'Shots'}
					setSize={listCount ?? 0}
					positionOf={(it) => (it.kind === 'head' ? null : it.pos)}
					gap={ROW_GAP}
					locate={indexList ? (key) => indexList!.locate(key) : undefined}
					onrange={(start, end) => {
						listRange = { start, end };
						indexList?.visibleItems(start, end);
					}}
				>
					{#snippet item(it)}
						{#if it.kind === 'head'}
							<h2 class="hi-pday">{it.label}</h2>
						{:else if it.kind === 'skeleton'}
							<!-- A row whose page is loading: its height, no content (SPEC §7 rule 2). -->
							<div class="hi-row-skeleton" aria-hidden="true"></div>
						{:else}
							{@const s = current(it.row)}
							{@const pip = pipFor(s)}
							{@const recipe = it.recipe ?? runRows?.of(s.id) ?? null}
							{#if phoneLayout.current}
								<PhoneShotRow
									shot={s}
									{recipe}
									selecting={selectMode}
									picked={selectedIdSet.has(s.id)}
									dimmed={selectedIds.length >= COMPARE_MAX && !selectedIdSet.has(s.id)}
									syncPip={pip.pip}
									syncTitle={pip.title}
									onclick={() => (selectMode ? toggleCompareSelection(s.id) : showShot(s.id))}
								/>
							{:else}
								<ShotRow
									shot={s}
									{recipe}
									active={selected?.id === s.id}
									selectable={selectMode}
									selected={selectedIdSet.has(s.id)}
									selectionDisabled={selectedIds.length >= COMPARE_MAX}
									stacked={rowsStacked}
									narrow={rowsNarrow && !rowsStacked}
									syncPip={pip.pip}
									syncTitle={pip.title}
									onclick={() => (selectMode ? toggleCompareSelection(s.id) : showShot(s.id))}
								/>
							{/if}
						{/if}
					{/snippet}
				</VirtualShotList>
				{#if listCount === 0}
					<div class="hi-empty">{emptyText}</div>
				{/if}
			</div>
			{#if selectMode}
				<!-- Compare-select staging pane (replaces ShotDetail in select mode) -->
				<div class="hi-detail-empty hi-compare-staging">
					{#if selectedIds.length === 0}
						<div class="hi-compare-staging-title">No shots picked yet</div>
						<div class="hi-compare-staging-sub">
							Tap any row in the list to add it.
						</div>
					{:else}
						<div class="hi-compare-staging-title">
							{selectedIds.length} of {COMPARE_MAX}
						</div>
						<div class="hi-compare-staging-sub">
							{#if selectedIds.length < 2}
								Pick at least one more shot.
							{:else}
								Ready — hit Compare in the header.
							{/if}
						</div>
						<ol class="hi-compare-list">
							{#each compareShots as cs (cs.id)}
								<li>
									<span class="hi-compare-list-name"
										>{cs.profileName ?? 'Untitled shot'}</span
									>
									<button
										type="button"
										class="hi-compare-list-x"
										aria-label="Remove from compare"
										onclick={() => toggleCompareSelection(cs.id)}
									>
										<XIcon aria-hidden="true" />
									</button>
								</li>
							{/each}
						</ol>
					{/if}
				</div>
			{:else if selected && (!phoneLayout.current || phoneDetail)}
				<!-- Keyed on the shot id: `ShotDetail` holds a local notes draft
				     in component state, so reusing one instance across a shot
				     change could save shot A's open draft onto shot B. The
				     `{#key}` forces a fresh instance — and a fresh draft —
				     whenever the selection moves. -->
				{#key selected.id}
					<ShotDetail
						bind:this={shotDetail}
						shot={selected}
						onPinnedChange={(id, pinned) => store.setPinned(id, pinned)}
						bind:phoneMenuOpen={shotMenuOpen}
						onSaveEdits={saveEdits}
						{baristaSuggestions}
						{drinkerSuggestions}
						onDelete={deleteById}
						canDeleteRemote={canDeleteRemote(connected, { hasRemoteId: !!selected.visualizerId, uploadPending: uploadPending(selected.id) }, syncConfig)}
						uploadTargets={uploadTargetsFor(selected)}
						onUpload={uploadShotTo}
						onLogAgain={logAgainById}
						onSaveAsRecipe={RECIPE_BOOT_ENABLED ? (id) => void saveAsRecipeById(id) : null}
						updateRecipe={updatable && { name: updatable.name, open: () => selected && void openUpdate(selected) }}
						{recipeRun}
						onUnsavedChange={(unsaved, id, saveable) => hold.report(unsaved, id, saveable)}
					/>
				{/key}
			{:else if !phoneLayout.current}
				<div class="hi-detail-empty">Select a shot to see its detail.</div>
			{/if}
		</div>
	{/if}
</div>

{#if phoneLayout.current && !phoneDetail}
	{#if selectMode}
		<!-- Android's `PhoneSelectBar`: over the tab bar while picking. -->
		<div class="hi-pselect">
			<button type="button" class="hi-pselect-cancel" onclick={toggleSelectMode}>Cancel</button>
			<span class="hi-pselect-count">{selectedIds.length} picked</span>
			<button
				type="button"
				class="hi-pselect-go"
				disabled={selectedIds.length < 2}
				onclick={openCompare}
			>
				<ChartLineIcon aria-hidden="true" /> Compare
			</button>
		</div>
	{:else}
		<PhoneFab
			label="Log brew"
			title="Log a brew made off the machine — pourover, AeroPress, French press…"
			haspopup="dialog"
			onclick={openLogBrew}
		/>
	{/if}
	<PhoneOverflowSheet
		open={exportSheetOpen}
		title="Export as"
		items={exportItems}
		onClose={() => (exportSheetOpen = false)}
	/>
{/if}

{#if compareOpen && compareWhole && compareWhole.length >= 2}
	<CompareOverlay shots={compareWhole} onClose={closeCompare} />
{/if}

{#if importOpen}
	<ShotImportDialog
		{importing}
		onClose={() => (importOpen = false)}
		onImport={runImport}
	/>
{/if}

<!-- Opens once the rows load: its seeds read them (#310). -->
{#if logBrewOpen && store.loaded}
	<LogBrewDialog
		prefill={logBrewPrefill}
		onClose={() => (logBrewOpen = false)}
		onSaved={(record) => {
			// Showing the new brew takes the open detail: its edits ask first.
			void afterDiscard(() => {
				selectedId = record.id;
				pin = { id: record.id, scope: filterScope };
				void revealWhenListed(record.id);
			});
		}}
	/>
{/if}

{#if saveFrom}
	<SaveAsRecipeSheet source={saveFrom.source} from={saveFrom.from} onClose={() => (saveFrom = null)} />
{/if}
{#if updateFrom}
	<UpdateRecipeSheet run={updateFrom.run} shots={updateFrom.shots} from={updateFrom.from} onClose={() => (updateFrom = null)} />
{/if}
{#if recipeEditing}
	{#key recipeEditing.id}
		<RecipeDocEditor doc={recipeEditing} backLabel="History" onClose={() => (recipeEditing = null)} />
	{/key}
{/if}
{#if saveEditing}
	{#key saveEditing.id}
		<RecipeDocEditor doc={saveEditing} isNew backLabel="History" onClose={() => (saveEditing = null)} />
	{/key}
{/if}

<style>
	/* A row whose page is loading (#310 W2): the row's box, quietly pulsing. */
	.hi-row-skeleton {
		height: 100%;
		border-radius: 10px;
		background: rgba(var(--tint-rgb), 0.05);
		animation: hi-skeleton 1.4s ease-in-out infinite;
	}
	@keyframes hi-skeleton {
		50% {
			opacity: 0.55;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.hi-row-skeleton {
			animation: none;
		}
	}
	.hi-search-short {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-muted);
		margin-top: 4px;
	}
	/* Under the wide search pill, outside its box. */
	.hi-search .hi-search-short {
		position: absolute;
		top: 100%;
		left: 12px;
		white-space: nowrap;
	}
	.hi-page {
		background: var(--bg-page);
		color: var(--fg-1);
		display: flex;
		flex-direction: column;
		min-height: 100vh;
		/* Shared page-header rhythm — see --page-pad-* in app.css. */
		padding: var(--page-pad-top) var(--page-pad-x) 40px;
		gap: 20px;
		overflow-y: auto;
		/* The page scrolls in itself, never the window: the shot detail's header
		   (and its Save) sticks to the top of this scroller (X43). Brew's route
		   CSS pins `.qcontain` to the viewport too; this holds without it. */
		max-height: 100vh;
		max-height: 100dvh;
	}

	/* Header */
	.hi-head {
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 24px;
	}
	/* Page title uses the shared .t-page-title role; only the layout nudge
	   is screen-specific. */
	.hi-title {
		margin-top: 2px;
	}
	.hi-sub {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-muted);
		margin-top: 4px;
	}
	/* "esp" scope tag on the mixed-view espresso-scoped average tiles. */
	.hi-stat-scope {
		font-style: normal;
		font-size: 9px;
		font-weight: 600;
		color: var(--fg-accent);
		margin-left: 5px;
		letter-spacing: 0.06em;
		text-transform: lowercase;
	}
	.hi-head-r {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.hi-search {
		position: relative;
		display: flex;
		align-items: center;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-pill);
		padding: 0 12px;
		width: 260px;
	}
	.hi-search:focus-within {
		border-color: rgba(var(--tint-rgb), 0.2);
	}
	.hi-search :global(svg) {
		color: var(--fg-muted);
		font-size: 13px;
	}
	.hi-search input {
		flex: 1 1 auto;
		min-width: 0;
		background: transparent;
		border: 0;
		outline: 0;
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 12px;
		padding: 8px 6px;
	}
	.hi-search input::placeholder {
		color: var(--fg-muted);
	}

	/* The .st-btn family is shared globally — see settings-page.css. */

	/* Stats strip */
	/* Six to a row (three at 1100 px and under), wrapping by content (#423):
	   a tile is never narrower than its figure, so large text puts fewer on a
	   row instead of spilling a figure past its tile. */
	.hi-stats {
		--hi-stats-per-row: 6;
		display: flex;
		flex-wrap: wrap;
		gap: 12px;
	}
	.hi-stat {
		flex: 1 0 calc((100% - (var(--hi-stats-per-row) - 1) * 12px) / var(--hi-stats-per-row));
		/* Its automatic minimum is its content, capped at the row. */
		max-width: 100%;
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.05);
		border-radius: var(--radius-md);
		padding: 14px 16px;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.hi-stat-label {
		font-family: var(--font-sans);
		font-size: 10px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-muted);
	}
	.hi-stat-val {
		display: flex;
		align-items: baseline;
		gap: 4px;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 22px;
		color: var(--fg-1);
		letter-spacing: -0.01em;
	}
	.hi-stat-val em {
		font-style: normal;
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-muted);
		margin-left: 1px;
	}

	/* Filter row */
	.hi-filters {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 16px;
		padding-bottom: 14px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.05);
	}
	.hi-prof-filters {
		display: flex;
		gap: 4px;
		overflow-x: auto;
	}
	/* `.pp-tag*` styles come from `styles/profiles-page.css` once
	   `FilterPills` is in use; the local duplicates were removed. */
	.pp-sort {
		display: flex;
		align-items: center;
		gap: 10px;
		flex: 0 0 auto;
	}
	.pp-sort-opt {
		background: transparent;
		border: 0;
		color: var(--fg-muted);
		font-family: var(--font-sans);
		font-size: 12px;
		cursor: pointer;
		padding: 4px 2px;
		transition: color var(--dur-1) var(--ease);
	}
	.pp-sort-opt:hover {
		color: var(--fg-1);
	}
	.pp-sort-opt.is-active {
		color: var(--fg-1);
		text-decoration: underline;
		text-decoration-color: var(--copper-500);
		text-decoration-thickness: 1.5px;
		text-underline-offset: 4px;
	}

	/* Clear-tags chip — surfaces alongside the profile / tag pill rail
	   when at least one tag is selected. Mirrors `.bn-chip-clear` in
	   `/beans` so the visual rhythm matches. */
	.hi-kind {
		display: flex;
		gap: 6px;
		padding: 4px 0 10px;
	}
	.hi-kind-phone {
		padding-inline: 16px;
	}
	.hi-kind-chip {
		font: inherit;
		font-size: 13px;
		padding: 6px 14px;
		border-radius: 999px;
		border: 1px solid rgba(var(--tint-rgb), 0.16);
		background: transparent;
		color: var(--fg-2);
		cursor: pointer;
	}
	.hi-kind-chip[aria-pressed='true'] {
		background: rgba(var(--tint-rgb), 0.12);
		color: var(--fg-1);
		border-color: rgba(var(--tint-rgb), 0.3);
	}
	.hi-chip-clear {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		background: transparent;
		border: 0;
		color: var(--fg-muted);
		font-family: var(--font-sans);
		font-size: 11px;
		cursor: pointer;
		padding: 4px 8px;
		border-radius: var(--radius-pill);
		flex-shrink: 0;
	}
	.hi-chip-clear:hover {
		color: var(--fg-1);
	}

	/* Split */
	.hi-split {
		display: grid;
		/* minmax(0, …): the detail's chart is drawn at a px width, and a plain
		   1fr would let it hold the column open after the window narrows,
		   squeezing the list and the detail header (#423). */
		grid-template-columns: minmax(360px, 480px) minmax(0, 1fr);
		gap: 18px;
		flex: 1 1 auto;
		min-height: 0;
		padding-bottom: 8px;
	}
	.hi-list {
		display: flex;
		flex-direction: column;
		gap: 2px;
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.05);
		border-radius: var(--radius-lg, 14px);
		padding: 8px;
		overflow-y: auto;
		align-self: start;
		max-height: 70vh;
	}
	.hi-empty {
		padding: 32px 16px;
		text-align: center;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-muted);
	}
	.hi-detail-empty {
		display: flex;
		align-items: center;
		justify-content: center;
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.05);
		border-radius: var(--radius-lg, 14px);
		color: var(--fg-muted);
		font-family: var(--font-sans);
		font-size: 13px;
		min-height: 200px;
	}

	/* Compare-select banner — above the split pane while in select mode. */
	.hi-select-banner {
		display: inline-flex;
		align-items: center;
		gap: 10px;
		padding: 10px 14px;
		border-radius: var(--radius-sm, 6px);
		background: rgba(var(--copper-rgb), 0.1);
		border: 1px solid rgba(var(--copper-rgb), 0.22);
		color: var(--fg-accent);
		font-family: var(--font-sans);
		font-size: 12px;
		align-self: flex-start;
	}

	/* Compare-staging pane — replaces ShotDetail while in select mode. */
	.hi-compare-staging {
		flex-direction: column;
		justify-content: flex-start;
		padding: 28px 22px;
		text-align: center;
		gap: 6px;
	}
	.hi-compare-staging-title {
		font-family: var(--font-serif, var(--font-sans));
		font-size: 18px;
		color: var(--fg-1);
	}
	.hi-compare-staging-sub {
		font-size: 12px;
		color: var(--fg-muted);
	}
	.hi-compare-list {
		list-style: none;
		padding: 14px 0 0;
		margin: 0;
		display: flex;
		flex-direction: column;
		gap: 6px;
		align-self: stretch;
	}
	.hi-compare-list li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 8px 12px;
		background: rgba(var(--tint-rgb), 0.04);
		border-radius: var(--radius-sm, 6px);
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
	}
	.hi-compare-list-name {
		text-align: left;
		flex: 1 1 auto;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.hi-compare-list-x {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		cursor: pointer;
		padding: 2px 6px;
		border-radius: 4px;
	}
	.hi-compare-list-x:hover {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
	}

	/* Empty page state */
	.hi-waiting {
		margin: 0;
		padding: 12px 20px;
		color: var(--fg-2);
		font-size: 14px;
	}
	.hi-loading {
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding: 24px 20px;
		flex: 1 1 auto;
	}
	.hi-loading-row {
		height: 56px;
		border-radius: 10px;
		background: rgba(var(--tint-rgb), 0.05);
	}
	.hi-loading-label {
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-muted);
		text-align: center;
		padding-top: 8px;
	}
	.hi-empty-page {
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		text-align: center;
		gap: 10px;
		padding: 80px 40px;
		flex: 1 1 auto;
	}
	.hi-empty-glyph {
		width: 64px;
		height: 64px;
		border-radius: 50%;
		background: rgba(var(--tint-rgb), 0.05);
		display: flex;
		align-items: center;
		justify-content: center;
		color: var(--fg-muted);
		font-size: 30px;
		margin-bottom: 6px;
	}
	.hi-empty-title {
		font-family: var(--font-serif);
		font-size: 22px;
		color: var(--fg-1);
	}
	.hi-empty-sub {
		font-family: var(--font-sans);
		font-size: 13px;
		line-height: 1.55;
		color: var(--fg-muted);
		max-width: 420px;
	}

	/* ── Import (empty-state CTA + result banner) ──────── */
	.hi-empty-import {
		margin-top: 18px;
	}
	.hi-import-banner {
		display: flex;
		align-items: center;
		gap: 10px;
		margin: 12px 0 0;
		padding: 10px 14px;
		border-radius: var(--radius-sm);
		font-family: var(--font-sans);
		font-size: 12.5px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.hi-import-banner-ok {
		background: rgba(var(--success-rgb), 0.08);
		border-color: rgba(var(--success-rgb), 0.4);
		color: rgba(var(--success-rgb), 0.95);
	}
	.hi-import-banner-err {
		background: rgba(var(--danger-rgb), 0.08);
		border-color: rgba(var(--danger-rgb), 0.4);
		color: rgba(var(--danger-rgb), 0.95);
	}
	.hi-import-banner-close {
		margin-left: auto;
		background: transparent;
		border: none;
		cursor: pointer;
		color: inherit;
		opacity: 0.7;
		padding: 4px;
	}
	.hi-import-banner-close:hover {
		opacity: 1;
	}

	:global(.hi-spin) {
		animation: hi-spin 1.1s linear infinite;
		display: inline-block;
	}
	@keyframes hi-spin {
		from { transform: rotate(0); }
		to { transform: rotate(360deg); }
	}

	@media (max-width: 1100px) {
		.hi-stats {
			--hi-stats-per-row: 3;
		}
		/* Stacked, the page grows and the window scrolls. Brew's route CSS pins
		   `.qcontain` to the viewport once Brew has been visited, and held to
		   that height the split squeezes the list's row to almost nothing and
		   the detail is drawn over the list. */
		.hi-page {
			height: auto;
		}
		.hi-split {
			grid-template-columns: minmax(0, 1fr);
			/* Stacked in a page held to the viewport, the split keeps its
			   height rather than squeeze the list to nothing. */
			flex: none;
		}
		/* Short enough to show the top of the detail, so that picking a row
		   visibly opens it. */
		.hi-list {
			max-height: 45vh;
		}
	}

	/* ── Phone (≤ 600 px): the list and the detail are separate screens ───── */
	@media (max-width: 600px) {
		.hi-page {
			/* Room to scroll the last row out from under the floating button. */
			padding: 0 0 96px;
			gap: 0;
		}
		.hi-head {
			display: block;
		}
		.hi-sub {
			display: none;
		}
		/* The page scrolls as one column: the list loses its own scroller and
		   the split no longer shrinks to fit (the shrink is what drew the
		   detail over the list). */
		.hi-split {
			display: block;
			flex: none;
		}
		.hi-list {
			display: flex;
			flex-direction: column;
			gap: 2px;
			max-height: none;
			overflow: visible;
			padding: 4px var(--page-pad-x) 0;
			background: transparent;
			border: 0;
		}
		.hi-page[data-phone-view='list'] .hi-split > :not(.hi-list) {
			display: none;
		}
		.hi-page[data-phone-view='detail'] {
			padding: 0;
		}
		.hi-page[data-phone-view='detail'] > :not(.hi-split),
		.hi-page[data-phone-view='detail'] .hi-list {
			display: none;
		}
		.hi-page[data-phone-view='detail'] .hi-split {
			flex: 1 0 auto;
		}
		.hi-import-banner,
		.hi-select-banner {
			margin: 6px var(--page-pad-x);
		}
		.hi-empty-page {
			margin: 0 var(--page-pad-x);
		}

		/* Three to a row, wrapping by content (#423): a tile is never narrower
		   than its figure, so large text puts fewer on a row instead of
		   drawing one figure over the next. */
		.hi-pstats {
			display: flex;
			flex-wrap: wrap;
			gap: 10px;
			padding: 4px var(--page-pad-x);
		}
		.hi-pstat {
			flex: 1 0 calc((100% - 20px) / 3);
			display: flex;
			flex-direction: column;
			align-items: center;
			gap: 3px;
			/* Its automatic minimum is its content, capped at the row. */
			max-width: 100%;
			padding: 11px 6px;
			border-radius: 12px;
			background: var(--bg-surface);
		}
		.hi-pstat-v {
			font-family: var(--font-mono);
			font-size: 19px;
			font-weight: 500;
			font-variant-numeric: tabular-nums;
			line-height: 1.2;
			white-space: nowrap;
			color: var(--fg-1);
		}
		.hi-pstat-l {
			font-family: var(--font-sans);
			font-size: 10.5px;
			white-space: nowrap;
			color: var(--fg-3);
		}
		.hi-pfilters {
			display: flex;
			align-items: center;
			min-width: 0;
		}
		.hi-pfilters :global(.pchips) {
			flex: 1 1 auto;
			padding-right: 8px;
		}
		.hi-pcompare {
			flex: none;
			display: inline-flex;
			align-items: center;
			justify-content: center;
			width: 44px;
			height: 44px;
			margin-right: 6px;
			border: 0;
			border-radius: 50%;
			background: transparent;
			color: var(--fg-accent);
			font-size: 20px;
			cursor: pointer;
		}
		.hi-pcompare:focus-visible,
		.hi-pcatch button:focus-visible,
		.hi-pselect button:focus-visible {
			outline: none;
			box-shadow: var(--shadow-focus);
		}
		.hi-psearch {
			padding: 6px var(--page-pad-x);
		}
		.hi-pcatch {
			display: flex;
			align-items: center;
			gap: 10px;
			padding: 4px var(--page-pad-x);
			font-family: var(--font-sans);
			font-size: 12px;
			color: var(--fg-3);
		}
		.hi-pcatch span {
			flex: 1 1 auto;
			min-width: 0;
		}
		.hi-pcatch button {
			flex: none;
			display: inline-flex;
			align-items: center;
			gap: 6px;
			min-height: 44px;
			padding: 0 16px;
			border: 0;
			border-radius: 999px;
			background: var(--ph-tonal);
			color: var(--ph-on-tonal);
			font-family: var(--font-sans);
			font-size: 13px;
			font-weight: 500;
			cursor: pointer;
		}
		.hi-pday {
			margin: 0;
			padding: 12px 2px 4px;
			font-family: var(--font-sans);
			font-size: 10.5px;
			font-weight: 500;
			letter-spacing: 0.07em;
			text-transform: uppercase;
			color: var(--fg-3);
		}
		.hi-pselect {
			position: fixed;
			left: 0;
			right: 0;
			bottom: var(--ptab-clear);
			z-index: 40;
			display: flex;
			align-items: center;
			gap: 12px;
			padding: 8px calc(16px + env(safe-area-inset-right, 0px)) 8px
				calc(16px + env(safe-area-inset-left, 0px));
			background: var(--bg-surface);
			border-top: 1px solid var(--ph-outline-variant);
		}
		.hi-pselect-cancel {
			min-height: 44px;
			padding: 0 8px;
			border: 0;
			border-radius: 999px;
			background: transparent;
			color: var(--fg-accent);
			font-family: var(--font-sans);
			font-size: 14px;
			font-weight: 500;
			cursor: pointer;
		}
		.hi-pselect-count {
			flex: 1 1 auto;
			font-family: var(--font-sans);
			font-size: 14px;
			color: var(--fg-3);
		}
		.hi-pselect-go {
			display: inline-flex;
			align-items: center;
			gap: 8px;
			min-height: 44px;
			padding: 0 18px;
			border: 0;
			border-radius: 999px;
			background: var(--copper-500);
			color: var(--fg-on-accent);
			font-family: var(--font-sans);
			font-size: 14px;
			font-weight: 500;
			cursor: pointer;
		}
		.hi-pselect-go:disabled {
			opacity: 0.4;
			cursor: default;
		}
	}
</style>
