/** Headlines on the saver (#1368), against fake sites: no test reaches a real one. */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { saverWikipediaKey } from '#lib/wasm/de1_wasm.js';
import SaverHeadlineRows from '#lib/components/settings/SaverHeadlineRows.svelte';
import { SAVER_HEADLINES_KEY, SaverFeedsStore, type SaverFeedCheck } from './feeds.svelte.js';
import { saverClockText } from './overlay.js';
import { SAVER_PREFS_KEY, SaverPrefsStore } from './prefs.svelte.js';
import { resumeSaverWritesForTest, stopSaverWrites } from './saver-writes.js';

const MIN = 60_000;
const SECRET = 'synthetic-secret-token';
const NOTES = `https://feeds.example.org/notes.xml?key=${SECRET}`;
const OTHER = 'https://other.example.org/feed.json';
const WIKI = 'https://api.wikimedia.org/';
const rss = (name: string, ...titles: string[]) =>
	`<rss version="2.0"><channel><title>${name}</title>${titles.map((t) => `<item><title>${t}</title></item>`).join('')}</channel></rss>`;
const blocked = () => {
	throw new TypeError(`Failed to fetch ${NOTES}`);
};

/** What each site answers, by the start of its address. */
let sites: Record<string, () => BodyInit | Response>;
let online: boolean;
let prefs: SaverPrefsStore;
let feeds: SaverFeedsStore;
const server = vi.fn<typeof fetch>(async (url) => {
	const site = Object.keys(sites).find((s) => String(url).startsWith(s));
	if (!site) return blocked();
	const answer = sites[site]();
	return answer instanceof Response ? answer : new Response(answer);
});
const askedOf = (site: string) => server.mock.calls.filter(([url]) => String(url).startsWith(site)).length;
const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const stops: (() => void)[] = [];
const keep = () => {
	const stop = feeds.keepFresh(prefs.current);
	stops.push(stop);
	return stop;
};
const load = () => {
	prefs = new SaverPrefsStore();
	feeds = new SaverFeedsStore({ fetch: server, prefs, online: () => online });
};
const found = async (link: string) => {
	const check = await feeds.check(link);
	expect(check.kind).toBe('found');
	return check as SaverFeedCheck & { kind: 'found' };
};
const refused = async (link: string) => {
	const check = await feeds.check(link);
	return check.kind === 'refused' ? check.why : 'found';
};
/** Headlines on, with `links` added and Wikipedia off. */
const setUp = async (...links: string[]) => {
	prefs.update({ headlinesOn: true, wikipediaOn: false });
	for (const link of links) feeds.add(await found(link));
	server.mockClear();
};
const texts = (count = 3, rotation = 0) => feeds.headlines(rotation, count).map((h) => h.text);

let row: ReturnType<typeof mount> | null = null;
const logs = (['log', 'info', 'warn', 'error', 'debug'] as const).map((level) => vi.spyOn(console, level));

beforeAll(initTestWasm);
beforeEach(() => {
	vi.useFakeTimers({ now: 1_800_000_000_000 });
	localStorage.clear();
	server.mockClear();
	online = true;
	sites = {
		[NOTES]: () => rss('Coffee notes', 'Washed and natural', 'A longer rest'),
		[OTHER]: () => JSON.stringify({ version: 'https://jsonfeed.org/version/1.1', title: 'Other', items: [{ id: '1', title: 'First of other' }] })
	};
	load();
});
afterEach(() => {
	for (const stop of stops.splice(0)) stop();
	if (row) void unmount(row);
	row = null;
	document.body.innerHTML = '';
	// Whatever a test did, no link's secret was logged.
	for (const log of logs) expect(JSON.stringify(log.mock.calls)).not.toContain(SECRET);
	resumeSaverWritesForTest();
	vi.useRealTimers();
});

