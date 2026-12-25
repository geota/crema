/**
 * `#lib/ble/connect-gate.js` — one connect and discovery at a time across
 * devices, the DE1 first, and no accessory connect while a shot runs: the
 * rule of Android's `LinkScheduler` (#884). A connect shares the radio with
 * the DE1's samples and the stop.
 */

/**
 * Whose connect it is. The DE1 goes first. An accessory (the dose scale, the
 * grinder, the milk thermometer) waits while a shot runs; the DE1 and the cup
 * scale never do.
 */
export type ConnectRole = 'de1' | 'cup-scale' | 'accessory';

/** The longest a shot holds the accessories back, ms (Android's `SHOT_HOLD_MAX_MS`). */
export const SHOT_HOLD_MAX_MS = 3 * 60_000;

interface Waiter {
	readonly role: ConnectRole;
	readonly start: () => void;
}

const waiters: Waiter[] = [];
let busy = false;

/** The running shot's hold: its cap, or null while none holds. */
let holdTimer: ReturnType<typeof setTimeout> | null = null;
/** Who waits for the hold to end ({@link shotHoldOver}). */
const holdWaiters = new Set<() => void>();

function next(): void {
	let i = waiters.findIndex((w) => w.role === 'de1');
	if (i < 0) i = waiters.findIndex((w) => w.role !== 'accessory' || holdTimer === null);
	const [waiter] = i < 0 ? [] : waiters.splice(i, 1);
	busy = waiter !== undefined;
	waiter?.start();
}

/**
 * A shot started (`true`) or ended (`false`; also when the DE1's link goes).
 * Capped at {@link SHOT_HOLD_MAX_MS}, so a shot whose end never comes can't
 * keep the accessories away. A connect already under way is left alone.
 */
export function setShotActive(active: boolean): void {
	if (active === (holdTimer !== null)) return;
	if (active) {
		holdTimer = setTimeout(() => setShotActive(false), SHOT_HOLD_MAX_MS);
		return;
	}
	if (holdTimer !== null) clearTimeout(holdTimer);
	holdTimer = null;
	for (const over of [...holdWaiters]) over();
	if (!busy) next();
}

/** Resolves once no shot holds the accessories back, or `signal` aborts. */
export async function shotHoldOver(signal: AbortSignal): Promise<void> {
	if (holdTimer === null || signal.aborted) return;
	await new Promise<void>((resolve) => {
		const done = (): void => {
			holdWaiters.delete(done);
			signal.removeEventListener('abort', done);
			resolve();
		};
		holdWaiters.add(done);
		signal.addEventListener('abort', done);
	});
}

/**
 * Run `connect` (one device's connect and discovery) in the shared slot, once
 * its `role` may have it. A wait ended by `signal` rejects without connecting.
 */
export async function withConnectGate<T>(role: ConnectRole, signal: AbortSignal, connect: () => Promise<T>): Promise<T> {
	await new Promise<void>((resolve, reject) => {
		const waiter: Waiter = {
			role,
			start: () => {
				signal.removeEventListener('abort', onAbort);
				resolve();
			}
		};
		const onAbort = (): void => {
			waiters.splice(waiters.indexOf(waiter), 1);
			reject(new Error('Device was disconnected'));
		};
		signal.addEventListener('abort', onAbort, { once: true });
		waiters.push(waiter);
		if (!busy) {
			busy = true;
			queueMicrotask(next);
		}
	});
	try {
		return await connect();
	} finally {
		next();
	}
}
