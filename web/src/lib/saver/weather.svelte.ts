/**
 * Weather on the screensaver (#1368, D4): Open-Meteo, asked by this page
 * itself. The core writes the URLs, reads the replies and says when a reading
 * is due (`saver_weather.rs`, with the non-commercial terms); this carries
 * them and keeps the last reading. Android's `SaverWeatherSource` and
 * `SaverController.keepWeather`.
 *
 * The place is in the saver's appearance (`prefs.svelte.ts`). It and the
 * reading are this display's own, never in a backup.
 */
import type { SaverPlace, SaverWeather, SaverWeatherLine } from '#lib/core/crema-core.js';
import { readStore, writeStore } from '#lib/utils/storage.js';
import {
	saverPlacesJson,
	saverPlaceSearchUrlJson,
	saverWeatherDueMsJson,
	saverWeatherJson,
	saverWeatherLineJson,
	saverWeatherUrlJson
} from '#lib/wasm/de1_wasm.js';
import { saverClockText } from './overlay.js';
import { getSaverPrefs, type SaverPrefsStore } from './prefs.svelte.js';
import { saverWritesStopped } from './saver-writes.js';

/** The last reading. `crema.`-prefixed, so a factory reset removes it. */
export const SAVER_WEATHER_KEY = 'crema.saver.weather.v1';

/** After a failed fetch; a good one waits for the core's refresh time. */
const RETRY_MS = 5 * 60_000;
/** The least wait after a good fetch, whatever the core answers. */
const MIN_WAIT_MS = 60_000;
const TIMEOUT_MS = 60_000;

export interface SaverWeatherDeps {
	fetch?: typeof fetch;
	now?: () => number;
	prefs?: SaverPrefsStore;
}

/** `ms`, or until `signal` stops it. */
function wait(ms: number, signal: AbortSignal): Promise<void> {
	return new Promise((resolve) => {
		if (signal.aborted) return resolve();
		const done = () => {
			clearTimeout(timer);
			signal.removeEventListener('abort', done);
			resolve();
		};
		const timer = setTimeout(done, ms);
		signal.addEventListener('abort', done);
	});
}

export class SaverWeatherStore {
	/** The last reading, perhaps old: the core says whether it still shows. */
	current = $state.raw<SaverWeather | null>(null);
	readonly #fetch: typeof fetch;
	readonly #now: () => number;
	readonly #prefs: SaverPrefsStore;

	constructor(deps: SaverWeatherDeps = {}) {
		this.#fetch = deps.fetch ?? ((...args) => fetch(...args));
		this.#now = deps.now ?? (() => Date.now());
		this.#prefs = deps.prefs ?? getSaverPrefs();
		const read = readStore<SaverWeather | null>(SAVER_WEATHER_KEY, { what: 'screensaver weather' });
		this.current = read.kind === 'loaded' ? read.value : null;
	}

	/** The reply's text, or null: no network, a refusal, or `signal` stopped it. */
	async #get(url: string, signal?: AbortSignal): Promise<string | null> {
		const stop = new AbortController();
		const abort = () => stop.abort();
		const timer = setTimeout(abort, TIMEOUT_MS);
		signal?.addEventListener('abort', abort);
		try {
			const response = await this.#fetch(url, { signal: stop.signal, credentials: 'omit', referrerPolicy: 'no-referrer', cache: 'no-store' });
			return response.ok ? await response.text() : null;
		} catch {
			return null;
		} finally {
			clearTimeout(timer);
			signal?.removeEventListener('abort', abort);
		}
	}

	/** The places with that name; empty when there is none, null when it couldn't be asked. */
	async places(name: string): Promise<SaverPlace[] | null> {
		const url = JSON.parse(saverPlaceSearchUrlJson(JSON.stringify(name))) as string | null;
		if (url === null) return [];
		const reply = await this.#get(url);
		return reply === null ? null : (JSON.parse(saverPlacesJson(JSON.stringify(reply))) as SaverPlace[] | null);
	}

	/** Weather for `place`, on from now. Another place's reading goes. */
	choose(place: SaverPlace): void {
		const old = this.#prefs.current.weatherPlace;
		if (old?.latitude !== place.latitude || old.longitude !== place.longitude) this.#keep(null);
		this.#prefs.update({ weatherPlace: place, weatherOn: true });
	}

	/** Forget the place, and its reading with it. */
	forget(): void {
		this.#keep(null);
		this.#prefs.update({ weatherPlace: null, weatherOn: false });
	}

	#keep(reading: SaverWeather | null): void {
		this.current = reading;
		// A copy for the next start only: the row works without it.
		if (!saverWritesStopped()) writeStore(SAVER_WEATHER_KEY, reading, false);
	}

	/** Milliseconds until `place` is asked for again; 0 is now. */
	#dueMs(place: SaverPlace): number {
		try {
			return Number(saverWeatherDueMsJson(JSON.stringify({ weather: this.current, place, nowUnixMs: Math.floor(this.#now()) })));
		} catch {
			// A stored reading the core can't read: ask for a new one.
			return 0;
		}
	}

	async #read(place: SaverPlace, signal: AbortSignal): Promise<SaverWeather | null> {
		try {
			const url = JSON.parse(saverWeatherUrlJson(JSON.stringify(place))) as string | null;
			const reply = url === null ? null : await this.#get(url, signal);
			if (reply === null) return null;
			return JSON.parse(saverWeatherJson(JSON.stringify({ reply, place, atUnixMs: Math.floor(this.#now()) }))) as SaverWeather | null;
		} catch {
			return null;
		}
	}

	/**
	 * Keep `place`'s reading fresh until the returned function is called: the
	 * saver does while it is up and not dimmed. A failure keeps the last
	 * reading and tries again later.
	 */
	keepFresh(place: SaverPlace): () => void {
		const stop = new AbortController();
		const { signal } = stop;
		void (async () => {
			await wait(this.#dueMs(place), signal);
			while (!signal.aborted) {
				const reading = await this.#read(place, signal);
				if (signal.aborted) return;
				if (reading) this.#keep(reading);
				await wait(reading ? Math.max(MIN_WAIT_MS, this.#dueMs(place)) : RETRY_MS, signal);
			}
		})();
		return () => stop.abort();
	}

	/** The card's row at the store's time, or null: no place, or nothing fit to show. */
	line(tempUnit: string): SaverWeatherLine | null {
		const weather = this.current;
		const place = this.#prefs.current.weatherPlace;
		if (!weather || !place) return null;
		try {
			return JSON.parse(
				saverWeatherLineJson(
					JSON.stringify({
						weather,
						place,
						fahrenheit: tempUnit === 'F',
						readAt: saverClockText(weather.atUnixMs),
						nowUnixMs: Math.floor(this.#now())
					})
				)
			) as SaverWeatherLine | null;
		} catch {
			return null;
		}
	}
}

let store: SaverWeatherStore | null = null;

/** The one store for this tab. */
export function getSaverWeather(): SaverWeatherStore {
	store ??= new SaverWeatherStore();
	return store;
}