describe('reading', () => {
	it('is off by default; Wikipedia is on under it', () => {
		expect(prefs.current).toMatchObject({ headlinesOn: false, wikipediaOn: true, headlinesAtOnce: 1, feeds: [] });
	});

	it('asks each source once every 30 min, with no cookies or referrer', async () => {
		sites[WIKI] = () => JSON.stringify({ news: [{ story: '<!--Dec 25-->A bridge opens.' }] });
		await setUp(NOTES);
		prefs.update({ wikipediaOn: true });
		const stop = keep();
		await pass(0);
		// Read when it was checked, so not again yet.
		expect(askedOf(NOTES)).toBe(0);
		expect(askedOf(WIKI)).toBe(1);
		const [url, init] = server.mock.calls[0];
		expect(String(url)).not.toContain('?');
		expect(init).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer', headers: { 'Api-User-Agent': 'crema-web' } });
		expect(feeds.headlines(0, 2)).toEqual([
			{ text: 'A bridge opens.', source: 'Wikipedia · In the news' },
			{ text: 'Washed and natural', source: 'Coffee notes · your feed' }
		]);
		stop();
		keep();
		await pass(30 * MIN - 1);
		expect(server).toHaveBeenCalledTimes(1);
		await pass(1);
		expect(askedOf(NOTES)).toBe(1);
		expect(server.mock.calls.find(([u]) => String(u) === NOTES)![1]).toMatchObject({ credentials: 'omit', referrerPolicy: 'no-referrer', headers: undefined });
	});

	it('asks nothing of a source that is off, or once stopped', async () => {
		await setUp(NOTES);
		keep()();
		await pass(120 * MIN);
		expect(server).not.toHaveBeenCalled();
		expect(texts()).toEqual(['Washed and natural', 'A longer rest']);
		prefs.update({ headlinesOn: false });
		expect(texts()).toEqual([]);
	});

	it('one that fails keeps its titles for 3 h, is tried every 5 min, and holds up no other', async () => {
		await setUp(NOTES, OTHER);
		const readAt = saverClockText(Date.now());
		const key = prefs.current.feeds[0].key;
		expect(feeds.row(key)).toBe(`2 items · read ${readAt}`);
		sites[NOTES] = blocked;
		sites[OTHER] = () => JSON.stringify({ version: 'https://jsonfeed.org/version/1.1', title: 'Other', items: [{ id: '2', title: 'Second of other' }] });
		keep();
		await pass(30 * MIN);
		expect(feeds.row(key)).toBe(`Couldn’t reach it · last read ${readAt}`);
		expect(texts()).toContain('Second of other');
		expect(texts()).toContain('Washed and natural');
		await pass(5 * MIN);
		expect(askedOf(NOTES)).toBe(2);
		expect(askedOf(OTHER)).toBe(1);
		await pass(150 * MIN);
		expect(texts()).toEqual(['Second of other']);
		sites[NOTES] = () => rss('Coffee notes', 'Back again');
		await pass(5 * MIN);
		expect(texts()).toContain('Back again');
		expect(feeds.row(key)).toMatch(/^1 item · read/);
	});

	it('one that fails is asked once in 5 min, also after the saver goes and comes back', async () => {
		await setUp(NOTES);
		sites = {};
		await pass(30 * MIN);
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

	it('comes back after a reload without its link, and a damaged or older copy is nothing', async () => {
		await setUp(NOTES);
		load();
		expect(texts()).toEqual(['Washed and natural', 'A longer rest']);
		expect(localStorage.getItem(SAVER_HEADLINES_KEY)).not.toContain('example.org');
		const stored = (rest: object) => ({ key: 'x', source: 'X', atUnixMs: 1, ...rest });
		const bad = [null, {}, { titles: ['Old'] }, { items: 7 }, { items: [null] }, { items: [{ title: 'A', link: 7 }] }, { items: [{ title: 'A', atUnixMs: '1' }] }];
		localStorage.setItem(SAVER_HEADLINES_KEY, JSON.stringify(bad.map((b) => b && stored(b))));
		load();
		expect(feeds.readings).toEqual({});
	});

	it('stores nothing more once a factory reset began', async () => {
		await setUp(NOTES);
		keep();
		await stopSaverWrites();
		localStorage.clear();
		await pass(30 * MIN);
		expect(askedOf(NOTES)).toBe(1);
		expect(localStorage.length).toBe(0);
	});
});

describe('checking a link', () => {
	it('says the same of a blocked, dead or refusing site, and of no network when offline', async () => {
		const line = 'Couldn’t read this feed. Check the link. Many sites don’t let a browser read their feed; it may work in the Android app.';
		sites = {};
		expect(await refused(NOTES)).toBe(line);
		sites = { [NOTES]: () => new Response('gone', { status: 404 }) };
		expect(await refused(NOTES)).toBe(line);
		expect(server).toHaveBeenCalledTimes(2);
		online = false;
		sites = {};
		expect(await refused(NOTES)).toBe('Couldn’t reach it. Check the link and the connection.');
	});

	it('asks only over https, and nothing for a link it refuses', async () => {
		for (const bad of ['not a link', 'ftp://feeds.example.org/', 'https://user:pw@feeds.example.org/']) expect(await refused(bad)).not.toBe('found');
		expect(server).not.toHaveBeenCalled();
		expect((await found(NOTES.replace('https:', 'http:'))).feed.url).toBe(NOTES);
		expect(String(server.mock.calls[0][0])).toBe(NOTES);
	});

	it('refuses a page, another text format, over 1 MB and a move to http', async () => {
		const answer = (a: () => BodyInit | Response) => {
			sites[NOTES] = a;
			return refused(NOTES);
		};
		expect(await answer(() => '<html><body>hello</body></html>')).toMatch(/isn’t an RSS/);
		expect(await answer(() => new Uint8Array([...new TextEncoder().encode('<rss><channel><title>Caf'), 0xe9]))).toMatch(/UTF-8 only/);
		let pulled = 0;
		const endless = new ReadableStream<Uint8Array>({
			pull(c) {
				pulled++;
				c.enqueue(new Uint8Array(256 * 1024).fill(32));
			}
		});
		expect(await answer(() => endless)).toMatch(/over 1 MB/);
		expect(pulled).toBeLessThan(10);
		const moved = new Response(rss('Notes', 'A title'));
		Object.defineProperty(moved, 'url', { value: 'http://feeds.example.org/notes.xml' });
		expect(await answer(() => moved)).toMatch(/https only/);
	});

	it('reads text split anywhere', async () => {
		const bytes = new TextEncoder().encode(rss('Café', 'Crème brûlée'));
		sites[NOTES] = () => new ReadableStream({
			start(c) {
				for (const b of bytes) c.enqueue(new Uint8Array([b]));
				c.close();
			}
		});
		const { feed, reading } = await found(NOTES);
		expect([feed.name, ...reading.items.map((i) => i.title)]).toEqual(['Café', 'Crème brûlée']);
	});

	it('adds a feed once, and 5 at most', async () => {
		await setUp(NOTES);
		expect(await refused(NOTES)).toBe('You already have this feed.');
		for (let i = 1; i <= 5; i++) {
			sites[`https://f${i}.example.org/`] = () => rss(`F${i}`, 'One');
			feeds.add(await found(`https://f${i}.example.org/`));
		}
		expect(prefs.current.feeds.map((f) => f.name)).toEqual(['Coffee notes', 'F1', 'F2', 'F3', 'F4']);
		expect(feeds.hasRoom).toBe(false);
	});

	it('removing one forgets its link and its titles', async () => {
		await setUp(NOTES, OTHER);
		feeds.remove(prefs.current.feeds[0].key);
		expect(texts()).toEqual(['First of other']);
		const stored = [SAVER_PREFS_KEY, SAVER_HEADLINES_KEY].map((key) => localStorage.getItem(key)).join();
		expect(stored).toContain('First of other');
		expect(stored).not.toContain(SECRET);
		expect(stored).not.toContain('Washed');
	});
});

describe('Settings', () => {
	let target: HTMLElement;
	const button = (text: string) => [...target.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent?.trim()) === text);
	const click = (text: string) => {
		button(text)!.click();
		flushSync();
	};
	const paste = (text: string) => {
		const input = target.querySelector('input')!;
		input.value = text;
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
	};
	const submit = () => {
		target.querySelector('form')!.requestSubmit();
		flushSync();
	};
	beforeEach(() => {
		target = document.body.appendChild(document.createElement('div'));
		row = mount(SaverHeadlineRows, { target, props: { prefs, feeds } });
		flushSync();
	});

	it('turns on, checks, adds and removes a feed, and never shows its link', async () => {
		expect(button('Add a feed')).toBeUndefined();
		click('Headlines');
		expect(prefs.current.headlinesOn).toBe(true);
		expect(server).not.toHaveBeenCalled();
		click('Add a feed');
		expect(target.textContent).toContain('Many sites don’t let a browser read their feed. Those may work in the Android app.');
		paste(NOTES);
		submit();
		expect(target.textContent).toContain('Checking the feed…');
		await pass(0);
		flushSync();
		expect(target.textContent).toContain('Coffee notes · 2 items');
		expect(target.textContent).toContain('“Washed and natural”');
		expect(prefs.current.feeds).toEqual([]);
		click('Add');
		expect(target.textContent).toContain('feeds.example.org · 2 items · read');
		expect(target.innerHTML).not.toContain(SECRET);
		click('Remove Coffee notes');
		expect(prefs.current.feeds).toEqual([]);
		expect(server).toHaveBeenCalledTimes(1);
	});

	it('Recent headlines: the newest first, each opening its page only on a tap, in a tab of its own', async () => {
		const ago = (h: number) => new Date(Date.now() - h * 60 * MIN).toISOString();
		sites[OTHER] = () =>
			JSON.stringify({
				version: 'https://jsonfeed.org/version/1.1',
				title: 'Other',
				items: [
					{ id: '1', title: 'Undated, no page' },
					{ id: '2', title: 'Older', url: 'http://pages.example.org/2', date_published: ago(5) },
					{ id: '3', title: 'Newest', url: `https://pages.example.org/3?key=${SECRET}`, date_published: ago(2) },
					{ id: '4', title: 'A script', url: 'javascript:alert(1)', date_published: ago(6) }
				]
			});
		await setUp(OTHER);
		flushSync();
		expect(target.textContent).toContain('4 items, newest 2 h ago · read');
		expect(target.querySelector('a')).toBeNull();
		click('Show recent headlines');
		const lines = [...target.querySelectorAll('.recent-item')].map((el) => [
			el.querySelector('.recent-text')!.textContent,
			el.querySelector('.feed-small')!.textContent,
			el.getAttribute('href')
		]);
		expect(lines).toEqual([
			['Newest', 'Other · your feed · 2 h ago · pages.example.org', `https://pages.example.org/3?key=${SECRET}`],
			['Older', 'Other · your feed · 5 h ago · pages.example.org', 'https://pages.example.org/2'],
			['A script', 'Other · your feed · 6 h ago', null],
			['Undated, no page', 'Other · your feed', null]
		]);
		for (const a of target.querySelectorAll('a')) {
			expect(a.target).toBe('_blank');
			expect(a.rel.split(' ')).toEqual(expect.arrayContaining(['noopener', 'noreferrer']));
		}
		await pass(MIN);
		expect(server).not.toHaveBeenCalled();
		click('Hide recent headlines');
		expect(target.querySelector('a')).toBeNull();
	});

	it('Recent headlines never links to a page that isn’t https, whatever is stored, and says when there is nothing', () => {
		prefs.update({ headlinesOn: true });
		flushSync();
		click('Show recent headlines');
		expect(target.textContent).toContain('Nothing read yet. Headlines are read while the screensaver is showing.');
		const bad = ['javascript:alert(1)', 'http://pages.example.org/', 'data:text/html,x', '//pages.example.org/'];
		feeds.readings = { wikipedia: { key: 'wikipedia', source: 'Wikipedia', items: bad.map((link) => ({ title: 'A title', link })), atUnixMs: Date.now() } };
		flushSync();
		expect(target.querySelectorAll('.recent-item')).toHaveLength(4);
		for (const a of target.querySelectorAll('a')) expect(a.href).toMatch(/^https:/);
		prefs.update({ wikipediaOn: false });
		flushSync();
		expect(target.querySelector('.recent-item')).toBeNull();
	});

	it('an edited link drops what was found, and a check still under way', async () => {
		click('Headlines');
		click('Add a feed');
		paste(NOTES);
		submit();
		paste(OTHER);
		await pass(0);
		flushSync();
		expect(target.textContent).not.toContain('Coffee notes');
		submit();
		await pass(0);
		flushSync();
		expect(button('Add')).toBeDefined();
		paste(`${OTHER}2`);
		expect(button('Add')).toBeUndefined();
		sites = {};
		submit();
		await pass(0);
		flushSync();
		expect(target.querySelector('[role="status"]')!.textContent).toContain('it may work in the Android app');
		expect(button('Check again')).toBeDefined();
	});
});

it('Wikipedia’s row says what went wrong', async () => {
	prefs.update({ headlinesOn: true });
	keep();
	await pass(0);
	expect(feeds.row(saverWikipediaKey())).toBe('Couldn’t reach it');
});
