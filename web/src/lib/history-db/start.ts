/**
 * `#lib/history-db/start.js` — the app's history store (#310 PLAN W1). The
 * shell starts it at boot; nothing reads it yet (W2 does). This build is
 * stage 1: the owner's Worker keeps `history-index.db` in `crema-index`, and
 * never installs `crema-db`.
 *
 * Where a browser has no Worker, `BroadcastChannel` or Web Locks it doesn't
 * start, and the history stays on the P3 store, as on a browser without OPFS
 * sync access handles (owner question 5).
 */
import type { LockManagerLike } from './ports.js';
import type { ChannelLike } from './ports.js';
import { HistoryDbClient, type PageEvents, type WorkerLike } from './client.js';
import { HISTORY_JOURNAL } from './journal.js';
import { INDEX_FILE } from './names.js';
import { NO_FLIP, chooseStage, type StageChoice } from './stage.js';
import { dbFileName, generationOf, writeMarker } from './marker.js';
import { findHistory, isNewer, opfsRecords } from './authority.js';
import { serviceWorkerWindowCount } from '#lib/pwa/window-count.js';
import { HistoryDb } from '#lib/history/history-db.js';
import { idbDetails } from '#lib/history-source/details.js';
import type { Stage2 } from '#lib/history/store.svelte.js';
import { unavailableClient } from '#lib/history/sqlite-rows.js';

/**
 * Whether this build may flip to stage 2 and boot on it (#310 W5): the
 * history store writes `history.db` on stage 2 (`sqlite-rows.ts`). Turned on
 * in a commit of its own, so it can be reverted alone.
 */
export const HISTORY_FLIP_ENABLED = true;

let client: HistoryDbClient | null = null;

let moved: (client: HistoryDbClient) => void = () => {};
/** `f` gets the client of the new file after a recovery, before the history store does (#1375). */
export function onHistoryDbMoved(f: (client: HistoryDbClient) => void): void {
	moved = f;
}

function supported(): boolean {
	return (
		typeof Worker !== 'undefined' &&
		typeof BroadcastChannel !== 'undefined' &&
		typeof navigator !== 'undefined' &&
		!!navigator.locks
	);
}

function pageEvents(): PageEvents {
	return {
		addEventListener(type, listener) {
			(type === 'visibilitychange' ? document : window).addEventListener(type, listener as EventListener);
		},
		removeEventListener(type, listener) {
			(type === 'visibilitychange' ? document : window).removeEventListener(type, listener as EventListener);
		},
		visibility: () => document.visibilityState
	};
}

export interface StartOptions {
	/** Attributed recovery must not trigger a legacy-to-stage-2 flip. */
	existingAuthorityOnly?: boolean;
}

const makeWorker = (): WorkerLike =>
	new Worker(new URL('./worker.ts', import.meta.url), {
		type: 'module',
		name: 'crema-history-db'
	}) as unknown as WorkerLike;

const channel = (name: string) => new BroadcastChannel(name) as unknown as ChannelLike;

/** A client of `choice`'s stage and file. */
function clientFor(choice: Pick<StageChoice, 'stage' | 'target' | 'expect'>): HistoryDbClient {
	return new HistoryDbClient({
		stage: choice.stage,
		expect: choice.expect,
		target: choice.target,
		build: __APP_VERSION__,
		makeWorker,
		channel,
		locks: navigator.locks as unknown as LockManagerLike,
		storage: localStorage,
		events: pageEvents()
	});
}

/** Starts this tab's history store, once. Null where the browser can't run it, or until the staged boot chose. */
export function startHistoryDb(opts: StartOptions = {}): HistoryDbClient | null {
	if (stagedBootActive()) {
		void bootHistoryDb(opts);
		return client;
	}
	if (client || !supported()) return client;
	client = clientFor({
		stage: 1,
		expect: { role: 'index', file: INDEX_FILE },
		target: { pool: 'index', generation: 0, file: INDEX_FILE, role: 'index', create: true, journal: HISTORY_JOURNAL }
	});
	client.start();
	return client;
}

/** Whether this tab boots through `stage.ts` (#310 W5): the flag is on and the browser can run the store. */
export function stagedBootActive(): boolean {
	return HISTORY_FLIP_ENABLED && supported();
}

/** What this tab's staged boot chose; no client when which file is the history couldn't be told. */
export interface HistoryBoot {
	client: HistoryDbClient | null;
	choice: StageChoice;
}

let booting: Promise<HistoryBoot | null> | null = null;
/** {@link stopHistoryDb} ran: no new client from here. */
let stopped = false;

/**
 * W5's boot, once per tab: the stage this tab runs on, flipping first when it
 * may (`stage.ts`), then the client for it. Whoever asks first starts it, the
 * shell or the history store; the shell's options are used when it asks
 * first (it always does in the app).
 */
