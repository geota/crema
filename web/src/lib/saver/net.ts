/** What the saver's weather and headlines share for the network (#1368). */

/** After a failed read; a good one waits for the core's refresh time. */
export const RETRY_MS = 5 * 60_000;
const TIMEOUT_MS = 60_000;

/** `ms`, or until `signal` stops it. */
export function wait(ms: number, signal: AbortSignal): Promise<void> {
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
