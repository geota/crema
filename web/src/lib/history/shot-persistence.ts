/**
 * `#lib/history/shot-persistence.js` — the commit-side of a finished espresso shot.
 *
 * Lifts the orchestrator's `ShotCompleted` arm out of `applyCoreOutput` so
 * the steps a shot's completion runs — record the history row, debit the
 * bean, fire the webhook, push to Visualizer, persist the capture slice
 * with its META prelude — live in one place rather than a 187-line switch
 * arm. The orchestrator's caller becomes one line; the live-vs-replay
 * gating, the cross-store reads, and the capture-slice timebase pin all
 * concentrate behind this seam.
 *
 * Replay paths populate `ActiveShot` from the capture file's META before
 * any event fires (see docs/49 §3); the live path populates it at
 * `ShotStarted`. Both converge here on the same `ActiveShotData`; the
 * side effects (bag debit, webhook, auto-save, uploads) follow the core's
 * one rule (`shot_effects`, REVIEW-CORE M4), which reads only whether the
 * shot is a replay. The bag, grinder and grind come from the core's record
 * (frozen at its shot start, REVIEW-CORE H3).
 */

import { Effect } from 'effect';
import { brew_ratio, shotCaptureContextJson, shotEffectsJson } from '#lib/wasm/de1_wasm.js';
import type { CaptureEntry } from '#lib/capture/index.js';
import { getCaptureStore } from '#lib/capture/index.js';
import { getBeanStore } from '#lib/bean/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getMaintenanceStore } from '#lib/maintenance/index.js';
import { autoSaveShotGrind, DEFAULT_GRIND_SCALE, formatGrind } from '#lib/bean/grinder.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { promptBagEmpty } from '#lib/bean/bag-empty-prompt.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getActiveShotStore, type ActiveShotData } from '#lib/state/active-shot.svelte.js';
import type { MqttCompletedShot, ShotCaptureContext, ShotEffects, ShotEffectsInput, ShotStartContext } from '#lib/core/crema-core.js';
import { ShotDisposition } from '#lib/core/crema-core.js';
import { appendSyncLog, directionPushes, readSyncConfig } from '#lib/visualizer/index.js';
import { uploadsHeld } from '#lib/visualizer/sync-config.js';
import { ACCOUNT_HELD_NOTICE } from '#lib/services/account-held.js';
import { liveMachineIdentity, pushShotToDecent } from '#lib/decent/upload.js';
import { isDecentLinked, readDecentAccount } from '#lib/decent/account.js';
import { hasStoredVisualizerTokens } from '#lib/services/token-vault.js';
import { registerUploadBatch, reportUploadOutcome } from './upload-toast';
import type { AppRuntime } from '#lib/effect/runtime.js';
import type {
	HttpStatusError,
	NetworkError,
	NotAuthenticatedError,
	ResponseDecodeError,
	ShotReplayError,
	ShotWithoutSeriesError,
	TokenRefreshFailedError,
	VisualizerNotFoundError,
	VisualizerPremiumGatedError
} from '#lib/effect/errors.js';
import { REPLAY_NOT_UPLOADED } from '#lib/effect/errors.js';
import { ShotSync } from '#lib/services/shot-sync.js';
import {
	describeRefusal,
	isRateLimited,
	isRecoverable as isRecoverableCallError,
	quotaLimit,
	quotaNotice,
	retryDelayMs
} from '#lib/services/visualizer-call.js';
import { UploadQueue } from '#lib/services/upload-queue.js';
import { coerceStoredShot, getHistoryStore } from './store.svelte';
import type { StoredShot } from './model';
import { readCaptureKeep } from '#lib/capture/limit.js';
import { pruneCaptures } from '#lib/capture/prune.js';
import {
	FROZEN_SHOTS_KEY,
	dropFrozenShots,
	peekFrozenShots,
	restoreFrozen,
	stashFrozenShot,
	type LockManagerLike
} from '#lib/restore/tab-safety.js';
import { freezeOverlay } from '#lib/restore/freeze-overlay.svelte.js';
import { isBrewLog } from './model';
import type { UiSnapshot } from '#lib/state/ui-state.svelte.js';
import { RecipeInputUnsaved, type RecipeCaptureCoordinator, type RecipeCaptureLease } from './recipe-capture.js';
import type { UnownedDelivery } from '#lib/history-db/recipe-capture.js';
import { ordinaryLibraryWritable, whenOrdinaryLibraryWritable } from '#lib/history-db/recipe-capture.js';
import type { CoreOutput } from '#lib/core/crema-core.js';

/**
 * How far before `ShotStarted` to begin the persisted capture slice. The
 * Idle→Espresso `MachineStateChanged` arrives a moment before
 * `ShotStarted`; including those entries means a replayed capture
 * produces a clean shot. Generous because the rolling buffer is
 * in-memory and the slice is small.
 */
export const CAPTURE_LEAD_MS = 15_000;

/** The ShotCompleted event content the orchestrator hands us. */
export interface ShotCompletedEvent {
	readonly type: 'ShotCompleted';
	readonly content: {
		readonly duration: number;
		readonly peak_pressure?: number | null;
		readonly peak_temp?: number | null;
		readonly peak_weight?: number | null;
		readonly final_weight?: number | null;
		/** Core-classified disposition (review #40). Absent only on a
		 *  version-skewed (stale-wasm) event stream → treat as `Record`. */
		readonly disposition?: 'Record' | 'DiscardAborted' | 'SkipCleaning';
		/** Native identity of the ordered recipe handoff this completion
		 *  belongs to; absent or null on the ordinary path. */
		readonly recipe_capture?: number | null;
	};
}

