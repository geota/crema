/**
 * `#lib/visualizer/sync-config.js` — persisted per-entity sync direction +
 * cadence settings.
 *
 * One unified shape replaces the bean-only `crema.beans.sync.v1` config
 * with `crema.visualizer.sync.v1`. The old key is read once on first
 * load for migration, then tombstoned after a release.
 *
 * Each of beans / roasters / shots has its own direction selector
 * (`off`, `backup`, `pull`, `two-way`) and its own `lastSyncAt`
 * timestamp. The directions are the only gate on background pushes (#614:
 * the old `autoSync` switch gated nothing and is gone); manual "Sync now"
 * always works.
 */

import { readJson, writeJson } from '#lib/utils/storage.js';
import type { RemoteDeleteInput, ShotPushInput, VisualizerSyncPrefs } from '#lib/core/crema-core.js';
import {
	canDeleteRemoteJson,
	canPushShotsJson,
	directionPulls as wasmDirectionPulls,
	directionPushes as wasmDirectionPushes,
	uploadsHeld as wasmUploadsHeld
} from '#lib/wasm/de1_wasm.js';

/** A core predicate, or `fallback` when the core isn't loaded (it never throws once it is). */
function core<T>(call: () => T, fallback: T): T {
	try {
		return call();
	} catch {
		return fallback;
	}
}

/** New unified persistence key. */
const SYNC_KEY = 'crema.visualizer.sync.v1';
/** Legacy app-settings key — the four upload-option prefs used to live here. */
const SETTINGS_KEY = 'crema.settings.v1';
/** Legacy bean-only key — read once for migration, then tombstoned. */
const LEGACY_BEAN_KEY = 'crema.beans.sync.v1';

/** One direction per entity. */
export type SyncDirection = 'off' | 'backup' | 'pull' | 'two-way';

/** A single sync-log entry surfaced in the Sync UI. */
export interface SyncLogEntry {
	/** Where it went — absent means Visualizer (entries predate the field). */
	destination?: 'visualizer' | 'decent';
	direction: 'push' | 'pull' | 'skip' | 'delete';
	entity: 'shot' | 'bean' | 'roaster';
	id: string;
	name: string;
	at: number;
	error?: string;
}

export interface VisualizerSyncConfig {
	/** Auto-upload a finished shot to Visualizer as it completes (the shot-
	 *  completion push gate). Was the app-settings `visualizerAutoUpload`. */
	autoUpload: boolean;
	/** Default privacy for uploaded shots. Was the app-settings `visualizerPrivacy`. */
	privacy: 'public' | 'unlisted' | 'private';
	/** Send the profile JSON alongside each shot. Was `visualizerIncludeProfile`. */
	includeProfile: boolean;
	/** Send tasting notes alongside each shot. Was `visualizerIncludeNotes`. */
	includeNotes: boolean;
	direction: {
		beans: SyncDirection;
		roasters: SyncDirection;
		shots: SyncDirection;
	};
	lastSyncAt: {
		beans: number | null;
		roasters: number | null;
		shots: number | null;
	};
	/**
	 * Incremental pull cursor for shots (unix ms); `null` pulls everything.
	 * Advanced ONLY by a successful pull — never by a push. A single cursor
	 * shared with the push path silently starved the pull: pushing (incl. the
	 * default `backup` direction) jumped the cursor to "now", so the next pull
	 * skipped every pre-existing remote shot and reported "No new shots".
	 */
	shotPullCursor: number | null;
	/**
	 * Which cursor `shotPullCursor` is. `null`: one from before row versions,
	 * which passed rows a pull never applied (#328), so the next pull walks the
	 * whole account once, taking bound rows at or below it as applied. `1`:
	 * the server's clock, moved only by a complete run.
	 */
	pullCursorEpoch: number | null;
	/**
	 * The account this device's cursor, marks and queue belong to. It outlives a
	 * sign-out, so a sign-in as someone else is noticed; a factory reset clears it.
	 */
	syncAccountId: string | null;
	/** Signed in, but `/me` hasn't said as whom. Nothing moves until it does. */
	accountUnconfirmed: boolean;
	/** Signed in as a different account: uploads wait for the user's answer. */
	accountChangeAsk: boolean;
	/**
	 * Shots completed before this (unix ms) stay off the account: the user said
	 * no when asked. New shots flow, so uploads can't stay held for good.
	 */
	uploadExcludedBefore: number | null;
	/** The server ended the session: signed out, and Settings asks to sign in again. */
	needsReconnect: boolean;
	/** Cached premium-status flag. `null` until probed. */
	premium: boolean | null;
	/** Recent sync log — capped at 20 entries, newest first. */
	log: SyncLogEntry[];
}

