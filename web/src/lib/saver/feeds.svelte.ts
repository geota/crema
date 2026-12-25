/**
 * Headlines on the screensaver (#1368, D5): Wikipedia's "In the news", and
 * the feeds the person adds, each read by this page itself. The core checks a
 * link, reads the replies and picks what shows (`saver_feeds.rs`); this
 * carries them and keeps each feed's last titles. Android's
 * `SaverFeedSource`, `SaverController` and `SaverBackup.kt`.
 *
 * A feed's link can hold a secret token. It is in the saver's appearance
 * (`prefs.svelte.ts`) and in backups, and nowhere else: no error, log or
 * notice here has it, and a reading is filed under the feed's own key. It is
 * never sent through another service, so a browser reads only the feeds whose
 * site allows it (CORS), and can't tell a refusal from a dead link.
 */
import {
	SaverFeedProblem,
	type SaverFeedContent,
	type SaverFeedItem,
	type SaverFeedLink,
	type SaverFeedReading,
	type SaverHeadline,
	type SaverRecentHeadline
} from '#lib/core/crema-core.js';
import { readStore, writeStore } from '#lib/utils/storage.js';
import {
	saverFeedCountJson,
	saverFeedDueMsJson,
	saverFeedJson,
	saverFeedLinkJson,
	saverFeedRefusalJson,
	saverFeedReplyMax,
	saverFeedRowJson,
	saverFeedsMax,
	saverHeadlinesJson,
	saverRecentHeadlinesJson,
	saverWikipediaJson,
	saverWikipediaKey,
	saverWikipediaUrlJson
} from '#lib/wasm/de1_wasm.js';
import { ask, Refresher } from './net.js';
import { saverClockText } from './overlay.js';
import { DEFAULT_SAVER_PREFS, getSaverPrefs, type SaverFeed, type SaverPrefs, type SaverPrefsStore } from './prefs.svelte.js';
import { saverWritesStopped } from './saver-writes.js';

/** Each feed's last titles. `crema.`-prefixed, so a factory reset removes it. */
export const SAVER_HEADLINES_KEY = 'crema.saver.headlines.v1';

/** A failed Check: a blocked feed and a dead link look the same to a browser. */
const COULD_NOT_READ =
	'Couldn’t read this feed. Check the link. Many sites don’t let a browser read their feed; it may work in the Android app.';

/** What the saver reads: the two switches' and the feeds' part of the appearance. */
export type SaverSources = Pick<SaverPrefs, 'wikipediaOn' | 'feeds'>;

/** What reading a pasted link once came to. */
export type SaverFeedCheck =
	| { readonly kind: 'refused'; readonly why: string }
	| { readonly kind: 'found'; readonly feed: SaverFeed; readonly reading: SaverFeedReading };

export interface SaverFeedsDeps {
	fetch?: typeof fetch;
	now?: () => number;
	online?: () => boolean;
	prefs?: SaverPrefsStore;
}

type Readings = Readonly<Record<string, SaverFeedReading>>;
type Problems = Readonly<Record<string, SaverFeedProblem>>;

const failed = (problem: SaverFeedProblem): SaverFeedContent => ({ name: '', items: [], problem });
const refusal = (problem: SaverFeedProblem): string => JSON.parse(saverFeedRefusalJson(JSON.stringify(problem))) as string;

/** `record` with only the `keys` in it. */
function only<T>(record: Readonly<Record<string, T>>, keys: readonly string[]): Record<string, T> {
	return Object.fromEntries(Object.entries(record).filter(([key]) => keys.includes(key)));
}

function linkOf(pasted: string): SaverFeedLink {
	return JSON.parse(saverFeedLinkJson(JSON.stringify(pasted))) as SaverFeedLink;
}

/** The reply as text, or what is wrong with it. Reads no further than the core's limit. */
async function textOf(response: Response): Promise<{ text: string } | { problem: SaverFeedProblem }> {
	// Sent on to http. A page over https and its policy already stop that.
	if (response.url.startsWith('http:')) return { problem: SaverFeedProblem.HttpOnly };
	const max = saverFeedReplyMax();
	const decoder = new TextDecoder('utf-8', { fatal: true });
	const reader = response.body?.getReader();
	let text = '';
	let size = 0;
	while (reader) {
		const { done, value } = await reader.read();
		if (done) break;
		size += value.byteLength;
		if (size > max) {
			void reader.cancel().catch(() => {});
			return { problem: SaverFeedProblem.TooLarge };
		}
		try {
			text += decoder.decode(value, { stream: true });
		} catch {
			void reader.cancel().catch(() => {});
			return { problem: SaverFeedProblem.TextFormat };
		}
	}
	try {
		return { text: text + decoder.decode() };
	} catch {
		return { problem: SaverFeedProblem.TextFormat };
	}
}