/**
 * Everything the commit needs from the orchestrator that isn't a Svelte
 * store. Stores are read directly inside the commit (matching the rest
 * of `#lib`); this carries the cross-references the orchestrator owns.
 */
export interface ShotCompletionContext {
	/** UI snapshot at commit time — telemetry series, `activeProfileName`. */
	readonly snapshot: UiSnapshot;
	/** Core timebase pin for the capture slice's lower bound. `null` when
	 *  no `ShotStarted` was observed — capture persistence is skipped. */
	readonly shotStartedAtMs: number | null;
	/** Core's most-recent notification timestamp; the capture buffer is
	 *  keyed in this timebase. `null` only on the rare pre-notification
	 *  path. */
	readonly lastNotificationAtMs: number | null;
	/** Capture-buffer slicer — wraps `CremaCore.captureSliceJsonl`. */
	sliceJsonl(fromMs: number, toMs: number): Promise<string>;
	/** Fire a webhook (gated by user prefs inside the callback). */
	fireWebhook(eventType: string, payload: object): void;
	/** The finished shot for MQTT's `shot` topic (#828), when its webhook fires. */
	mqttShot?(shot: MqttCompletedShot): void;
	/**
	 * The core's assembly of the shot that just completed (F10,
	 * `CremaCore.takeStoredShot`) — one-shot, so the commit takes it once,
	 * whatever the disposition.
	 */
	takeStoredShot(ctx: ShotCaptureContext): Record<string, unknown> | null;
	/**
	 * The grind before the shot (review #554 S2): `release` when the shot is
	 * discarded, so the next shot gets it; `claim` when a discard's Undo keeps
	 * it after all (`CremaCore.releaseShotGrind` / `claimShotGrind`). Optional:
	 * without it a discarded shot keeps its grind, as before.
	 */
	readonly shotGrind?: {
		release(shotId: string): void;
		claim(shotId: string): void;
	};
	/**
	 * The app-wide Effect runtime (Option 3, T-16). The Visualizer push routes
	 * through it (`ShotSync.uploadShot` / `UploadQueue.enqueue`); `null` (no
	 * runtime) skips the push, same fire-and-forget non-fatal posture as before.
	 */
	readonly runtime: AppRuntime | null;
	/** Dormant attributed boot: its unowned ordinary Undo must re-admit its
	 * non-debit library edits too, after the toast's asynchronous lifetime. */
	ordinaryLibraryEffect?(effect: () => void): Promise<void>;
}

/**
 * Commit a finished shot: persist the history row, run live-only side
 * effects, enqueue a Visualizer push, and persist the capture slice.
 * Async work is fire-and-forget — matches the previous in-place
 * behaviour and keeps the orchestrator's event loop non-blocking.
 *
 * Clears the `ActiveShot` store; the orchestrator handles its own
 * timer / brewParams clears since they're orchestrator-owned state.
 */
export type PreparedOrdinaryShot = { active: ActiveShotData | null; captured: Record<string, unknown> | null; staged?: StoredShot };

/** Take an ordinary fallback while the ordered core lease still owns the
 * physical handoff. Its legacy effects run only after shared admission. */
export function prepareOrdinaryShot(ctx: ShotCompletionContext, active: ActiveShotData | null): PreparedOrdinaryShot {
	return { active, captured: ctx.takeStoredShot(captureContext(active)) };
}