const MAX_LOG_ENTRIES = 20;

export const DEFAULT_SYNC_CONFIG: VisualizerSyncConfig = {
	autoUpload: true,
	privacy: 'unlisted',
	includeProfile: true,
	includeNotes: false,
	direction: {
		beans: 'two-way',
		roasters: 'two-way',
		shots: 'backup'
	},
	lastSyncAt: { beans: null, roasters: null, shots: null },
	shotPullCursor: null,
	pullCursorEpoch: null,
	syncAccountId: null,
	accountUnconfirmed: false,
	accountChangeAsk: false,
	uploadExcludedBefore: null,
	needsReconnect: false,
	premium: null,
	log: []
};

interface LegacyBeanSyncShape {
	lastSyncAt?: number | null;
	premium?: boolean | null;
}

function migrateFromLegacy(legacy: LegacyBeanSyncShape): VisualizerSyncConfig {
	return {
		...DEFAULT_SYNC_CONFIG,
		premium: legacy?.premium ?? null,
		lastSyncAt: {
			beans: legacy?.lastSyncAt ?? null,
			roasters: legacy?.lastSyncAt ?? null,
			shots: null
		}
	};
}

/**
 * One-shot migration: the four upload-option prefs (`autoUpload`, `privacy`,
 * `includeProfile`, `includeNotes`) used to live in the app Settings store
 * (`crema.settings.v1`). When a pre-unification config lacks them, pull the
 * persisted Settings values across (defaults if absent) and persist once so
 * later reads are self-contained. Race-free: reads the raw Settings localStorage
 * directly (those keys ride along untouched until this runs), never the store.
 */
function migrateUploadOptions(raw: Partial<VisualizerSyncConfig>): VisualizerSyncConfig {
	const s = readJson<Record<string, unknown>>(SETTINGS_KEY, {});
	const migrated: VisualizerSyncConfig = {
		...DEFAULT_SYNC_CONFIG,
		...raw,
		autoUpload:
			typeof s.visualizerAutoUpload === 'boolean'
				? s.visualizerAutoUpload
				: DEFAULT_SYNC_CONFIG.autoUpload,
		privacy:
			(s.visualizerPrivacy as VisualizerSyncConfig['privacy']) ?? DEFAULT_SYNC_CONFIG.privacy,
		includeProfile:
			typeof s.visualizerIncludeProfile === 'boolean'
				? s.visualizerIncludeProfile
				: DEFAULT_SYNC_CONFIG.includeProfile,
		includeNotes:
			typeof s.visualizerIncludeNotes === 'boolean'
				? s.visualizerIncludeNotes
				: DEFAULT_SYNC_CONFIG.includeNotes,
		direction: { ...DEFAULT_SYNC_CONFIG.direction, ...(raw.direction ?? {}) },
		lastSyncAt: { ...DEFAULT_SYNC_CONFIG.lastSyncAt, ...(raw.lastSyncAt ?? {}) },
		log: Array.isArray(raw.log) ? raw.log.slice(0, MAX_LOG_ENTRIES) : []
	};
	writeJson(SYNC_KEY, migrated);
	return migrated;
}

/**
 * Read the persisted sync config, migrating the legacy bean-only shape and the
 * Settings-resident upload options on first load. Always returns a
 * fully-populated record; missing fields fall back to the default.
 */