function isItem(v: unknown): v is SaverFeedItem {
	if (v === null || typeof v !== 'object') return false;
	const { title, link, atUnixMs } = v as Record<string, unknown>;
	return typeof title === 'string' && (link == null || typeof link === 'string') && (atUnixMs == null || Number.isSafeInteger(atUnixMs));
}

/** One stored before items had links and dates is left out, and so read again. */
function storedReadings(raw: unknown): Readings {
	if (!Array.isArray(raw)) return {};
	const good = raw.filter(
		(r): r is SaverFeedReading =>
			r !== null && typeof r === 'object' && typeof r.key === 'string' && typeof r.source === 'string' &&
			Number.isSafeInteger(r.atUnixMs) && Array.isArray(r.items) && r.items.every(isItem)
	);
	return Object.fromEntries(good.map((r) => [r.key, r]));
}

export class SaverFeedsStore {
	/** Each feed's last good read by its key, perhaps old: the core says which still show. */
	readings = $state.raw<Readings>({});
	/** What went wrong with a feed's last read; none after a good one. */
	problems = $state.raw<Problems>({});
	readonly #fetch: typeof fetch;
	readonly #now: () => number;
	readonly #online: () => boolean;
	readonly #prefs: SaverPrefsStore;
	readonly #refresher: Refresher;

	constructor(deps: SaverFeedsDeps = {}) {
		this.#fetch = deps.fetch ?? ((...args) => fetch(...args));
		this.#now = () => Math.floor((deps.now ?? Date.now)());
		this.#online = deps.online ?? (() => navigator.onLine);
		this.#prefs = deps.prefs ?? getSaverPrefs();
		this.#refresher = new Refresher(this.#now);
		const read = readStore<unknown>(SAVER_HEADLINES_KEY, { what: 'screensaver headlines' });
		this.readings = storedReadings(read.kind === 'loaded' ? read.value : null);
	}

	// ── Reading ─────────────────────────────────────────────────────────────

	async #read(url: string, parse: (text: string) => string, options: { signal?: AbortSignal; headers?: Record<string, string> }): Promise<SaverFeedContent> {
		// The error can name the link, so it stops here.
		const reply = await ask(this.#fetch, url, textOf, options).catch(() => null);
		if (reply === null) return failed(SaverFeedProblem.Unreachable);
		if ('problem' in reply) return failed(reply.problem);
		try {
			return JSON.parse(parse(reply.text)) as SaverFeedContent;
		} catch {
			return failed(SaverFeedProblem.NotAFeed);
		}
	}