export function commitShotCompletion(
	event: ShotCompletedEvent,
	ctx: ShotCompletionContext,
	prepared?: PreparedOrdinaryShot
): void {
	const activeShot = prepared ? prepared.active : getActiveShotStore().current;
	const clearActive = () => { if (!prepared) getActiveShotStore().clear(); };
	// The core classifies every completion (review #40 —
	// `de1_domain::shot_disposition`, same rule on Android): `SkipCleaning`
	// when the active profile is a cleaning/backflush routine (machine
	// maintenance runs in the DE1's Espresso state; recording it would
	// pollute history — Decenza #1325), `DiscardAborted` for a short AND
	// light pull (Decenza abortedshotclassifier.h:19-25, validated over
	// 882 shots).
	const disposition = event.content.disposition ?? 'Record';
	// What the completion does — debit, webhook, auto-save, upload — is the
	// core's one rule (REVIEW-CORE M4, `shot_effects`). The web records every
	// shot it sees (it is never a remote); a replay touches no bag.
	const effectsInput: ShotEffectsInput = {
		disposition: ShotDisposition[disposition],
		recordedHere: true,
		replay: activeShot?.source === 'replay'
	};
	const effects = shotEffects(effectsInput);
	// The core assembled the shot (F10): its own record — frames, scale
	// overlays, the as-run profile and values, the stop reason, and the
	// bag, profile, grinder and grind it froze at shot start — plus what
	// only the shell knows. Taken now, whatever the disposition, so the
	// core's pending shot never outlives its completion; an aborted
	// discard keeps it for the undo.
	const captured = prepared ? prepared.captured : ctx.takeStoredShot(captureContext(activeShot));
	const dose = recordedDose(captured, activeShot);
	const capturedId = typeof captured?.id === 'string' ? captured.id : null;
	if (!effects.record && !effects.offerUndo) {
		// Not kept (a cleaning run): its grind is the next shot's.
		if (capturedId) ctx.shotGrind?.release(capturedId);
		clearActive();
		return;
	}
	if (restoreFrozen()) {
		// A restore runs in another tab, and every write here is being dropped:
		// keep the shot for after the reload, which records it the normal way.
		if (captured && effects.record) keepFrozenShot(captured, effects, dose);
		clearActive();
		return;
	}
	// The bag the shot debits is the one it recorded (frozen by the core at
	// shot start), never a later selection.
	const beanId = recordedBeanId(captured);
	if (effects.offerUndo) {
		// An aborted pull: the dose was physically ground, so the debit and
		// the webhook run now; the row, its auto-save and uploads wait for
		// the Undo.
		const bagDebit = debitShotBag(beanId, dose, effects.debit);
		countShotUpkeep(captured, dose, effects.debit);
		if (effects.webhook) fireShotWebhook(event, activeShot, dose, ctx, capturedId, effectsInput);
		// Freeze everything the undo needs — by the time the user taps it
		// the active-shot store is cleared and a new shot may be underway.
		const frozenMeta = atShotStartMeta(activeShot);
		// Discarded for now: the retry gets the grind, unless the Undo keeps
		// this shot, which claims it back.
		const shotGrind = ctx.shotGrind;
		if (capturedId) shotGrind?.release(capturedId);
		const frozenCtx = {
			runtime: ctx.runtime,
			shotStartedAtMs: ctx.shotStartedAtMs,
			lastNotificationAtMs: ctx.lastNotificationAtMs,
			sliceJsonl: ctx.sliceJsonl
		};
		toast.action(
			`Aborted shot discarded (${(event.content.duration / 1000).toFixed(1)} s)`,
			'Undo',
			() => {
				const keep = () => {
					const record = captured ? getHistoryStore().recordCaptured(captured) : null;
					if (!record) return;
					if (capturedId) shotGrind?.claim(capturedId);
					getHistoryStore().setBagDebit(record.id, bagDebit);
					// An undone discard is a kept shot: auto-save counts it.
					if (effects.autoSave) autoSaveGrind(record);
					if (effects.upload && frozenCtx.runtime) {
						registerUploadBatch(record.id, autoUploadDestinations());
						frozenCtx.runtime.runFork(pushShotToVisualizer(record.id));
						frozenCtx.runtime.runFork(pushShotToDecent(record.id));
					}
					if (frozenCtx.shotStartedAtMs !== null) {
						const fromMs = frozenCtx.shotStartedAtMs - CAPTURE_LEAD_MS;
						const toMs = frozenCtx.lastNotificationAtMs ?? performance.now();
						void persistCaptureSlice(record, frozenMeta, fromMs, toMs, frozenCtx.sliceJsonl);
					}
				};
				if (ctx.ordinaryLibraryEffect) void ctx.ordinaryLibraryEffect(keep).catch(() => toast.error('Cannot keep the discarded shot'));
				else keep();
			}
		);
		clearActive();
		return;
	}
	const record = prepared?.staged ?? (captured ? getHistoryStore().recordCaptured(captured) : null);

	if (record) {
		getHistoryStore().setBagDebit(record.id, debitShotBag(beanId, dose, effects.debit));
		countShotUpkeep(captured, dose, effects.debit);
		if (effects.webhook) fireShotWebhook(event, activeShot, dose, ctx, record.id, effectsInput);
		if (effects.autoSave) autoSaveGrind(record);
		// Visualizer push — fire-and-forget; recoverable failures land in the
		// retry queue. Runs on the app runtime (T-22) so it sees ShotSync /
		// UploadQueue and the REAL typed errors (no boundary squash); `runFork`
		// is detached, same posture as before. No runtime → skip (non-fatal).
		if (effects.upload && ctx.runtime) {
			// One toast for the whole batch, however many destinations answer.
			registerUploadBatch(record.id, autoUploadDestinations());
			ctx.runtime.runFork(pushShotToVisualizer(record.id));
			// Decent shot history (#84) — same fire-and-forget posture; its own
			// gates (linked account, auto-upload on, ≥ 5 s, serial known).
			ctx.runtime.runFork(pushShotToDecent(record.id));
		}
		// Capture persistence — only when we observed a ShotStarted (replays
		// always do; manual / phantom completions might not).
		if (ctx.shotStartedAtMs !== null) {
			const fromMs = ctx.shotStartedAtMs - CAPTURE_LEAD_MS;
			const toMs = ctx.lastNotificationAtMs ?? performance.now();
			void persistCaptureSlice(record, atShotStartMeta(activeShot), fromMs, toMs, ctx.sliceJsonl);
		}
	}

	// The replay path also clears in its `finally`; clear() is idempotent.
	clearActive();
}

/**
 * Ordered R6 completion, called only with the exclusive local writer lease.
 * Not activated by the legacy `ShotCompleted` dispatcher. The authority has
 * already written the full rows and applied the ground/brew bag effects;
 * this path may project the rows and run only the ordinary non-debit effects.
 */
