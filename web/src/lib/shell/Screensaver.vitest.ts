/**
 * The web saver (SS3, #841): only a tap dismisses it. A drag, a cancelled
 * press, or the tab going away mid-press is not a tap (#1077). The card shows
 * the core's lines; night hours fall back to the dim clock; photos show from
 * the folder.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type ComponentProps } from 'svelte';
import { SaverTone, SaverWeatherIcon, type SaverPlace, type SaverWeatherLine } from '#lib/core/crema-core.js';
import { DEFAULT_SAVER_PREFS, type SaverPrefs } from '#lib/saver/prefs.svelte.js';
import type { SaverFolderState, SaverPhoto, SaverPhotoSource } from '#lib/saver/photo-types.js';
import Screensaver from './Screensaver.svelte';

let component: ReturnType<typeof mount> | null = null;

afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	vi.useRealTimers();
});

/** Noon on a day, local time. */
const NOON = new Date(2026, 5, 1, 12, 0).getTime();

function render(opts: { prefs?: Partial<SaverPrefs>; wall?: number; idle?: number; photos?: SaverPhotoSource; weather?: SaverWeatherLine; keepWeather?: (place: SaverPlace) => () => void; more?: Partial<ComponentProps<typeof Screensaver>> } = {}) {
	const onTap = vi.fn();
	const target = document.createElement('div');
	document.body.appendChild(target);
	component = mount(Screensaver, {
		target,
		props: {
			prefs: { ...DEFAULT_SAVER_PREFS, ...opts.prefs },
			shownAt: 0,
			idleMs: () => opts.idle ?? 60_000,
			overlay: () => ({
				machine: [{ text: 'Asleep · tap to wake', tone: SaverTone.Normal }],
				bean: null,
				lastShot: 'Last shot 8:04 · 36 g · 29 s',
				weather: opts.weather ?? null
			}),
			photos: opts.photos ?? null,
			onTap,
			keepWeather: opts.keepWeather,
			now: () => 1_000,
			wallNow: () => opts.wall ?? NOON,
			...opts.more
		}
	});
	flushSync();
	const saver = target.querySelector<HTMLElement>('[aria-label="Dismiss screensaver"]')!;
	return { target, saver, onTap };
}

function pointer(el: HTMLElement, type: string, x: number, y: number, id = 1): void {
	const e = new Event(type, { bubbles: true, cancelable: true }) as Event & Record<string, unknown>;
	Object.assign(e, { pointerId: id, clientX: x, clientY: y });
	el.dispatchEvent(e);
}

describe('dismissing the saver', () => {
	it('a tap dismisses it', () => {
		const { saver, onTap } = render();
		pointer(saver, 'pointerdown', 100, 100);
		pointer(saver, 'pointerup', 102, 101);
		saver.click();
		expect(onTap).toHaveBeenCalledTimes(1);
	});

	it('a drag does not', () => {
		const { saver, onTap } = render();
		pointer(saver, 'pointerdown', 100, 100);
		pointer(saver, 'pointermove', 100, 180);
		pointer(saver, 'pointerup', 100, 180);
		saver.click();
		expect(onTap).not.toHaveBeenCalled();
	});

	it('a press the browser cancels, or the tab going away mid-press, does not', () => {
		const { saver, onTap } = render();
		pointer(saver, 'pointerdown', 100, 100);
		pointer(saver, 'pointercancel', 100, 100);
		saver.click();
		pointer(saver, 'pointerdown', 100, 100);
		Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
		document.dispatchEvent(new Event('visibilitychange'));
		saver.click();
		Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
		pointer(saver, 'pointerdown', 100, 100);
		window.dispatchEvent(new Event('blur'));
		saver.click();
		expect(onTap).not.toHaveBeenCalled();
	});

	it('a click with no press on the saver (a synthetic one) does not', () => {
		const { saver, onTap } = render();
		saver.click();
		expect(onTap).not.toHaveBeenCalled();
	});

	it('Enter or Space dismisses it for keyboard and screen-reader users', () => {
		const { saver, onTap } = render();
		expect(document.activeElement).toBe(saver);
		saver.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
		saver.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
		saver.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		expect(onTap).toHaveBeenCalledTimes(2);
	});
});