	#feed(url: string, host: string, signal?: AbortSignal): Promise<SaverFeedContent> {
		return this.#read(url, (reply) => saverFeedJson(JSON.stringify({ reply, host })), { signal });
	}

	#wikipedia(signal: AbortSignal): Promise<SaverFeedContent> {
		const url = JSON.parse(saverWikipediaUrlJson(String(this.#now()))) as string;
		// Wikimedia asks its clients to name themselves in this header.
		return this.#read(url, (reply) => saverWikipediaJson(JSON.stringify(reply)), { signal, headers: { 'Api-User-Agent': 'crema-web' } });
	}

	#reading(feed: SaverFeed, content: SaverFeedContent): SaverFeedReading {
		return { key: feed.key, source: `${feed.name} · your feed`, items: content.items, atUnixMs: this.#now() };
	}

	/**
	 * Keep `sources` fresh until the returned function is called: the saver
	 * does while it is up and not dimmed. Each is read on its own, so one that
	 * fails holds up no other; it keeps its last titles and is tried later.
	 */
	keepFresh(sources: SaverSources): () => void {
		const stop = new AbortController();
		const { signal } = stop;
		if (sources.wikipediaOn) {
			void this.#keepOneFresh(saverWikipediaKey(), signal, () => this.#wikipedia(signal), (c) => ({
				key: saverWikipediaKey(),
				source: c.name,
				items: c.items,
				atUnixMs: this.#now()
			}));
		}
		for (const feed of sources.feeds) {
			void this.#keepOneFresh(feed.key, signal, () => this.#feed(feed.url, feed.host, signal), (c) => this.#reading(feed, c));
		}
		return () => stop.abort();
	}

	#keepOneFresh(
		key: string,
		signal: AbortSignal,
		read: () => Promise<SaverFeedContent>,
		reading: (content: SaverFeedContent) => SaverFeedReading
	): Promise<void> {
		return this.#refresher.keep(key, signal, () => this.#dueMs(key), async () => {
			const content = await read();
			if (signal.aborted) return;
			const { [key]: _, ...others } = this.problems;
			this.problems = content.problem ? { ...others, [key]: content.problem } : others;
			if (!content.problem) this.#keep({ ...this.readings, [key]: reading(content) });
		});
	}

	/** Milliseconds until that feed is read again; 0 is now. */
	#dueMs(key: string): number {
		return Number(saverFeedDueMsJson(JSON.stringify({ readAtUnixMs: this.readings[key]?.atUnixMs ?? null, nowUnixMs: this.#now() })));
	}

	#keep(readings: Readings): void {
		this.readings = readings;
		// A copy for the next start only: the rows work without it.
		if (!saverWritesStopped()) writeStore(SAVER_HEADLINES_KEY, Object.values(readings), false);
	}

	/** Forget what was read of every feed not in `feeds`. */
	#keepOnly(feeds: readonly SaverFeed[]): void {
		const keys = [saverWikipediaKey(), ...feeds.map((f) => f.key)];
		this.problems = only(this.problems, keys);
		this.#keep(only(this.readings, keys));
	}

	// ── What shows ──────────────────────────────────────────────────────────

	/** The reads whose headlines may show, Wikipedia first. */
	#shown(): SaverFeedReading[] {
		const p = this.#prefs.current;
		if (!p.headlinesOn) return [];
		const keys = [...(p.wikipediaOn ? [saverWikipediaKey()] : []), ...p.feeds.map((f) => f.key)];
		return keys.map((key) => this.readings[key]).filter((r) => r !== undefined);
	}

	/**
	 * The headlines read last, for Settings, the newest first. A link is
	 * https, and untrusted: it is only for the person to open, never fetched.
	 */
	recent(): SaverRecentHeadline[] {
		return JSON.parse(saverRecentHeadlinesJson(JSON.stringify({ readings: this.#shown(), nowUnixMs: this.#now() }))) as SaverRecentHeadline[];
	}

	/** The headlines on the card now, at most `count`; Wikipedia's turn first. */
	headlines(rotation: number, count: number): SaverHeadline[] {
		const readings = this.#shown();
		if (readings.length === 0 || count <= 0) return [];
		return JSON.parse(
			saverHeadlinesJson(JSON.stringify({ readings, nowUnixMs: this.#now(), rotation: Math.max(0, Math.floor(rotation)), count }))
		) as SaverHeadline[];
	}

	/** "20 items, newest 2 h ago · read 7:31", or what is wrong; null before the first read. */
	row(key: string): string | null {
		const reading = this.readings[key];
		const problem = this.problems[key];
		if (!reading && !problem) return null;
		return JSON.parse(
			saverFeedRowJson(
				JSON.stringify({
					items: reading?.items ?? null,
					readAt: reading ? saverClockText(reading.atUnixMs) : null,
					problem: problem ?? null,
					nowUnixMs: this.#now()
				})
			)
		) as string;
	}

	/** "20 items, newest 2 h ago". */
	count({ items }: SaverFeedReading): string {
		return JSON.parse(saverFeedCountJson(JSON.stringify({ items, nowUnixMs: this.#now() }))) as string;
	}

	// ── The person's feeds ──────────────────────────────────────────────────

	/** Whether one more feed fits. */
	get hasRoom(): boolean {
		return this.#prefs.current.feeds.length < saverFeedsMax();
	}

	/** Check a pasted link by reading it once. Adds nothing. */
	async check(pasted: string, signal?: AbortSignal): Promise<SaverFeedCheck> {
		const refused = (why: string): SaverFeedCheck => ({ kind: 'refused', why });
		const { url, host, problem } = linkOf(pasted);
		if (!url || !host) return refused(refusal(problem ?? SaverFeedProblem.BadLink));
		if (this.#prefs.current.feeds.some((f) => f.url === url)) return refused('You already have this feed.');
		const content = await this.#feed(url, host, signal);
		if (content.problem === SaverFeedProblem.Unreachable && this.#online()) return refused(COULD_NOT_READ);
		if (content.problem) return refused(refusal(content.problem));
		const feed: SaverFeed = { key: crypto.randomUUID(), url, host, name: content.name };
		return { kind: 'found', feed, reading: this.#reading(feed, content) };
	}

	add({ feed, reading }: SaverFeedCheck & { kind: 'found' }): void {
		const { feeds } = this.#prefs.current;
		if (!this.hasRoom || feeds.some((f) => f.url === feed.url)) return;
		this.#keep({ ...this.readings, [feed.key]: reading });
		this.#prefs.update({ feeds: [...feeds, feed] });
	}

	remove(key: string): void {
		const feeds = this.#prefs.current.feeds.filter((f) => f.key !== key);
		this.#prefs.update({ feeds });
		this.#keepOnly(feeds);
	}

	// ── The backup ──────────────────────────────────────────────────────────

	/**
	 * The headlines in a backup, or null when they were never set up here:
	 * the switches and the feeds, each link as it is. A backup is for restoring
	 * your own things. The keys and what was read stay out, and so does the
	 * rest of the saver.
	 */
	forBackup(): SaverHeadlinesBackup | null {
		const { headlinesOn, wikipediaOn, headlinesAtOnce, feeds } = this.#prefs.current;
		const d = DEFAULT_SAVER_PREFS;
		if (headlinesOn === d.headlinesOn && wikipediaOn === d.wikipediaOn && headlinesAtOnce === d.headlinesAtOnce && feeds.length === 0) return null;
		return { on: headlinesOn, wikipedia: wikipediaOn, atOnce: headlinesAtOnce, feeds: feeds.map(({ url, name }) => ({ url, name })) };
	}

	/**
	 * A backup's headlines over this browser's; unless `replace`, ones set up
	 * here stay. A field that can't be read is its default, and each link
	 * passes the same check as a pasted one or is left out. A feed already here
	 * keeps its key, and so its last titles. False when it couldn't be stored.
	 */
	restore(backup: unknown, replace: boolean): boolean {
		if (backup === null || typeof backup !== 'object' || Array.isArray(backup)) return true;
		if (!replace && this.forBackup() !== null) return true;
		const b = backup as Record<string, unknown>;
		const here = this.#prefs.current.feeds;
		const feeds: SaverFeed[] = [];
		for (const row of Array.isArray(b.feeds) ? (b.feeds as unknown[]) : []) {
			const { url: pasted, name: given } = (row ?? {}) as Record<string, unknown>;
			if (feeds.length >= saverFeedsMax() || typeof pasted !== 'string') continue;
			const { url, host } = linkOf(pasted);
			if (!url || !host || feeds.some((f) => f.url === url)) continue;
			const name = typeof given === 'string' ? [...given.replace(/[\p{Cc}\p{Cf}]/gu, '').trim()].slice(0, 40).join('') : '';
			feeds.push({ key: here.find((f) => f.url === url)?.key ?? crypto.randomUUID(), url, host, name: name || host });
		}
		const stored = this.#prefs.update({
			headlinesOn: b.on as boolean,
			wikipediaOn: b.wikipedia as boolean,
			headlinesAtOnce: b.atOnce as number,
			feeds
		});
		this.#keepOnly(feeds);
		return stored;
	}
}

/** The backup's `headlines`, one shape on both shells (Android's `headlinesForBackup`). */
export interface SaverHeadlinesBackup {
	readonly on: boolean;
	readonly wikipedia: boolean;
	readonly atOnce: number;
	readonly feeds: readonly { readonly url: string; readonly name: string }[];
}

let store: SaverFeedsStore | null = null;

/** The one store for this tab. */
export function getSaverFeeds(): SaverFeedsStore {
	store ??= new SaverFeedsStore();
	return store;
}

/** Test seam: forget the store so the next read loads again. */
export function resetSaverFeedsForTest(): void {
	store = null;
}