export async function commitAttributedShotCompletion(
	event: ShotCompletedEvent,
	ctx: ShotCompletionContext,
	coordinator: RecipeCaptureCoordinator,
	lease: RecipeCaptureLease,
	applyOutput: (output: CoreOutput) => void,
	active = getActiveShotStore().current,
	queue: (work: () => Promise<void>) => Promise<void> = (work) => work(),
	outage: (e: unknown) => void = (e) => { throw e; }
): Promise<boolean> {
	if (restoreFrozen()) throw new Error('Cannot capture a recipe during restore');
	let physicalCaptured = false;
	const meta = atShotStartMeta(active);
	const fallback = active?.dose ?? null;
	const fromMs = ctx.shotStartedAtMs === null ? null : ctx.shotStartedAtMs - CAPTURE_LEAD_MS;
	const toMs = ctx.lastNotificationAtMs ?? performance.now();
	const keepEffects = (record: StoredShot, effects: ShotEffects, libraryPermit?: RecipeCaptureLease, slice = true) => {
		if (effects.autoSave) {
			if (libraryPermit) libraryPermit.libraryEffect(() => autoSaveGrind(record));
			else autoSaveGrind(record);
		}
		if (effects.upload && ctx.runtime) {
			registerUploadBatch(record.id, autoUploadDestinations());
			ctx.runtime.runFork(pushShotToVisualizer(record.id));
			ctx.runtime.runFork(pushShotToDecent(record.id));
		}
		if (slice && fromMs !== null) void persistCaptureSlice(record, meta, fromMs, toMs, ctx.sliceJsonl);
	};
	const own = event.content.recipe_capture ?? null;
	await lease.drain({ ctx: captureContext(active), capture: own, content: event.content, fallbackDoseG: fallback }, fallback, async (kept) => {
		const { capture, physical, undo, emptied } = kept;
		// An earlier completion delivered now presents with its own facts.
		const shotEvent: ShotCompletedEvent = kept.completion === own || !kept.content ? event : { type: 'ShotCompleted', content: kept.content as ShotCompletedEvent['content'] };
		if (kept.unowned) {
			physicalCaptured = true;
			await presentUnownedShot(kept.unowned, kept.completion === own, ctx, lease, keepEffects);
			return;
		}
		if (!capture) return;
		const rows = capture.rows.map((r) => JSON.parse(r.row_json) as Record<string, unknown>);
		if (rows.length) await getHistoryStore().adoptRecipeCaptureRows(rows.map((r) => String(r.id)));
		for (const beanId of emptied) void promptBagEmpty(beanId);
		if (!physical) return;
		physicalCaptured = true;
		const dose = recordedDose(physical, active);
		const effectsInput: ShotEffectsInput = { disposition: undo ? ShotDisposition.DiscardAborted : ShotDisposition.Record, recordedHere: true, replay: false };
		const effects = shotEffects(effectsInput);
		countShotUpkeep(physical, dose, effects.debit);
		if (effects.webhook) fireShotWebhook(shotEvent, active, dose, ctx, String(physical.id), effectsInput);
		if (!undo) {
			const row = rows.find((r) => r.id === physical.id);
			const record = row && coerceStoredShot(row);
			if (record) keepEffects(record, effects, lease);
			return;
		}
		const id = String(physical.id);
		ctx.shotGrind?.release(id);
		let keeping = false;
		toast.action(`Aborted shot discarded (${(shotEvent.content.duration / 1000).toFixed(1)} s)`, 'Undo', () => {
			keeping = true;
			void queue(async () => {
				const result = await coordinator.exclusive((lease) => lease.keepDiscard(undo, { monoMs: Math.floor(performance.now()), wallMs: Date.now() }, fallback)).catch((e) => {
					// The core took the Undo even if its save failed: the app still hears it.
					if (e instanceof RecipeInputUnsaved) applyOutput((e.output as { output: CoreOutput }).output);
					throw e;
				});
				const kept = result.capture?.rows.map((r) => JSON.parse(r.row_json) as Record<string, unknown>) ??
					(result.ordinaryRowJson ? [JSON.parse(result.ordinaryRowJson) as Record<string, unknown>] : []);
				if (kept.length) await getHistoryStore().adoptRecipeCaptureRows(kept.map((r) => String(r.id)));
				const row = kept.find((r) => r.id === id);
				const record = row && coerceStoredShot(row);
				if (record) await coordinator.ordinaryLibraryEffect(() => {
					// Refresh the actual singleton used by autoSaveGrind, after the
					// authority row wait and under the new checked shared admission.
					getBeanStore().recipeCaptureFacts();
					ctx.shotGrind?.claim(id);
					keepEffects(record, effects);
				});
				applyOutput(result.output as CoreOutput);
			}).catch(() => toast.error('Cannot keep the discarded recipe shot')).finally(() => undo.free());
		}, 8000, 'info', { onDismiss: () => { if (!keeping) undo.free(); } });
	}).catch(outage);
	// A completion with a native identity is the inbox's, delivered or not.
	return own !== null || physicalCaptured;
}

/**
 * An unowned (claimless) shot the local recipe journal delivered: its row
 * and bag debit already landed. Only the kept-shot effects run here, from
 * the facts its envelope froze; the capture slice only for this
 * completion's own shot (`own`), whose capture window is the one in hand.
 * An aborted pull offers its Undo, which keeps the delivered row as an
 * ordinary write with fresh admission and no second debit.
 */
async function presentUnownedShot(
	unowned: UnownedDelivery,
	own: boolean,
	ctx: ShotCompletionContext,
	lease: RecipeCaptureLease,
	keepEffects: (record: StoredShot, effects: ShotEffects, libraryPermit?: RecipeCaptureLease, slice?: boolean) => void
): Promise<void> {
	const present = unowned.present as { shotJson: string; content: ShotCompletedEvent['content']; doseG: number | null; beanId: string | null; emptied: boolean };
	const shot = JSON.parse(present.shotJson) as Record<string, unknown>;
	const effectsInput: ShotEffectsInput = { disposition: ShotDisposition[present.content.disposition ?? 'Record'], recordedHere: true, replay: false };
	const effects = shotEffects(effectsInput);
	const event: ShotCompletedEvent = { type: 'ShotCompleted', content: present.content };
	const landed = [unowned, ...(unowned.then ?? [])].flatMap(({ rowJson }) => rowJson === null ? [] : [String((JSON.parse(rowJson) as { id: unknown }).id)]);
	if (landed.length) await getHistoryStore().adoptRecipeCaptureRows(landed);
	if (present.emptied && present.beanId) void promptBagEmpty(present.beanId);
	countShotUpkeep(shot, present.doseG, effects.debit);
	if (effects.webhook) fireShotWebhook(event, null, present.doseG, ctx, String(shot.id), effectsInput);
	const id = String(shot.id);
	if (!effects.offerUndo) {
		const record = coerceStoredShot(shot);
		if (record) keepEffects(record, effects, lease, own);
		return;
	}
	ctx.shotGrind?.release(id);
	toast.action(`Aborted shot discarded (${(present.content.duration / 1000).toFixed(1)} s)`, 'Undo', () => {
		const keep = () => {
			const record = getHistoryStore().recordCaptured(shot);
			if (!record) return;
			ctx.shotGrind?.claim(id);
			keepEffects(record, effects, undefined, own);
		};
		if (ctx.ordinaryLibraryEffect) void ctx.ordinaryLibraryEffect(keep).catch(() => toast.error('Cannot keep the discarded shot'));
		else keep();
	});
}

