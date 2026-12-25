/** Weather on the saver (#1368), against a fake Open-Meteo: no test reaches the real one. */
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import SaverWeatherRow from '#lib/components/settings/SaverWeatherRow.svelte';
import { saverClockText } from './overlay.js';
import { SaverPrefsStore } from './prefs.svelte.js';
import { SAVER_WEATHER_KEY, SaverWeatherStore } from './weather.svelte.js';

const MIN = 60_000;
const lisbon = { name: 'Lisbon', label: 'Lisbon, Portugal', latitude: 38.72, longitude: -9.14 };
const porto = { name: 'Porto', label: 'Porto, Portugal', latitude: 41.15, longitude: -8.61 };
const forecast = (temp: number) =>
	JSON.stringify({ current: { temperature_2m: temp, weather_code: 61, is_day: 1 }, daily: { temperature_2m_max: [17], temperature_2m_min: [9] } });

let reply: () => string;
let prefs: SaverPrefsStore;
let weather: SaverWeatherStore;
const server = vi.fn<typeof fetch>(async () => new Response(reply()));
const asked = (n: number) => new URL(String(server.mock.calls[n][0]));
const stops: (() => void)[] = [];
const keep = (place = lisbon) => {
	const stop = weather.keepFresh(place);
	stops.push(stop);
	return stop;
};
const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);

beforeAll(initTestWasm);
beforeEach(() => {
	vi.useFakeTimers({ now: 1_800_000_000_000 });
	localStorage.clear();
	server.mockClear();
	reply = () => forecast(14);
	prefs = new SaverPrefsStore();
	weather = new SaverWeatherStore({ fetch: server, prefs });
});
let row: ReturnType<typeof mount> | null = null;
afterEach(() => {
	for (const stop of stops.splice(0)) stop();
	if (row) void unmount(row);
	row = null;
	document.body.innerHTML = '';
	vi.useRealTimers();
});

it('asks once every 30 min, with the rounded position and nothing more', async () => {
	weather.choose(lisbon);
	const stop = keep();
	await pass(0);
	expect(weather.line('C')?.text).toBe('14° light rain · 17° / 9°');
	expect(weather.line('F')?.text).toBe('57° light rain · 63° / 48°');
	expect(asked(0).host).toBe('api.open-meteo.com');
	expect([...asked(0).searchParams.keys()].sort()).toEqual(['current', 'daily', 'forecast_days', 'latitude', 'longitude', 'timezone']);
	expect(asked(0).searchParams.get('latitude')).toBe('38.72');
	expect(server.mock.calls[0][1]).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer' });

	// The saver goes and comes back within the 30 min.
	stop();
	keep();
	await pass(30 * MIN - 1);
	expect(server).toHaveBeenCalledTimes(1);
	reply = () => forecast(15);
	await pass(1);
	expect(server).toHaveBeenCalledTimes(2);
	expect(weather.line('C')?.text).toMatch(/^15°/);
});

it('asks nothing once the saver stops it', async () => {
	weather.choose(lisbon);
	keep()();
	await pass(120 * MIN);
	expect(server).not.toHaveBeenCalled();
});

it('keeps the last value for 3 h with its time, and tries again every 5 min', async () => {
	weather.choose(lisbon);
	keep();
	await pass(0);
	const readAt = Date.now();
	reply = () => { throw new TypeError('no network'); };
	await pass(30 * MIN);
	await pass(5 * MIN);
	expect(server).toHaveBeenCalledTimes(3);
	await pass(145 * MIN);
	expect(weather.line('C')?.text).toBe(`14° · ${saverClockText(readAt)}`);
	await pass(1);
	expect(weather.line('C')).toBeNull();
	reply = () => forecast(16);
	await pass(5 * MIN);
	expect(weather.line('C')?.text).toMatch(/^16°/);
});

it('a failing service is asked once in 5 min, also after the saver goes and comes back', async () => {
	weather.choose(lisbon);
	reply = () => { throw new TypeError('no network'); };
	for (let i = 0; i < 4; i++) {
		const stop = keep();
		await pass(MIN);
		stop();
	}
	expect(server).toHaveBeenCalledTimes(1);
	keep();
	await pass(MIN);
	expect(server).toHaveBeenCalledTimes(2);
});

it('changes nothing on a reply it can’t read', async () => {
	weather.choose(lisbon);
	keep();
	await pass(0);
	const kept = weather.current;
	for (const bad of ['<html>not here</html>', '{}', forecast(20) + ' '.repeat(300 * 1024)]) {
		reply = () => bad;
		await pass(30 * MIN);
		expect(weather.current).toEqual(kept);
	}
});

it('the reading comes back after a reload, and goes with its place', async () => {
	weather.choose(lisbon);
	keep()();
	keep();
	await pass(0);
	prefs = new SaverPrefsStore();
	weather = new SaverWeatherStore({ fetch: server, prefs });
	expect(prefs.current).toMatchObject({ weatherOn: true, weatherPlace: lisbon });
	expect(weather.line('C')?.text).toMatch(/^14°/);
	weather.choose(porto);
	expect(weather.current).toBeNull();
	weather.forget();
	expect(prefs.current).toMatchObject({ weatherOn: false, weatherPlace: null });
	expect(localStorage.getItem(SAVER_WEATHER_KEY)).toBe('null');
});

it('a damaged stored reading is asked for again', async () => {
	localStorage.setItem(SAVER_WEATHER_KEY, '{"tempC":"warm"}');
	weather = new SaverWeatherStore({ fetch: server, prefs });
	weather.choose(lisbon);
	keep();
	await pass(0);
	expect(weather.line('C')?.text).toMatch(/^14°/);
});

it('Settings: on needs a place; a search finds one, Use turns it on, Remove forgets it', async () => {
	const target = document.body.appendChild(document.createElement('div'));
	row = mount(SaverWeatherRow, { target, props: { prefs, weather } });
	flushSync();
	const click = (text: string) => {
		[...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === text)!.click();
		flushSync();
	};
	const search = async (name: string) => {
		const input = target.querySelector('input')!;
		input.value = name;
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		target.querySelector('form')!.requestSubmit();
		await pass(0);
		flushSync();
	};
	target.querySelector<HTMLButtonElement>('[aria-label="Weather"]')!.click();
	flushSync();
	expect(prefs.current.weatherOn).toBe(false);
	expect(server).not.toHaveBeenCalled();

	reply = () => { throw new TypeError('no network'); };
	await search('Lisbon');
	expect(target.textContent).toContain('Couldn’t reach Open-Meteo');
	reply = () => '{}';
	await search('Nowhere');
	expect(target.textContent).toContain('No place found with that name.');
	reply = () => JSON.stringify({ results: [{ name: 'Lisbon', latitude: 38.71667, longitude: -9.13933, country: 'Portugal' }] });
	await search('Lisbon');
	expect(asked(2).searchParams.get('name')).toBe('Lisbon');
	expect(target.textContent).toContain('38.72, −9.14');
	click('Use');
	expect(prefs.current).toMatchObject({ weatherOn: true, weatherPlace: lisbon });
	expect(target.textContent).toContain('Weather · Lisbon');
	click('Change');
	click('Remove');
	expect(prefs.current).toMatchObject({ weatherOn: false, weatherPlace: null });
});