describe('the card', () => {
	it("shows the clock, the core's machine line and the optional rows that are on", () => {
		const { target } = render({ prefs: { lastShotOn: true } });
		expect(target.textContent).toContain('Asleep · tap to wake');
		expect(target.textContent).toContain('Last shot 8:04');
		expect(target.querySelector('.clock')).not.toBeNull();
		const off = render({ prefs: { lastShotOn: false, machineOn: false, clockOn: false } });
		expect(off.target.textContent).not.toContain('Last shot');
		expect(off.target.textContent).not.toContain('Asleep');
		expect(off.target.querySelector('.clock')).toBeNull();
	});

	it('Black at noon sits in its corner; night hours fall back to the dim clock', () => {
		const day = render({ prefs: { background: 'black' } });
		expect(day.saver.dataset.background).toBe('black');
		expect(day.target.querySelector('.place.bottomLeft')).not.toBeNull();
		const night = render({ prefs: { background: 'black' }, wall: new Date(2026, 5, 1, 23, 30).getTime() });
		expect(night.saver.dataset.background).toBe('clock');
		expect(night.target.querySelector('.place.center')).not.toBeNull();
		const idle = render({ prefs: { background: 'black' }, idle: 2 * 60 * 60_000 });
		expect(idle.saver.dataset.background).toBe('clock');
	});
});

describe('photos', () => {
	function source(photos: SaverPhoto[], image: (p: SaverPhoto) => Blob | null): SaverPhotoSource & { read: [string, boolean][] } {
		const read: [string, boolean][] = [];
		const folder: SaverFolderState = { kind: 'ready', name: 'Pictures/Crema', live: true, photos, total: photos.length, checkedAtMs: NOON };
		return {
			folder,
			read,
			refresh: async () => {},
			image: async (p) => image(p),
			markRead: (p, ok) => read.push([p.key, ok])
		};
	}
	const photo = (n: number): SaverPhoto => ({ key: `k${n}`, name: `photo-0${n}.jpg`, lastModified: n });

	it('shows a photo from the folder under the pill, skipping one that will not read', async () => {
		URL.createObjectURL = vi.fn(() => 'blob:saver-1');
		URL.revokeObjectURL = vi.fn();
		const src = source([photo(2), photo(1)], (p) => (p.key === 'k2' ? null : new Blob(['x'], { type: 'image/webp' })));
		const { target } = render({ prefs: { background: 'photos' }, photos: src });
		await vi.waitFor(() => expect(target.querySelector('img.photo')).not.toBeNull());
		expect(target.querySelector('img.photo')?.getAttribute('src')).toBe('blob:saver-1');
		expect(src.read).toEqual([['k2', false], ['k1', true]]);
		expect(target.querySelector('.card.pill')).not.toBeNull();
	});

	it('an empty folder shows the clock', () => {
		const { target, saver } = render({ prefs: { background: 'photos' }, photos: source([], () => null) });
		expect(saver.dataset.background).toBe('photos');
		expect(target.querySelector('img.photo')).toBeNull();
		expect(target.querySelector('.place.center')).not.toBeNull();
	});
});