/** What a completed shot does (`de1_domain::shot_effects`, REVIEW-CORE M4). */
export function shotEffects(input: ShotEffectsInput): ShotEffects {
	return JSON.parse(shotEffectsJson(JSON.stringify(input))) as ShotEffects;
}

/**
 * The shower-screen and burr counters (`de1_domain::maintenance_apply`): a
 * shot whose dose was ground here counts once, its dose to the grinder it
 * was recorded with — the same rule as the bag debit.
 */
function countShotUpkeep(
	captured: Record<string, unknown> | null,
	dose: number | null,
	ground: boolean
): void {
	if (!ground || !captured) return;
	const grinderId = typeof captured.grinderId === 'string' ? captured.grinderId : null;
	getMaintenanceStore().recordShot(grinderId, dose);
}

/** The bag the core recorded on the shot (`bean.beanId`, frozen at shot start), or `null`. */
function recordedBeanId(captured: Record<string, unknown> | null): string | null {
	const bean = captured?.bean as { beanId?: string | null } | null | undefined;
	return bean?.beanId || null;
}

/** Keep a shot finished in a frozen tab; if that fails, the overlay offers it. */
function keepFrozenShot(captured: Record<string, unknown>, effects: ShotEffects, dose: number | null): void {
	// `live`: the reload debits and auto-saves it (a replay does neither).
	const kept = stashFrozenShot({ captured, beanId: recordedBeanId(captured), dose, live: effects.debit });
	if (!kept) freezeOverlay.keep(captured);
}

/**
 * Record the shots a frozen tab finished before it reloaded: the row, its
 * series, the bag debit and the uploads, as {@link commitShotCompletion}
 * would have. The raw capture is lost: IndexedDB was closed during the freeze.
 * The webhook isn't sent: it would arrive late, out of the shot's moment.
 * Not while this tab is frozen, as every write would be dropped: the shots
 * wait for a boot that isn't. Each is recorded before it's forgotten, and an
 * id history already has (a duplicated tab, a boot that stopped part-way) is
 * only forgotten.
 */
export async function commitFrozenShots(
	runtime: AppRuntime | null,
	locks: LockManagerLike | undefined = typeof navigator === 'undefined' ? undefined : navigator.locks
): Promise<void> {
	// Not loaded is not empty: an id the history holds would look new, and its
	// shot would be recorded, and its bag debited, twice. The stash waits.
	if (!(await getHistoryStore().readyWithin())) return;
	// Tabs reloading together each see the same stash: one at a time, so a
	// kept shot is recorded and uploaded once. Without Web Locks, as before.
	// Fenced (the recipe app's lease, a capture): asked again each time the
	// library is admitted, in this session (#1063 review 2.3).
	for (;;) {
		let fenced = false;
		if (!locks) fenced = !commitFrozenShotsNow(runtime);
		else {
			try {
				fenced = !(await locks.request(FROZEN_SHOTS_KEY, { mode: 'exclusive' }, () => commitFrozenShotsNow(runtime)));
			} catch {
				// The lock was refused (an opaque origin): the stash stays for a later boot.
				return;
			}
		}
		if (!fenced) return;
		await whenOrdinaryLibraryWritable();
	}
}

/** False when the library was fenced and the stash waits. */
function commitFrozenShotsNow(runtime: AppRuntime | null): boolean {
	if (restoreFrozen()) return true;
	if (!peekFrozenShots().length) return true;
	// Each row and its bag debit together, or neither (#1063 review 3): while
	// the recipe app's lease or a capture fences the library, the stash
	// waits. All of it runs in this one task, so no lease starts between.
	if (!ordinaryLibraryWritable()) return false;
	const done: unknown[] = [];
	for (const shot of peekFrozenShots()) {
		const id = shot.captured.id;
		if (typeof id === 'string' && getHistoryStore().get(id)) {
			done.push(id);
			continue;
		}
		const record = getHistoryStore().recordCaptured(shot.captured);
		done.push(id);
		if (!record) continue;
		getHistoryStore().setBagDebit(record.id, debitShotBag(shot.beanId, shot.dose, shot.live));
		countShotUpkeep(shot.captured, shot.dose, shot.live);
		if (shot.live) autoSaveGrind(record);
		if (runtime) {
			registerUploadBatch(record.id, autoUploadDestinations());
			runtime.runFork(pushShotToVisualizer(record.id));
			runtime.runFork(pushShotToDecent(record.id));
		}
	}
	dropFrozenShots(done);
	return true;
}

/**
 * The destinations an automatic push will actually try, by the same gates
 * the pushes apply (sync-readable, so the batch is declared before they run).
 */
