/** What the saver's weather and headlines share for the network (#1368). */

/** The least time between two reads of one source, so after a failed one too. */
const RETRY_MS = 5 * 60_000;
const TIMEOUT_MS = 60_000;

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

/**
 * Reads sources again and again, each when it is due. A source's last try is
 * remembered, so one that fails is asked once in 5 minutes, also after the
 * saver goes and comes back.
 */
export class Refresher {
	readonly #tried = new Map<string, number>();
	readonly #now: () => number;

	constructor(now: () => number) {
		this.#now = now;
	}

	/** `read` the source `key` each time `dueMs` says 0, until `signal` stops it. */
	async keep(key: string, signal: AbortSignal, dueMs: () => number, read: () => Promise<void>): Promise<void> {
		// One stopped as it starts asks nothing.
		await wait(0, signal);
		while (!signal.aborted) {
			const since = this.#now() - (this.#tried.get(key) ?? -Infinity);
			// A clock set back since the try doesn't hold it up.
			const rest = since >= 0 && since < RETRY_MS ? RETRY_MS - since : 0;
			const due = Math.max(dueMs(), rest);
			if (due > 0) {
				await wait(due, signal);
				continue;
			}
			this.#tried.set(key, this.#now());
			await read();
		}
	}
}

/**
 * `read` of a good answer from `url`, or null when it answers with a refusal.
 * No cookies, no referrer, no cached copy. Rejects with no network, when the
 * site doesn't let a browser read it, and once `signal` or the time limit
 * stops it.
 */
export async function ask<T>(
	fetcher: typeof fetch,
	url: string,
	read: (response: Response) => Promise<T>,
	{ signal, headers }: { signal?: AbortSignal; headers?: Record<string, string> } = {}
): Promise<T | null> {
	const stop = new AbortController();
	const abort = () => stop.abort();
	const timer = setTimeout(abort, TIMEOUT_MS);
	signal?.addEventListener('abort', abort);
	if (signal?.aborted) abort();
	try {
		const response = await fetcher(url, { signal: stop.signal, headers, credentials: 'omit', referrerPolicy: 'no-referrer', cache: 'no-store' });
		return response.ok ? await read(response) : null;
	} finally {
		clearTimeout(timer);
		signal?.removeEventListener('abort', abort);
	}
}
