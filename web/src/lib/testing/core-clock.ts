/**
 * `#lib/testing/core-clock` — fake timers for a vitest file whose tests share
 * the one wasm core. The core's clock is the shell's monotonic time, and a
 * `reset()` keeps it (#1090), so the next test's fake `performance.now()` must
 * not start again at 0: each install starts past where the last one ended, as
 * a real monotonic clock would. NOT a test file; not used by the app.
 */

import { vi } from 'vitest';

/** Where the next install starts, ms of fake `performance.now()`. */
let next = 0;

/** Fake the timers and `performance`, starting past the last test's time. */
export function useCoreFakeTimers(): void {
	vi.useFakeTimers({
		toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'performance']
	});
	vi.advanceTimersByTime(next);
}

/** Back to real timers, remembering where this test's clock ended: the next
 *  test starts an hour on, a later session, so nothing this one left due
 *  (a settle, a hold, a retry) is still running there. */
export function useRealCoreTimers(): void {
	next = performance.now() + 3_600_000;
	vi.useRealTimers();
}