function autoUploadDestinations(): string[] {
	const out: string[] = [];
	const cfg = readSyncConfig();
	if (directionPushes(cfg.direction.shots) && cfg.autoUpload && hasStoredVisualizerTokens() && !uploadsHeld(cfg)) {
		out.push('Visualizer');
	}
	const decent = readDecentAccount();
	if (isDecentLinked(decent) && decent.autoUpload && !decent.needsReauth) out.push('Decent');
	return out;
}

/**
 * The dose the core recorded — the Quick Controls dial when the DE1 ran the
 * dialled profile (review §2.3-6) — else the profile's. The bean debit and
 * the webhook use it, so they agree with the history row.
 */
function recordedDose(
	captured: Record<string, unknown> | null,
	activeShot: ActiveShotData | null
): number | null {
	const metadata = captured?.metadata as { dose?: number | null } | undefined;
	return metadata?.dose ?? activeShot?.dose ?? null;
}

/**
 * What only the shell knows about the shot that just completed — the core's
 * `ShotCaptureContext` (F10): the wall clock, the barista, the bean's tags (a
 * one-shot copy: a later edit to the bean's tags does NOT rewrite history)
 * and the machine. The bag, profile, grinder and grind are the core's own,
 * frozen at shot start from `setShotSelections` (REVIEW-CORE H3).
 */
export function captureContext(activeShot: ActiveShotData | null): ShotCaptureContext {
	const bean = activeShot?.bean ?? null;
	const liveBean = bean?.beanId ? getBeanStore().getBean(bean.beanId) : null;
	const settings = getSettingsStore().current;
	return {
		completedAt: Date.now(),
		barista: settings.baristaName?.trim() || undefined,
		tags: liveBean?.tags && liveBean.tags.length > 0 ? [...liveBean.tags] : undefined,
		// The DE1 this ran on — frozen here so a later upload (Decent shot
		// history, #84) carries the serial the server verifies, even after
		// the machine disconnects or another one is paired.
		machine: liveMachineIdentity() ?? undefined,
		// A replay's row carries the replay mark (#488 batch 6).
		replay: activeShot?.source === 'replay'
	};
}

/**
 * Auto-save (#488, Devices → Grinder "Save each shot's grind to its bag"):
 * a kept live shot with a bag saves its grind for that bag and grinder, as
 * Brew's Save would (a row added if missing, the star never changed). This
 * device recorded the shot, so it is the one that saves (review F8). A
 * message only when the value changed.
 */
export function autoSaveGrind(shot: StoredShot): void {
	const beanId = shot.bean?.beanId ?? null;
	if (!beanId) return;
	const library = getBeanStore();
	const bag = library.getBean(beanId);
	if (!bag) return;
	const raw = shot.metadata?.grinderSetting;
	const out = autoSaveShotGrind({
		enabled: getSettingsStore().current.grindAutoSave === true,
		recordedHere: true,
		shotBeanId: beanId,
		shotGrinderId: shot.grinderId ?? undefined,
		shotGrinderName: shot.grinderModel ?? undefined,
		shotGrind: raw == null ? undefined : String(raw),
		bag
	});
	if (!out?.changed) return;
	library.storeBagFromCore(out.bean);
	const grinder = shot.grinderId ? library.getGrinder(shot.grinderId) : null;
	const where = shot.grinderModel ? `${bag.name} · ${shot.grinderModel}` : bag.name;
	toast.info(`Grind ${formatGrind(String(raw), grinder?.scale ?? DEFAULT_GRIND_SCALE)} saved to ${where}`);
}

/**
 * The shot's bag change and its row's `bagDebit`, by the core's rule
 * (`shot_debit`, REVIEW-FINAL-2 MF1): with `debit` the dose comes off the bag
 * the shot recorded (`beanId`). The row records the grams taken, 0 with a bag
 * that wasn't debited (a replay, no dose, an empty or unheld bag), `null` for a
 * shot with no bag.
 */
function debitShotBag(beanId: string | null, dose: number | null, debit: boolean): number | null {
	const out = getBeanStore().shotDebit(beanId, dose, debit);
	if (out.emptied && beanId) void promptBagEmpty(beanId);
	return out.bagDebit ?? null;
}

/**
 * The `shotCompleted` webhook (gated by the user's settings inside
 * `fireWebhook`), and the same shot for MQTT's `shot` topic (#828), which the
 * core publishes once per `shotId`.
 */
function fireShotWebhook(
	event: ShotCompletedEvent,
	activeShot: ActiveShotData | null,
	dose: number | null,
	ctx: ShotCompletionContext,
	shotId: string | null,
	effectsInput: ShotEffectsInput
): void {
	const { snapshot, fireWebhook } = ctx;
	const finalWeight = event.content.final_weight ?? null;
	// Core-owned ratio math (review #42) — same guard rule as the history
	// stats (`de1_domain::brew_ratio`: positive dose, finite quotient).
	const brewRatio =
		finalWeight !== null && dose !== null ? (brew_ratio(dose, finalWeight) ?? null) : null;
	const profiles = getProfileStore();
	const activeProfile = profiles.activeId ? profiles.get(profiles.activeId) : undefined;
	const profileName = activeShot?.profileName ?? snapshot.activeProfileName;
	fireWebhook('shotCompleted', {
		profileName,
		profileId: activeProfile?.id ?? null,
		duration: event.content.duration,
		finalWeight,
		peakPressure: event.content.peak_pressure ?? null,
		peakTemp: event.content.peak_temp ?? null,
		brewRatio
	});
	if (shotId !== null && shotId.length > 0) {
		ctx.mqttShot?.({
			id: shotId,
			effects: effectsInput,
			endedAt: new Date().toISOString(),
			profile: profileName ?? undefined,
			doseG: dose ?? undefined,
			yieldG: finalWeight ?? undefined,
			durationS: Number.isFinite(event.content.duration) ? event.content.duration / 1000 : undefined,
			ratio: brewRatio ?? undefined
		});
	}
}