export function readSyncConfig(): VisualizerSyncConfig {
	const raw = readJson<Partial<VisualizerSyncConfig> | null>(SYNC_KEY, null);
	if (!raw || typeof raw !== 'object') {
		const legacy = readJson<LegacyBeanSyncShape | null>(LEGACY_BEAN_KEY, null);
		if (legacy && typeof legacy === 'object') {
			const migrated = migrateFromLegacy(legacy);
			writeSyncConfig(migrated);
			return migrated;
		}
		return DEFAULT_SYNC_CONFIG;
	}
	// Pull the four upload options across from app Settings the first time this
	// config predates the unification (detected on the RAW value, before the
	// default-fill below would mask the gap).
	if (raw.autoUpload === undefined) return migrateUploadOptions(raw);
	// Fill in any missing fields from the default — defensive deserialize. A
	// config from before #614 still carries `autoSync`: dropped.
	const kept: Partial<VisualizerSyncConfig> & { autoSync?: unknown } = { ...raw };
	delete kept.autoSync;
	return {
		...DEFAULT_SYNC_CONFIG,
		...kept,
		direction: { ...DEFAULT_SYNC_CONFIG.direction, ...(raw.direction ?? {}) },
		lastSyncAt: { ...DEFAULT_SYNC_CONFIG.lastSyncAt, ...(raw.lastSyncAt ?? {}) },
		log: Array.isArray(raw.log) ? raw.log.slice(0, MAX_LOG_ENTRIES) : []
	};
}

/** Replace the persisted config wholesale. */
export function writeSyncConfig(config: VisualizerSyncConfig): void {
	writeJson(SYNC_KEY, config);
	for (const cb of listeners) cb(config);
}

/** Patch-merge the persisted config. */
export function updateSyncConfig(patch: Partial<VisualizerSyncConfig>): VisualizerSyncConfig {
	const next = { ...readSyncConfig(), ...patch };
	writeSyncConfig(next);
	return next;
}

/**
 * In-tab change subscription. Every `writeSyncConfig` / `updateSyncConfig` /
 * `appendSyncLog` / `clearSyncLog` call fans out to subscribers — sections
 * that hold a `$state` snapshot can refresh themselves when another part of
 * the app mutates the config (e.g. Sharing's Test handler probing the
 * premium tier).
 */
type SyncConfigListener = (config: VisualizerSyncConfig) => void;
const listeners = new Set<SyncConfigListener>();

export function onSyncConfigChange(cb: SyncConfigListener): () => void {
	listeners.add(cb);
	return () => {
		listeners.delete(cb);
	};
}

/** Append a sync-log entry, capped at {@link MAX_LOG_ENTRIES}. */
export function appendSyncLog(entry: SyncLogEntry): void {
	const config = readSyncConfig();
	const log = [entry, ...config.log].slice(0, MAX_LOG_ENTRIES);
	writeSyncConfig({ ...config, log });
}

/** Reset the sync log. */
export function clearSyncLog(): void {
	const config = readSyncConfig();
	writeSyncConfig({ ...config, log: [] });
}

/**
 * Nothing goes up until the account is known and any change of it is
 * answered: the core's `uploads_held` (#628), the rule Android reads too.
 */
export function uploadsHeld(config: VisualizerSyncConfig = readSyncConfig()): boolean {
	// Unloaded core: held, so nothing goes up on a guess.
	return core(() => wasmUploadsHeld(config.accountUnconfirmed, config.accountChangeAsk), true);
}

/** The user kept this shot off the account signed in now. */
export function excludedFromUpload(
	shot: { completedAt: number },
	config: VisualizerSyncConfig = readSyncConfig()
): boolean {
	return config.uploadExcludedBefore !== null && shot.completedAt < config.uploadExcludedBefore;
}

/** Does this direction include push? The core's `direction_pushes` (#628). */
export function directionPushes(d: SyncDirection): boolean {
	return core(() => wasmDirectionPushes(d), false);
}

