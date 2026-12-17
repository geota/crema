/**
 * `#lib/saver/saver-writes.js` — the screensaver photo library's writes, so a
 * factory reset can stop them before it removes `crema-saver` (#841), as
 * `archive-writes.ts` does for the curve archive.
 *
 * Kept apart from the library (a runes module) and free of imports, so the
 * reset and the reset coordinator needn't load it.
 */

const stoppers = new Set<() => Promise<void>>();
let stopped = false;

/** Whether saver writes are stopped: a factory reset is under way, or done. */
export function saverWritesStopped(): boolean {
	return stopped;
}

/**
 * Register how a library stops: refuse later writes and wait for the ones
 * in flight. Returns a function that unregisters it.
 */
export function onStopSaverWrites(stop: () => Promise<void>): () => void {
	stoppers.add(stop);
	return () => {
		stoppers.delete(stop);
	};
}

/** Stop every later saver write, and wait for those in flight to end. */
export async function stopSaverWrites(): Promise<void> {
	stopped = true;
	await Promise.allSettled([...stoppers].map((stop) => stop()));
}

/** Test seam: writes go again. */
export function resumeSaverWritesForTest(): void {
	stopped = false;
}