/**
 * Slice the core's rolling buffer over `[fromMs, toMs]`, parse the JSONL
 * back into `CaptureEntry[]`, append the at-shot-start META line, and
 * persist under the shot's id. Replayed shots go through the same path —
 * the bytes the core re-recorded match the bytes we fed in.
 */
async function persistCaptureSlice(
	shot: StoredShot,
	activeMeta: ShotStartContext,
	fromMs: number,
	toMs: number,
	sliceJsonl: (fromMs: number, toMs: number) => Promise<string>
): Promise<void> {
	const shotId = shot.id;
	const shotMeta = buildAtShotStartMeta(toMs, shot, activeMeta);
	const jsonl = await sliceJsonl(fromMs, toMs);
	if (!jsonl) {
		return;
	}
	// GEN3: parse per-line so ONE malformed JSONL line can't throw out of the
	// whole function (it's `void`-ed at the call site, which would silently cost
	// the shot its entire replay capture) — skip the bad line and keep the rest.
	const entries: CaptureEntry[] = [];
	for (const line of jsonl.split('\n')) {
		if (line.length === 0) continue;
		try {
			entries.push(JSON.parse(line) as CaptureEntry);
		} catch (err) {
			console.warn('[capture gate] skipping malformed capture line', { shotId, err });
		}
	}
	if (shotMeta) entries.push(shotMeta);
	// Off: no new capture (a new shot isn't pinned, so it would only be pruned).
	if (entries.length > 0 && readCaptureKeep(() => true) !== 'off') {
		// GEN3: surface a rejected `put` instead of dropping it on the floor.
		void getCaptureStore()
			.put(shotId, entries)
			// Then the oldest past the limit go, pinned shots' spared.
			.then(() => pruneCaptures(getHistoryStore()))
			.catch((err) => console.warn('[capture gate] failed to persist capture', { shotId, err }));
	}
}

/**
 * The at-shot-start context the active shot holds: the profile name and
 * the Quick Sheet values. Read at the completion, before the store clears.
 */
function atShotStartMeta(active: ActiveShotData | null): ShotStartContext {
	const meta: ShotStartContext = {};
	if (!active) return meta;
	if (active.profileName) meta.profileName = active.profileName;
	const brewParams = active.brewParams;
	if (brewParams) {
		meta.yieldTarget = brewParams.yieldTarget;
		meta.brewTemp = brewParams.brewTemp;
		meta.preinfuseTarget = brewParams.preinfuseTarget;
		meta.stopOnWeight = brewParams.stopOnWeight;
		meta.autoTare = brewParams.autoTare;
	}
	return meta;
}

/**
 * The shot-context META `CaptureEntry` appended after the core's
 * connect-phase META prelude: the core's `shot_capture_context` (#872), the
 * line Android writes too. Two META lines is intentional: the core's is
 * wire-side identity the replay driver needs BEFORE the bytes that follow;
 * this one is the shot's context, which a replay hands back to the core as
 * its selections (REVIEW-CORE H3). `foldMeta` in `lib/replay/capture.ts`
 * merges both onto one `ReplayMeta` view. Null when there's nothing to say,
 * or when the core can't read the shot.
 */
export function buildAtShotStartMeta(tMs: number, shot: StoredShot, atStart: ShotStartContext): CaptureEntry | null {
	try {
		const out = shotCaptureContextJson(
			JSON.stringify({ shot, atStart, tMs: Math.max(0, Math.round(tMs)) })
		);
		return JSON.parse(out) as CaptureEntry | null;
	} catch (err) {
		console.warn('[capture gate] no shot-context line', { shotId: shot.id, err });
		return null;
	}
}

/** Every failure `ShotSync.uploadShot` can surface. */
type ShotPushError =
	| NetworkError
	| HttpStatusError
	| NotAuthenticatedError
	| TokenRefreshFailedError
	| VisualizerPremiumGatedError
	| VisualizerNotFoundError
	| ShotWithoutSeriesError
	| ShotReplayError
	| ResponseDecodeError;

/**
 * Whether a `ShotSync.uploadShot` failure is worth a time-based retry — the
 * shared core policy (`de1_domain::VisualizerCallError::is_recoverable`):
 * transport / 5xx / 408 / 429 are recoverable; auth / premium / not-found /
 * decode (and the free-plan daily quota 422) need user action or a new day.
 */
function isRecoverable(e: ShotPushError): boolean {
	return isRecoverableCallError(e);
}

/** Human-readable one-liner for the sync-log entry / queued retry. */
function describePushError(e: ShotPushError): string {
	switch (e._tag) {
		case 'HttpStatusError':
			return describeRefusal(e) ?? `HTTP ${e.status}: ${e.body ?? ''}`.trim();
		case 'NetworkError':
			return `Network error: ${e.cause instanceof Error ? e.cause.message : String(e.cause)}`;
		case 'VisualizerPremiumGatedError':
			return 'Premium subscription required for writes.';
		case 'VisualizerNotFoundError':
			return `Visualizer row not found: ${e.visualizerId}`;
		case 'NotAuthenticatedError':
			return 'Not signed in to Visualizer.';
		case 'TokenRefreshFailedError':
			return 'Visualizer session expired.';
		case 'ResponseDecodeError':
			return 'Unexpected Visualizer response.';
		case 'ShotWithoutSeriesError':
			return 'This shot has no telemetry to upload.';
		case 'ShotReplayError':
			return REPLAY_NOT_UPLOADED;
	}
}