describe('weather (#1368)', () => {
	const weatherPlace = { name: 'Lisbon', label: 'Lisbon, Portugal', latitude: 38.72, longitude: -9.14 };
	const weather = { text: '14° light rain · 17° / 9°', icon: SaverWeatherIcon.Rain, credit: 'weather: Open-Meteo.com' };
	const on = { weatherOn: true, weatherPlace };

	it('shows its row with a glyph and the credit, only while on', () => {
		const shown = render({ prefs: on, weather }).target;
		expect(shown.textContent).toContain(weather.text);
		expect(shown.textContent).toContain(weather.credit);
		expect(shown.querySelector('.row svg')).not.toBeNull();
		if (component) unmount(component);
		component = null;
		expect(render({ prefs: { weatherPlace }, weather }).target.textContent).not.toContain('14°');
	});

	it('is kept fresh while the saver is seen, and not off, behind the dim clock or in a hidden tab', () => {
		const stop = vi.fn();
		const keepWeather = vi.fn(() => stop);
		const next = (opts: Parameters<typeof render>[0]) => {
			if (component) unmount(component);
			component = null;
			keepWeather.mockClear();
			stop.mockClear();
			render({ ...opts, keepWeather });
		};
		next({ prefs: { weatherPlace } });
		expect(keepWeather).not.toHaveBeenCalled();
		next({ prefs: on, wall: new Date(2026, 5, 1, 23, 0).getTime() });
		expect(keepWeather).not.toHaveBeenCalled();
		next({ prefs: on });
		expect(keepWeather).toHaveBeenCalledExactlyOnceWith(weatherPlace);
		const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
		document.dispatchEvent(new Event('visibilitychange'));
		flushSync();
		expect(stop).toHaveBeenCalledTimes(1);
		visibility.mockRestore();
		document.dispatchEvent(new Event('visibilitychange'));
		flushSync();
		expect(keepWeather).toHaveBeenCalledTimes(2);
	});
});

describe('headlines (#1368)', () => {
	const feeds = [{ key: 'key-1', url: 'https://feeds.example.org/', host: 'feeds.example.org', name: 'Coffee notes' }];
	const on = { headlinesOn: true, feeds };
	const headlines = vi.fn((_rotation: number, count: number) =>
		Array.from({ length: Math.max(0, count) }, (_, i) => ({ text: `Headline ${i + 1}`, source: 'Coffee notes · your feed' }))
	);
	const room = window.innerHeight;
	afterEach(() => {
		window.innerHeight = room;
	});

	it('shows as many as asked for, each with its source, and fewer on a short screen', () => {
		const shown = render({ prefs: { ...on, headlinesAtOnce: 3 }, more: { headlines } }).target;
		expect(shown.querySelectorAll('.headline')).toHaveLength(3);
		expect(shown.querySelector('.headline')!.textContent).toBe('Headline 1 Coffee notes · your feed');
		expect(shown.querySelector('a')).toBeNull();
		window.innerHeight = 260;
		window.dispatchEvent(new Event('resize'));
		flushSync();
		expect(shown.querySelectorAll('.headline')).toHaveLength(1);
		if (component) unmount(component);
		component = null;
		expect(render({ prefs: { feeds }, more: { headlines } }).target.querySelector('.headline')).toBeNull();
	});

	it('is kept fresh while the saver is seen, and not off, behind the dim clock or in a hidden tab', () => {
		vi.useFakeTimers();
		const stop = vi.fn();
		const keepHeadlines = vi.fn(() => stop);
		const next = (opts: Parameters<typeof render>[0]) => {
			if (component) unmount(component);
			component = null;
			keepHeadlines.mockClear();
			stop.mockClear();
			render({ ...opts, more: { headlines, keepHeadlines } });
		};
		next({ prefs: { feeds } });
		expect(keepHeadlines).not.toHaveBeenCalled();
		next({ prefs: on, wall: new Date(2026, 5, 1, 23, 0).getTime() });
		expect(keepHeadlines).not.toHaveBeenCalled();
		next({ prefs: on });
		expect(keepHeadlines).toHaveBeenCalledExactlyOnceWith({ wikipediaOn: true, feeds });
		// The card's own 10 s tick doesn't start the reads again.
		vi.advanceTimersByTime(60_000);
		flushSync();
		expect(keepHeadlines).toHaveBeenCalledTimes(1);
		const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
		document.dispatchEvent(new Event('visibilitychange'));
		flushSync();
		expect(stop).toHaveBeenCalledTimes(1);
		visibility.mockRestore();
	});
});
