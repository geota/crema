/**
 * The screensaver's appearance on this display (SS3, #841): background,
 * slideshow, night hours, overlays and corner. Android's `SaverPrefs`
 * (`saver/appearance.json` in `noBackupFilesDir`): device-local and not
 * relayed, and of it only the headlines are in a backup (`feeds.svelte.ts`). "Screensaver after" and "Wake machine with
 * screensaver" are settings (`#lib/settings`), as on Android.
 */
import type { SaverPlace } from '#lib/core/crema-core.js';
import { readStore, writeStore } from '#lib/utils/storage.js';

export type SaverBackground = 'clock' | 'photos' | 'black';
export type SaverCorner = 'bottomLeft' | 'bottomRight' | 'topLeft' | 'topRight';

/**
 * A feed the person added (#1368). `url` can hold a secret token: it is in
 * this store and in backups, and never goes into a log, a notice or the page,
 * which name the feed or its `host`. `key` is what its reading is filed under.
 */
export interface SaverFeed {
	readonly key: string;
	readonly url: string;
	readonly host: string;
	readonly name: string;
}

export interface SaverPrefs {
	readonly background: SaverBackground;
	/** Seconds per photo: 10, 30, 60 or 300. */
	readonly everySeconds: number;
	/** Letterbox (true) or centre crop (false). */
	readonly fit: boolean;
	/** Photo brightness, percent (1 to 100). */
	readonly brightness: number;
	readonly nightOn: boolean;
	/** Night hours, minutes of the day. */
	readonly nightStart: number;
	readonly nightEnd: number;
	readonly clockOn: boolean;
	readonly machineOn: boolean;
	readonly beansOn: boolean;
	readonly lastShotOn: boolean;
	/** Off without a place, so nothing is asked before one is chosen (#1368). */
	readonly weatherOn: boolean;
	readonly weatherPlace: SaverPlace | null;
	readonly headlinesOn: boolean;
	/** Wikipedia's own switch, under `headlinesOn`. */
	readonly wikipediaOn: boolean;
	/** Headlines at a time, 1 to 3. */
	readonly headlinesAtOnce: number;
	readonly feeds: readonly SaverFeed[];
	readonly corner: SaverCorner;
}

export const SAVER_EVERY_SECONDS: readonly number[] = [10, 30, 60, 300];
const BACKGROUNDS: readonly SaverBackground[] = ['clock', 'photos', 'black'];
const CORNERS: readonly SaverCorner[] = ['bottomLeft', 'bottomRight', 'topLeft', 'topRight'];

export const DEFAULT_SAVER_PREFS: SaverPrefs = Object.freeze({
	background: 'clock',
	everySeconds: 30,
	fit: false,
	brightness: 70,
	nightOn: true,
	nightStart: 22 * 60,
	nightEnd: 6 * 60,
	clockOn: true,
	machineOn: true,
	beansOn: false,
	lastShotOn: false,
	weatherOn: false,
	weatherPlace: null,
	headlinesOn: false,
	wikipediaOn: true,
	headlinesAtOnce: 1,
	feeds: [],
	corner: 'bottomLeft'
});

/** The localStorage key. `crema.`-prefixed, so a factory reset removes it. */
export const SAVER_PREFS_KEY = 'crema.saver.appearance.v1';

function minuteOfDay(v: unknown, fallback: number): number {
	return typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= 1439 ? v : fallback;
}

function bool(v: unknown, fallback: boolean): boolean {
	return typeof v === 'boolean' ? v : fallback;
}

function placeOf(v: unknown): SaverPlace | null {
	if (v === null || typeof v !== 'object') return null;
	const { name, label, latitude, longitude } = v as Record<string, unknown>;
	const within = (n: unknown, max: number): n is number => typeof n === 'number' && Math.abs(n) <= max;
	if (typeof name !== 'string' || typeof label !== 'string' || !within(latitude, 90) || !within(longitude, 180)) return null;
	return { name, label, latitude, longitude };
}

function feedOf(v: unknown): SaverFeed | null {
	if (v === null || typeof v !== 'object') return null;
	const { key, url, host, name } = v as Record<string, unknown>;
	if (typeof key !== 'string' || typeof url !== 'string' || typeof host !== 'string' || typeof name !== 'string') return null;
	return url.startsWith('https://') ? { key, url, host, name } : null;
}

/** Any stored value, read field by field; anything unknown is the default
 *  (Android's `normalized`). */
export function saverPrefsOf(raw: unknown): SaverPrefs {
	const d = DEFAULT_SAVER_PREFS;
	if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) return d;
	const r = raw as Record<string, unknown>;
	const brightness = typeof r.brightness === 'number' && Number.isFinite(r.brightness)
		? Math.min(100, Math.max(1, Math.round(r.brightness)))
		: d.brightness;
	const weatherPlace = placeOf(r.weatherPlace);
	return {
		background: BACKGROUNDS.includes(r.background as SaverBackground) ? (r.background as SaverBackground) : d.background,
		everySeconds: SAVER_EVERY_SECONDS.includes(r.everySeconds as number) ? (r.everySeconds as number) : d.everySeconds,
		fit: bool(r.fit, d.fit),
		brightness,
		nightOn: bool(r.nightOn, d.nightOn),
		nightStart: minuteOfDay(r.nightStart, d.nightStart),
		nightEnd: minuteOfDay(r.nightEnd, d.nightEnd),
		clockOn: bool(r.clockOn, d.clockOn),
		machineOn: bool(r.machineOn, d.machineOn),
		beansOn: bool(r.beansOn, d.beansOn),
		lastShotOn: bool(r.lastShotOn, d.lastShotOn),
		weatherOn: weatherPlace !== null && bool(r.weatherOn, d.weatherOn),
		weatherPlace,
		headlinesOn: bool(r.headlinesOn, d.headlinesOn),
		wikipediaOn: bool(r.wikipediaOn, d.wikipediaOn),
		headlinesAtOnce: Number.isInteger(r.headlinesAtOnce) ? Math.min(3, Math.max(1, r.headlinesAtOnce as number)) : d.headlinesAtOnce,
		feeds: Array.isArray(r.feeds) ? r.feeds.map(feedOf).filter((f) => f !== null) : d.feeds,
		corner: CORNERS.includes(r.corner as SaverCorner) ? (r.corner as SaverCorner) : d.corner
	};
}

/** The display's saver appearance, reactive. */
export class SaverPrefsStore {
	current = $state.raw<SaverPrefs>(DEFAULT_SAVER_PREFS);

	constructor() {
		const read = readStore<unknown>(SAVER_PREFS_KEY, { what: 'screensaver appearance' });
		this.current = saverPrefsOf(read.kind === 'loaded' ? read.value : null);
	}

	/** Change some fields and save. Whether they were stored. */
	update(change: Partial<SaverPrefs>): boolean {
		const next = saverPrefsOf({ ...this.current, ...change });
		this.current = next;
		return writeStore(SAVER_PREFS_KEY, next) === 'ok';
	}
}

let store: SaverPrefsStore | null = null;

/** The one store for this tab. */
export function getSaverPrefs(): SaverPrefsStore {
	store ??= new SaverPrefsStore();
	return store;
}

/** Test seam: forget the store so the next read loads again. */
export function resetSaverPrefsForTest(): void {
	store = null;
}