/**
 * Fire-and-forget Visualizer shot push as an Effect (T-22), gated on the user's
 * shot sync direction + the `visualizerAutoUpload` setting. `ShotSync.uploadShot`
 * does the authenticated POST + soft follow-up PATCH; on success it binds the
 * returned id + logs the push.
 *
 * Recoverable failures route through the persistent retry queue; auth / premium
 * / not-found / decode bypass it (the user has to fix something). Because this
 * runs *on the app runtime* — not across the Promise boundary — the classifier
 * + log see the original `Data.TaggedError`s directly via `catch`, retiring
 * the `isRecoverableUploadError` string-`_tag` probe the boundary forced (R-05).
 *
 * The error channel is `never`: every failure is caught here (queued and/or
 * logged), so the orchestrator's `runFork` stays a clean detached fire.
 */
export function pushShotToVisualizer(
	shotId: string,
	opts?: { manual?: boolean }
): Effect.Effect<void, never, ShotSync | UploadQueue> {
	return Effect.gen(function* () {
		// Manual or not: nothing goes to an account this device can't name.
		if (uploadsHeld()) {
			reportUploadOutcome(shotId, 'Visualizer', { kind: 'skipped', message: ACCOUNT_HELD_NOTICE });
			return;
		}
		// A MANUAL push (the History detail's Upload / Re-upload action) skips
		// the auto-upload gates: the caller already gated on connected + push
		// direction, and the auto-upload pref must not veto an explicit tap.
		if (!opts?.manual) {
			const config = readSyncConfig();
			if (!directionPushes(config.direction.shots) || !config.autoUpload) {
				reportUploadOutcome(shotId, 'Visualizer', { kind: 'skipped', message: 'Auto-upload is off' });
				return;
			}
			// Not signed in, or the stored session can no longer be read (the
			// card then offers Sign in): skip quietly instead of an auth-failure
			// toast on every shot.
			if (!hasStoredVisualizerTokens()) {
				reportUploadOutcome(shotId, 'Visualizer', { kind: 'skipped', message: 'Not signed in to Visualizer' });
				return;
			}
		}
		// Not loaded is not gone: the queue sends it once the rows are in.
		if (!(yield* Effect.promise(() => getHistoryStore().seriesReady()))) {
			if (!getHistoryStore().loaded) {
				yield* (yield* UploadQueue).enqueue({ entity: 'shot', id: shotId, op: 'create', error: 'Shot history is still loading.' });
				reportUploadOutcome(shotId, 'Visualizer', { kind: 'queued' });
				return;
			}
		}
		// Whole: a row past the view is held without its samples (#310).
		// A read that fails queues the upload for a retry, rather than end
		// this fiber: nothing goes without its curve.
		const read = yield* Effect.promise(() =>
			getHistoryStore()
				.loadShot(shotId)
				.then(
					(s) => ({ ok: true as const, s }),
					() => ({ ok: false as const })
				)
		);
		if (!read.ok) {
			yield* (yield* UploadQueue).enqueue({ entity: 'shot', id: shotId, op: 'create', error: 'The shot couldn’t be read.' });
			reportUploadOutcome(shotId, 'Visualizer', { kind: 'queued' });
			return;
		}
		const shot = read.s;
		if (!shot) {
			reportUploadOutcome(shotId, 'Visualizer', { kind: 'skipped', message: 'Shot not found' });
			return;
		}
		// Brew Log rows (issue #10) never reach Visualizer — auto or manual.
		if (isBrewLog(shot)) {
			reportUploadOutcome(shotId, 'Visualizer', { kind: 'skipped', message: 'Brew Log entries stay on this device' });
			return;
		}

		const shotSync = yield* ShotSync;
		const queue = yield* UploadQueue;
		const name = shot.profileName ?? 'Shot';

		yield* shotSync.uploadShot(shot).pipe(
			Effect.flatMap(({ visualizerId }) =>
				Effect.sync(() => {
					getHistoryStore().bindVisualizerId(shotId, visualizerId);
					appendSyncLog({ direction: 'push', entity: 'shot', id: shotId, name, at: Date.now() });
					// Confirm the push (issue #44 follow-up): auto-uploads used
					// to succeed invisibly. One toast per shot across every
					// destination — see `upload-toast`.
					reportUploadOutcome(shotId, 'Visualizer', { kind: 'uploaded' });
				})
			),
			Effect.catch((e) =>
				Effect.gen(function* () {
					const queued = isRecoverable(e);
					if (queued) {
						yield* queue.enqueue({
							entity: 'shot',
							id: shotId,
							op: 'create',
							error: describePushError(e),
							...(isRateLimited(e) ? { delayMs: retryDelayMs(e, 0) } : {})
						});
					}
					// The free-plan daily cap: not queued (the shot stays unsynced,
					// so the next backlog pass uploads it) — say so plainly.
					const limit = quotaLimit(e);
					appendSyncLog({
						direction: 'skip',
						entity: 'shot',
						id: shotId,
						name,
						at: Date.now(),
						error: describePushError(e)
					});
					// A silent miss reads as "synced" — surface it. Recoverable
					// failures are queued, so name the retry.
					reportUploadOutcome(
						shotId,
						'Visualizer',
						queued
							? { kind: 'queued' }
							: { kind: 'failed', message: limit != null ? quotaNotice(limit) : describePushError(e) }
					);
				})
			)
		);
	});
}
