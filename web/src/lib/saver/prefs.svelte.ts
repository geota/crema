/**
 * The screensaver's appearance on this display (SS3, #841): background,
 * slideshow, night hours, overlays and corner. Android's `SaverPrefs`
 * (`saver/appearance.json` in `noBackupFilesDir`): device-local, never in a
 * backup (D1), and not relayed. "Screensaver after" and "Wake machine with
 * screensaver" are settings (`#lib/settings`), as on Android.
 */
import type { SaverPlace } from '#lib/core/crema-core.js';
import { readStore, writeStore } from '#lib/utils/storage.js';

export type SaverBackground = 'clock' | 'photos' | 'black';
export type SaverCorner = 'bottomLeft' | 'bottomRight' | 'topLeft' | 'topRight';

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

	/** Change some fields and save. */
	update(change: Partial<SaverPrefs>): void {
		const next = saverPrefsOf({ ...this.current, ...change });
		this.current = next;
		writeStore(SAVER_PREFS_KEY, next);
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