/** Does this direction include pull? The core's `direction_pulls` (#628). */
export function directionPulls(d: SyncDirection): boolean {
	return core(() => wasmDirectionPulls(d), false);
}

/**
 * Whether shots may go up to Visualizer now (#628): signed in (`connected`),
 * the shots direction pushes and uploads aren't held. The core's
 * `can_push_shots`; a failed core call pushes nothing.
 */
export function canPushShots(connected: boolean, config: VisualizerSyncConfig = readSyncConfig()): boolean {
	try {
		const input: ShotPushInput = {
			signedIn: connected,
			shotsDirection: config.direction.shots,
			hold: { accountUnconfirmed: config.accountUnconfirmed, accountChangeAsk: config.accountChangeAsk }
		};
		return JSON.parse(canPushShotsJson(JSON.stringify(input))) === true;
	} catch {
		return false;
	}
}

/**
 * Whether "Delete on Visualizer too" is offered for a shot (#628): shots can
 * go up ({@link canPushShots}) and the shot has a Visualizer id or a pending
 * upload. The core's `can_delete_remote`, the rule Android reads too; a
 * failed core call offers nothing.
 */
export function canDeleteRemote(
	connected: boolean,
	shot: { hasRemoteId: boolean; uploadPending: boolean },
	config: VisualizerSyncConfig = readSyncConfig()
): boolean {
	try {
		const input: RemoteDeleteInput = {
			push: {
				signedIn: connected,
				shotsDirection: config.direction.shots,
				hold: { accountUnconfirmed: config.accountUnconfirmed, accountChangeAsk: config.accountChangeAsk }
			},
			hasRemoteId: shot.hasRemoteId,
			uploadPending: shot.uploadPending
		};
		return JSON.parse(canDeleteRemoteJson(JSON.stringify(input))) === true;
	} catch {
		return false;
	}
}

/**
 * Project the persisted config to the shared cross-shell {@link VisualizerSyncPrefs}
 * shape — the seven user preferences a whole-app backup carries. Runtime/device
 * state (cursors, premium cache, log, lastSyncAt) is deliberately excluded.
 */
export function visualizerSyncPrefs(): VisualizerSyncPrefs {
	return syncPrefsOf(readSyncConfig());
}

/** Whether `p` are a fresh install's preferences ({@link DEFAULT_SYNC_CONFIG}'s). */
export function visualizerSyncPrefsAreDefault(p: VisualizerSyncPrefs): boolean {
	return JSON.stringify(p) === JSON.stringify(syncPrefsOf(DEFAULT_SYNC_CONFIG));
}

function syncPrefsOf(c: VisualizerSyncConfig): VisualizerSyncPrefs {
	return {
		autoUpload: c.autoUpload,
		privacy: c.privacy,
		includeProfile: c.includeProfile,
		includeNotes: c.includeNotes,
		shotsDirection: c.direction.shots,
		beansDirection: c.direction.beans,
		roastersDirection: c.direction.roasters
	};
}

/**
 * Apply restored {@link VisualizerSyncPrefs} (from a whole-app backup) into the
 * persisted config — the shared shape both shells serialise identically, so a
 * bundle from either device applies here verbatim. Tokens / runtime state are
 * never in the bundle.
 */
export function applyVisualizerSyncPrefs(p: VisualizerSyncPrefs): void {
	// Forward-compat: tolerate a partial blob (an older backup predating a field)
	// by filling any missing field from the canonical defaults.
	const d = DEFAULT_SYNC_CONFIG;
	updateSyncConfig({
		autoUpload: p.autoUpload ?? d.autoUpload,
		privacy: (p.privacy ?? d.privacy) as VisualizerSyncConfig['privacy'],
		includeProfile: p.includeProfile ?? d.includeProfile,
		includeNotes: p.includeNotes ?? d.includeNotes,
		direction: {
			beans: (p.beansDirection ?? d.direction.beans) as SyncDirection,
			roasters: (p.roastersDirection ?? d.direction.roasters) as SyncDirection,
			shots: (p.shotsDirection ?? d.direction.shots) as SyncDirection
		}
	});
}