export function bootHistoryDb(opts: StartOptions = {}): Promise<HistoryBoot | null> {
	if (!stagedBootActive()) return Promise.resolve(null);
	booting ??= (async () => {
		const choice = await choose(!opts.existingAuthorityOnly);
		// The truth couldn't be told this boot: no client, the store is unavailable (REVIEW-473).
		// Stopped meanwhile: a factory reset removes what this found.
		if (choice.unavailable || stopped) return { client: null, choice };
		client = clientFor(choice);
		client.start();
		return { client, choice };
	})();
	return booting;
}

function choose(allowFlip: boolean): Promise<StageChoice> {
	return chooseStage({
		storage: localStorage,
		locks: navigator.locks as unknown as LockManagerLike,
		records: opfsRecords(),
		// `vite dev` has no service worker, so it counts its own window only.
		windowCount: () => (import.meta.env.DEV ? Promise.resolve(1) : serviceWorkerWindowCount()),
		makeWorker,
		channel,
		now: () => Date.now(),
		build: __APP_VERSION__,
		journal: HISTORY_JOURNAL,
		allowFlip,
		log: (line) => console.info(`history-stage: ${line}`)
	});
}

/**
 * Look for the history again, where the boot couldn't tell which file it is
 * (#1343). It never makes one, as this page's shots wait for the one there is:
 * with none there, for certain, the answer is {@link NO_FLIP} and this page's
 * store stays as it is; the next start makes it.
 */
export async function searchHistoryAgain(): Promise<HistoryBoot | null> {
	const booted = await bootHistoryDb();
	if (!booted?.choice.unavailable || stopped) return booted;
	const choice = await choose(false);
	// Stopped meanwhile: a factory reset removes what this found.
	if (stopped || choice.unavailable) return booted;
	if (choice.stage !== 2) return choice.reason === NO_FLIP ? { client: null, choice } : booted;
	client = clientFor(choice);
	client.start();
	booting = Promise.resolve({ client, choice });
	moved(client);
	return booting;
}

/**
 * For the history store (`HistoryStoreOptions.stage2`): stage 2's client and
 * details once this tab's boot chose stage 2, or null on stage 1. The
 * details are written without `crema-history`'s `meta`, which is the old copy
 * after the flip (rule 3).
 */
export async function historyStage(): Promise<Stage2 | null> {
	return stage2Of(await bootHistoryDb());
}

/** {@link historyStage} of `booted`. */
export function stage2Of(booted: HistoryBoot | null): Stage2 | null {
	if (!booted || booted.choice.stage !== 2) return null;
	return {
		// Stage 2 with its truth unknown this boot: the store is unavailable, shots to the journal.
		client: booted.client ?? unavailableClient(booted.choice.unavailable ?? 'unknown'),
		details: idbDetails(new HistoryDb({ expectExisting: () => true }), { bump: false }),
		storage: localStorage,
		restage: restageHistoryDb
	};
}

/**
 * After a recovery into `history-<n>.db` (S9, W5c): moves this tab's client to
 * the file the records name (`authority.ts`; the owner published it), or null
 * when they name none newer than this tab's. The old client lets the database
 * go first, so the new one's Worker takes it.
 */
export async function restageHistoryDb(): Promise<Stage2 | null> {
	const booted = await bootHistoryDb();
	if (!booted || booted.choice.stage !== 2) throw new Error('not on stage 2');
	const { target } = booted.choice;
	const found = await findHistory(localStorage, opfsRecords());
	if (found.kind !== 'history') throw new Error("can't tell which file is the history");
	const { generation, poolGeneration } = found.id;
	if (!isNewer(found.id, { poolGeneration: target.generation, generation: generationOf(target.file) ?? 0 })) return null;
	try {
		writeMarker(localStorage, { state: 'done', generation, poolGeneration, at: Date.now() });
	} catch {
		// A copy: the next start corrects it from the durable records.
	}
	const choice: StageChoice = {
		...booted.choice,
		reason: 'recovered',
		unavailable: undefined,
		target: { ...target, generation: poolGeneration, file: dbFileName(generation) },
		expect: { role: 'authority', file: dbFileName(generation), generation: poolGeneration }
	};
	await client?.stop();
	client = clientFor(choice);
	client.start();
	booting = Promise.resolve({ client, choice });
	moved(client);
	return stage2Of({ client, choice });
}

/** This tab's history store, if it started. */
export function historyDb(): HistoryDbClient | null {
	return client;
}

/**
 * For a factory reset (S10): close, pause and release, and never take the
 * database again in this tab. Safe to call when it never started.
 */
export async function stopHistoryDb(): Promise<void> {
	stopped = true;
	await client?.stop();
}
