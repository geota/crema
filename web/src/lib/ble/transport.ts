/**
 * `#lib/ble/transport` — Crema's small abstraction over the Web Bluetooth
 * central stack. The web mirror of the Android shell's `BleTransport`.
 *
 * ## How this differs from the Android model
 *
 * The Android shell scans (`BleScanner`) for an advertisement, gets a device
 * handle, then `connect`s. **Web Bluetooth has no background scan**:
 * `navigator.bluetooth.requestDevice()` pops a *browser-chrome* device chooser
 * — discovery and selection happen in the browser, gated behind a user
 * gesture. So there is no separate scanner here: a "connect" is one
 * `requestDevice()` + `gatt.connect()`. The name-prefix match the Android
 * `BleScanner` ran against advertisements is instead expressed as a
 * `requestDevice` `filters` clause.
 *
 * Notifications: Web Bluetooth delivers them as `characteristicvaluechanged`
 * DOM events. There is no `Flow` to `merge`; instead this transport attaches
 * **one shared listener** and dispatches each event to a single per-device
 * sink, which preserves arrival order across characteristics — the web
 * equivalent of the Android managers merging characteristic flows. Each
 * notification is stamped with `performance.now()` at delivery, matching the
 * Android transport's `elapsedRealtime()` arrival stamp and the
 * `performance.now()` clock the core expects.
 *
 * ## Robustness patterns borrowed from `blu` / Nordic's BLE library
 *
 * Two robustness patterns are folded into {@link BleDevice}, both internal to
 * the transport so the managers stay simple:
 *
 *  1. **A single serial GATT operation queue.** Web Bluetooth permits only ONE
 *     in-flight GATT operation per device and rejects an overlapping one with
 *     "GATT operation already in progress". Every GATT call — `gatt.connect()`,
 *     `getPrimaryService` / `getCharacteristic`, `startNotifications`, `write`
 *     — funnels through {@link BleDevice}'s per-device {@link GattQueue}, so
 *     bursts (the scale's three-command mode sequence) never collide. The
 *     queue is per `BleDevice`: the DE1 and the scale are independent devices
 *     with independent queues.
 *
 *  2. **Auto-reconnect with exponential backoff.** Borrowed from Nordic's
 *     auto-reconnect. {@link BleDevice} records its subscription set — every
 *     (service, characteristic) pair passed to `startNotifications` — and
 *     distinguishes a deliberate {@link BleDevice.disconnect} from an
 *     unexpected `gattserverdisconnected`. On an unexpected drop it runs a
 *     bounded backoff loop that reconnects GATT, re-resolves the
 *     characteristics, replays the subscriptions, and re-attaches the sink —
 *     no user gesture needed, since `device.gatt.connect()` works on the same
 *     `BluetoothDevice` for the page session.
 *
 * `ConnState` mirrors the Android transport's coarse flat enum, plus a
 * `reconnecting` value the backoff loop drives.
 */

/**
 * Coarse connection state — connected-or-not, the failure case, and the
 * `reconnecting` value driven by the auto-reconnect backoff loop. The managers
 * map this onto their own state enums and the UI's enabled rules.
 */
import { describeError } from '#lib/utils/error.js';
import { waitForAdvertisement } from './advertisements';
import { shotHoldOver, withConnectGate, type ConnectRole } from './connect-gate';
import type { De1Transport } from './de1-transport';
import {
	reconnectTimelines,
	type ReconnectTimelineRecorder,
	type ReconnectTrigger
} from './reconnect-timeline';

export type ConnState =
	| 'disconnected'
	| 'connecting'
	| 'connected'
	| 'reconnecting'
	| 'failed';

/** One characteristic-value notification, arrival-stamped at delivery. */
export interface BleNotification {
	/** Source characteristic UUID (lowercase) — lets a sink route by UUID. */
	readonly characteristic: string;
	/** The raw notification payload. */
	readonly data: Uint8Array;
	/** A `performance.now()` millisecond timestamp, captured at delivery. */
	readonly atMs: number;
}

/** A sink for a device's notifications — invoked in strict arrival order. */
export type NotificationSink = (notification: BleNotification) => void;

/** A (service, characteristic) pair the device has subscribed to. */
interface Subscription {
	readonly serviceUuid: string;
	readonly characteristicUuid: string;
}

/** First reconnect-backoff delay, in milliseconds. Doubles each attempt. */
const RECONNECT_BASE_DELAY_MS = 500;

/** Reconnect-backoff ceiling, in milliseconds — the delay never exceeds this. */
const RECONNECT_MAX_DELAY_MS = 30_000;

/**
 * Fast-burst reconnect attempts before the persistent slow tier takes over.
 * With a base of 500 ms doubling to a 30 s cap, eight attempts span roughly
 * two minutes of eager retrying.
 */
const RECONNECT_MAX_ATTEMPTS = 8;

/**
 * Cadence of the persistent slow tier after the burst — the loop keeps trying
 * quietly forever (Decenza's scale ladder ends in the same 60 s forever-tier;
 * de1app retries continuously), so a machine or scale that comes back in
 * range / powers back on reconnects without a tap. Android's supervisor uses
 * the same value.
 */
const RECONNECT_LURK_DELAY_MS = 60_000;

/** Longest an automatic retry waits for the device to advertise. */
const RECONNECT_ADVERTISEMENT_TIMEOUT_MS = 10_000;

/** Try a blind connect every Nth watched miss in case advertisement delivery is broken. */
const RECONNECT_BLIND_EVERY = 5;

/** Dropped-notification reports are summed over this window, ms. */
const OVERFLOW_REPORT_MS = 10_000;

/**
 * Longest one `gatt.connect()` may run. Web Bluetooth sets no limit and some
 * platforms (Chrome on macOS / Windows) can leave a connect pending forever,
 * which would hold the serial GATT queue — and the reconnect loop — with it.
 */
const GATT_CONNECT_TIMEOUT_MS = 20_000;

/** Longest any other GATT operation (lookup, subscribe, read, write) may run. */
const GATT_OP_TIMEOUT_MS = 10_000;

/**
 * Longest an optional subscribe may hold the queue ({@link
 * BleDevice.startOptionalNotifications}): a stop waits behind it.
 */
const OPTIONAL_SUBSCRIBE_TIMEOUT_MS = 2_000;

/** Exported for tests. */
export const GATT_TIMEOUTS = {
	connectMs: GATT_CONNECT_TIMEOUT_MS,
	operationMs: GATT_OP_TIMEOUT_MS,
	optionalMs: OPTIONAL_SUBSCRIBE_TIMEOUT_MS
} as const;

const DEVICE_DISCONNECTED = 'Device was disconnected';

/** A GATT operation that never settled within its time limit. */
export class GattTimeoutError extends Error {
	override name = 'GattTimeoutError';
}

/** The link an operation was asked for on has ended, so it wasn't sent, or its
 *  answer isn't the device's now. `mayHaveArrived`: a write the browser had
 *  been given by then. */
export class LinkEndedError extends Error {
	override name = 'LinkEndedError';
	constructor(
		readonly mayHaveArrived = false,
		message = 'its connection ended'
	) {
		super(message);
	}
}

/**
 * One GATT connection, from the moment it is up until it drops; the next
 * connect makes another. The object is the identity.
 *
 * Every operation belongs to the link that is up as it is asked for, and ends
 * with it: one asked for with no link fails at once, one under way stops
 * waiting as the link ends, and nothing in the queue goes out on a later link
 * (owner, 2026-12-25). The core looks at the state it finds after a reconnect
 * and decides afresh. The transport never knows what kind of command it
 * carries.
 */
class Link {
	/** Characteristics resolved on it, by UUID: they are stale on the next. */
	readonly characteristics = new Map<string, BluetoothRemoteGATTCharacteristic>();
	readonly #abort = new AbortController();
	readonly #listening = new Set<BluetoothRemoteGATTCharacteristic>();

	get ended(): boolean {
		return this.#abort.signal.aborted;
	}

	/** Aborts as the link ends, with the error its operations reject with. */
	get signal(): AbortSignal {
		return this.#abort.signal;
	}

	end(why: Error): void {
		this.#abort.abort(why);
	}

	/**
	 * Listen to `characteristic` until the link ends, once however often it is
	 * subscribed to, or every packet would arrive twice. The browser may hand
	 * the next link the same object: that link listens to it anew.
	 */
	listen(characteristic: BluetoothRemoteGATTCharacteristic, handlers: Record<string, (event: Event) => void>): void {
		if (this.#listening.has(characteristic)) return;
		this.#listening.add(characteristic);
		for (const [type, handler] of Object.entries(handlers)) {
			// An event already on its way as the link ends goes nowhere either.
			const whileUp = (event: Event): void => {
				if (!this.ended) handler(event);
			};
			characteristic.addEventListener(type, whileUp);
			this.signal.addEventListener('abort', () => characteristic.removeEventListener(type, whileUp), { once: true });
		}
	}
}

/** `p`, bounded by a timeout and by `signal`, whose reason it then rejects with. */
function withGattTimeout<T>(p: Promise<T>, ms: number, what: string, signal?: AbortSignal): Promise<T> {
	return new Promise<T>((resolve, reject) => {
		const cleanup = (): void => {
			clearTimeout(timer);
			signal?.removeEventListener('abort', onAbort);
		};
		const onAbort = (): void => {
			cleanup();
			reject(signal?.reason);
		};
		const timer = setTimeout(
			() => {
				cleanup();
				reject(new GattTimeoutError(`${what} timed out after ${ms / 1000} s`));
			},
			ms
		);
		signal?.addEventListener('abort', onAbort);
		if (signal?.aborted) onAbort();
		p.then(
			(value) => {
				cleanup();
				resolve(value);
			},
			(error: unknown) => {
				cleanup();
				reject(error);
			}
		);
	});
}

/**
 * Kicks closer together than this collapse into one (rapid tab switches, a
 * `visibilitychange` and a `pageshow` for the same return, a "Retry now" tap
 * right after). Android's `ReconnectKicker` uses the same window.
 */
export const KICK_DEBOUNCE_MS = 1_500;

/** What {@link BleDevice.kick} did. */
export type KickResult =
	/** The backoff / lurk wait was cut short; an attempt starts now. */
	| 'kicked'
	/** An attempt is already running; the fast burst resets when it ends. */
	| 'reset-pending'
	| 'ignored-connected'
	| 'ignored-idle'
	| 'debounced';

/** Exported for tests: the reconnect ladder's wait before `attempt` (1-based). */
export function reconnectDelayMs(attempt: number): number {
	return attempt > RECONNECT_MAX_ATTEMPTS
		? RECONNECT_LURK_DELAY_MS
		: Math.min(RECONNECT_BASE_DELAY_MS * 2 ** (attempt - 1), RECONNECT_MAX_DELAY_MS);
}

/** Exported for tests. */
export const RECONNECT_LADDER = {
	maxAttempts: RECONNECT_MAX_ATTEMPTS,
	lurkDelayMs: RECONNECT_LURK_DELAY_MS,
	advertisementTimeoutMs: RECONNECT_ADVERTISEMENT_TIMEOUT_MS,
	blindEvery: RECONNECT_BLIND_EVERY
} as const;

/** A GATT server with Beacio's one-round-trip connect + discover (iOS only). */
type FastConnectServer = BluetoothRemoteGATTServer & {
	connectAndDiscover?: (services: BluetoothServiceUUID[]) => Promise<unknown>;
};

/**
 * A strictly-serial async operation queue.
 *
 * Web Bluetooth allows one in-flight GATT operation per device; this queue
 * makes that guarantee structural. {@link enqueue} appends an operation and
 * returns a promise for its result; the queued operation does not start until
 * every earlier one has settled (resolved *or* rejected — one failure must not
 * stall the queue). Enqueuing is **synchronous**: the moment {@link enqueue}
 * returns, the operation's place in line is fixed, so a burst of calls made in
 * one synchronous stretch (e.g. the scale's three-command mode sequence) runs
 * in strict call order. {@link enqueueFront} puts an operation ahead of every
 * one still waiting, for a stop: Web Bluetooth can't cancel the operation in
 * flight, but a stop needn't wait behind the rest (Decenza's `writeUrgent`).
 * An operation never starts inside the call that queued it.
 */
export class GattQueue {
	/** The operations waiting, in the order they will start. */
	readonly #waiting: Array<() => void> = [];
	/** An operation is in flight. */
	#busy = false;

	/** Append `operation`. Returns a promise that settles with its result. */
	enqueue<T>(operation: () => Promise<T>): Promise<T> {
		return this.#add(operation, false);
	}

	/** Put `operation` ahead of every waiting one; it still waits for the one
	 *  in flight. */
	enqueueFront<T>(operation: () => Promise<T>): Promise<T> {
		return this.#add(operation, true);
	}

	#add<T>(operation: () => Promise<T>, front: boolean): Promise<T> {
		return new Promise<T>((resolve, reject) => {
			const start = (): void => {
				let result: Promise<T>;
				try {
					result = operation();
				} catch (error) {
					result = Promise.reject(error);
				}
				// One failed GATT call must not stall the queue.
				void result.then(resolve, reject).finally(() => {
					this.#busy = false;
					this.#next();
				});
			};
			if (front) this.#waiting.unshift(start);
			else this.#waiting.push(start);
			queueMicrotask(() => this.#next());
		});
	}

	#next(): void {
		if (this.#busy) return;
		const start = this.#waiting.shift();
		if (start === undefined) return;
		this.#busy = true;
		start();
	}
}

/**
 * A live connection to one BLE device, over Web Bluetooth GATT.
 *
 * Created by {@link requestDevice}. Owns its `BluetoothDevice`, GATT server,
 * the shared `characteristicvaluechanged` listener, a per-device serial GATT
 * operation queue, and an auto-reconnect backoff loop. `connectionState`
 * tracks the link; `disconnect()` is idempotent and suppresses reconnect.
 *
 * Implements the transport-agnostic {@link De1Transport} interface so
 * the orchestrator + `de1.ts` can swap in a future USB / mock
 * transport without code changes. The class keeps its
 * full public surface for back-compat — the interface is a subset.
 */
export class BleDevice implements De1Transport {
	/** Coarse link state — read by the managers to drive their UI state. */
	connectionState: ConnState = 'disconnected';

	/** The single sink every notification on this device is dispatched to. */
	private sink: NotificationSink | null = null;

	/**
	 * Per-device serial GATT operation queue. Every GATT call — connect,
	 * service / characteristic resolution, notification subscribe, write —
	 * funnels through this so two operations never overlap.
	 */
	private readonly gattQueue = new GattQueue();
	private readonly connectAbort = new AbortController();
	private connectRole: ConnectRole = 'cup-scale';
	private serviceUuids: readonly string[] = [];

	/**
	 * The device's subscription set — every (service, characteristic) pair
	 * passed to {@link startNotifications}. Recorded so the auto-reconnect loop
	 * can replay them after a drop. A `Map` keyed by characteristic UUID keeps
	 * it de-duplicated.
	 */
	private readonly subscriptions = new Map<string, Subscription>();

	/**
	 * `true` once {@link disconnect} has been called — a *deliberate* teardown.
	 * Suppresses the auto-reconnect loop: a user-initiated disconnect must stay
	 * disconnected. An unexpected `gattserverdisconnected` leaves this `false`,
	 * which is what arms the reconnect.
	 */
	private userDisconnected = false;
	/** The latest link this device brought up, ended or not. */
	private link: Link | null = null;

	/** `true` while the auto-reconnect backoff loop is running. */
	private reconnecting = false;

	/**
	 * `true` while the owner checks a fresh link — its connect or re-seed
	 * program is running (see {@link holdReconnect}). A drop meanwhile is
	 * noted, not acted on, until {@link releaseReconnect}.
	 */
	private held = false;

	/**
	 * The ladder position a loop started by {@link releaseReconnect} resumes
	 * from when the held link turned out hollow — the attempt that recovered
	 * it. Null before the first reconnect.
	 */
	private heldCarry: number | null = null;

	/** The attempt number that last recovered the link (0 = kicked, null = none). */
	private lastRecoveredAttempt: number | null = null;

	private consecutiveAdvertisementMisses = 0;

	/** Aborts the reconnect loop's current backoff / lurk wait — see {@link kick}. */
	private waitAbort: AbortController | null = null;

	/** The trigger of the kick that aborted {@link waitAbort}. */
	private kickTrigger: ReconnectTrigger | null = null;

	/** A kick that landed mid-attempt: reset the burst when the attempt ends. */
	private resetRequested = false;

	/** `performance.now()` of the last accepted kick, for the debounce. */
	private lastKickAtMs: number | null = null;

	/** The reconnect-timeline key ("DE1" / "Scale"); null = don't record. */
	private timelineLabel: string | null = null;

	/** Whether the owner marks `post-connect` after READY (the DE1's profile sync). */
	private timelineExpectsPostConnect = false;

	/**
	 * The `characteristicvaluechanged` handler — one per device. Each link
	 * attaches it to the characteristics it subscribes to ({@link Link.listen}).
	 */
	private readonly onValueChanged = (event: Event): void => {
		const target = event.target as BluetoothRemoteGATTCharacteristic;
		const value = target.value;
		if (value === null || value === undefined || this.sink === null) {
			return;
		}
		// Stamp at delivery, before the sink runs — the same monotonic clock
		// the core expects, mirroring the Android transport's arrival stamp.
		const atMs = performance.now();
		this.sink({
			characteristic: target.uuid.toLowerCase(),
			// Respect the DataView's window (review #34): Web Bluetooth hands
			// back zero-offset views today, but slicing the whole backing
			// buffer decodes garbage the moment that assumption breaks. Same
			// shape readCharacteristic uses.
			data: new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice(),
			atMs
		});
	};

	/**
	 * Handler for the device's `gattserverdisconnected` event.
	 *
	 * The link dropped. If {@link disconnect} caused it the drop is expected —
	 * settle on `disconnected` and notify listeners. Otherwise it is an
	 * *unexpected* drop: enter `reconnecting` and arm the backoff loop, which
	 * runs without a user gesture.
	 */
	private readonly onGattDisconnected = (): void => {
		this.endLink();
		if (this.userDisconnected) {
			this.connectionState = 'disconnected';
			this.notifyDisconnected();
			return;
		}
		// Unexpected drop — if a reconnect loop is already running, let it be.
		if (this.reconnecting) {
			return;
		}
		this.connectionState = 'reconnecting';
		// The owner's program is still running on this link: it fails on its
		// own, and releaseReconnect() starts the one loop afterwards. Starting
		// it here would race the program (a second seed pass over a link the
		// loop is replacing).
		if (this.held) {
			this.notifyStateChanged();
			return;
		}
		this.notifyStateChanged();
		void this.runReconnectLoop();
	};

	private readonly onDisconnectedListeners = new Set<() => void>();

	private readonly onLinkEndedListeners = new Set<() => void>();

	private readonly onStateChangedListeners = new Set<(state: ConnState) => void>();

	private readonly onReconnectAttemptListeners = new Set<(attempt: number) => void>();

	private readonly onReconnectedListeners = new Set<() => void>();

	private readonly onAdvertisementListeners = new Set<(rssi: number | null) => void>();

	private readonly onOverflowListeners = new Set<
		(characteristic: string, evicted: number) => void
	>();

	/**
	 * Safari (via Beacio) drops notifications under sustained load and says so
	 * with a `beacio:overflow` event on the characteristic. Surfaced, not
	 * recovered: the DE1 and scale streams are state snapshots, so the next
	 * notification resynchronises.
	 */
	private readonly onOverflow = (event: Event): void => {
		const target = event.target as BluetoothRemoteGATTCharacteristic;
		const detail = (event as CustomEvent<{ evictedCount?: number } | null>).detail;
		const evicted = typeof detail?.evictedCount === 'number' ? detail.evictedCount : 1;
		const uuid = target.uuid.toLowerCase();
		this.droppedSinceReport.set(uuid, (this.droppedSinceReport.get(uuid) ?? 0) + evicted);
		// Report the first drop at once, then at most one summed report per
		// window, so a sustained overload can't flood the event log.
		if (this.overflowTimer !== null) return;
		this.reportDropped();
		this.overflowTimer = setTimeout(() => {
			this.overflowTimer = null;
			this.reportDropped();
		}, OVERFLOW_REPORT_MS);
	};

	/** Notifications dropped since the last report, by characteristic. */
	private readonly droppedSinceReport = new Map<string, number>();

	private overflowTimer: ReturnType<typeof setTimeout> | null = null;

	private reportDropped(): void {
		for (const [uuid, evicted] of this.droppedSinceReport) {
			this.onOverflowListeners.forEach((l) => l(uuid, evicted));
		}
		this.droppedSinceReport.clear();
	}

	constructor(
		/** The underlying Web Bluetooth device. */
		readonly device: BluetoothDevice,
		/** Where reconnect episodes are recorded (the app-wide recorder by default). */
		private readonly timeline: ReconnectTimelineRecorder = reconnectTimelines,
		/** Monotonic clock for the kick debounce. */
		private readonly nowMs: () => number = () => performance.now()
	) {
		device.addEventListener('gattserverdisconnected', this.onGattDisconnected);
	}

	/** The device's advertised / chosen name, for logs and the scale codec. */
	get name(): string {
		return this.device.name ?? 'Unknown device';
	}

	/**
	 * The browser's opaque, per-origin stable identifier for this device — the
	 * `BluetoothDevice.id`. Distinct from the advertised name (which a DE1's
	 * Nordic module may show as "nRF5x"); surfaced in the connection
	 * diagnostics so the user can pin down exactly which device was selected.
	 */
	get id(): string {
		return this.device.id;
	}

	/**
	 * Register the single sink every notification on this device dispatches
	 * to. One sink per device preserves cross-characteristic arrival order —
	 * the web equivalent of the Android managers merging characteristic flows.
	 * The sink is retained across reconnects and re-attached automatically.
	 */
	setSink(sink: NotificationSink): void {
		if (this.userDisconnected) return; // single-use: a stale program can't re-arm it
		this.sink = sink;
	}

	/**
	 * Register a callback for a *terminal* disconnect — a user-initiated
	 * {@link disconnect} (the backoff loop never gives up on its own). Not
	 * fired for a transient drop that the loop recovers.
	 */
	onDisconnected(listener: () => void): void {
		this.onDisconnectedListeners.add(listener);
	}

	/** Register a callback for each link's end — see {@link De1Transport.onLinkEnded}. */
	onLinkEnded(listener: () => void): void {
		this.onLinkEndedListeners.add(listener);
	}

	/**
	 * Register a callback for every {@link connectionState} transition — lets
	 * a manager surface `reconnecting` without polling.
	 */
	onStateChanged(listener: (state: ConnState) => void): void {
		this.onStateChangedListeners.add(listener);
	}

	/**
	 * Register a callback fired at the start of each reconnect attempt, with
	 * the 1-based attempt number — drives a "Reconnecting… (attempt N)" line.
	 */
	onReconnectAttempt(listener: (attempt: number) => void): void {
		this.onReconnectAttemptListeners.add(listener);
	}

	/**
	 * Register a callback fired once after the auto-reconnect loop has fully
	 * recovered the link — GATT back up, subscriptions replayed. Lets a manager
	 * re-run any post-connect work (e.g. a scale settings query).
	 */
	onReconnected(listener: () => void): void {
		this.onReconnectedListeners.add(listener);
	}

	/**
	 * Register a callback for each advertisement the reconnect loop hears while
	 * watching for this device, with its RSSI (dBm, or null).
	 */
	onAdvertisement(listener: (rssi: number | null) => void): void {
		this.onAdvertisementListeners.add(listener);
	}

	/** Register a callback for notifications the browser dropped (Safari / Beacio). */
	onNotificationOverflow(listener: (characteristic: string, evicted: number) => void): void {
		this.onOverflowListeners.add(listener);
	}

	/**
	 * Record this device's reconnect episodes under `label` ("DE1" / "Scale").
	 * `expectPostConnect`: the owner marks `post-connect` once its after-READY
	 * work (the DE1's profile sync) is done.
	 */
	setReconnectTimeline(label: string, expectPostConnect = false): void {
		this.timelineLabel = label;
		this.timelineExpectsPostConnect = expectPostConnect;
	}

	/** Whose link this is, for the shared connect slot: the cup scale's unless set. */
	setConnectRole(role: ConnectRole): void {
		this.connectRole = role;
	}

	/**
	 * Attempt a reconnect NOW — the tab came back into view, or the user
	 * tapped "Retry now". Cuts the backoff / 60 s lurk wait short and resets
	 * the ladder to the fast burst. Rules (pinned by `transport.vitest.ts`):
	 * a no-op while connected or after a deliberate {@link disconnect};
	 * debounced; and never a second concurrent attempt — a kick mid-attempt
	 * only asks for the burst to restart when that attempt ends.
	 */
	kick(trigger: ReconnectTrigger): KickResult {
		if (this.userDisconnected) return 'ignored-idle';
		if (!this.reconnecting) {
			return this.connectionState === 'connected' ? 'ignored-connected' : 'ignored-idle';
		}
		const now = this.nowMs();
		if (this.lastKickAtMs !== null && now - this.lastKickAtMs < KICK_DEBOUNCE_MS) {
			return 'debounced';
		}
		this.lastKickAtMs = now;
		if (this.waitAbort !== null) {
			this.kickTrigger = trigger;
			this.waitAbort.abort();
			return 'kicked';
		}
		this.resetRequested = true;
		return 'reset-pending';
	}

	/**
	 * Connect the GATT server. Resolves once connected; rejects on failure.
	 * The `requestDevice` chooser already happened in {@link requestDevice}.
	 *
	 * The connect is queued so it cannot overlap another GATT operation on
	 * this device. Connect and primary service discovery share a slot across
	 * devices.
	 */
	async connectGatt(): Promise<void> {
		this.assertLive();
		this.connectionState = 'connecting';
		this.notifyStateChanged();
		try {
			this.assertUp(await this.connectGattRaw());
			this.connectionState = 'connected';
			this.notifyStateChanged();
		} catch (error) {
			if (!this.userDisconnected) {
				this.connectionState = 'failed';
				this.notifyStateChanged();
			}
			throw error;
		}
	}

	/**
	 * The primary GATT service UUIDs found during connect (lowercased) — passed to
	 * `core.connectScale` so a distinctive service can identify the scale when
	 * the advertised name doesn't. Best-effort: some platforms reject
	 * `getPrimaryServices` if nothing is cached/accessible, in which case
	 * identification falls back to the name.
	 */
	async discoveredServiceUuids(): Promise<readonly string[]> {
		return this.userDisconnected || !this.device.gatt?.connected ? [] : this.serviceUuids;
	}

	/** Read the primary services within the connect slot so discovery cannot overlap another connect. */
	private async discoverServiceUuids(gatt: BluetoothRemoteGATTServer, link: Link): Promise<readonly string[]> {
		try {
			// Bounded like every other GATT operation: an answer that never
			// comes would hold the connect slot (and the UI's "Connecting…").
			const services = await this.runOn(link, 'service discovery', () => gatt.getPrimaryServices());
			return services.map((s) => s.uuid.toLowerCase());
		} catch (error) {
			this.assertLive();
			if (!gatt.connected) throw error;
			return [];
		}
	}

	/**
	 * The raw queued `gatt.connect()` — used by both {@link connectGatt} and
	 * the reconnect loop, so it does not touch {@link connectionState} itself.
	 */
	private connectGattRaw(services: readonly string[] = []): Promise<Link> {
		return this.gattQueue.enqueue(async () => {
			const gatt = this.device.gatt as FastConnectServer | undefined;
			if (gatt === undefined) {
				throw new Error('Device exposes no GATT server');
			}
			// Web Bluetooth's `gatt.connect()` fails intermittently for some
			// peripherals ("Connection attempt failed" / NetworkError) — several
			// scales (Bookoo included) are notorious for it — where an immediate
			// retry succeeds. Try a few times with a short backoff before surfacing
			// the failure; the DE1 path benefits from the same resilience.
			const attempts = 3;
			const backoffMs = 400;
			let lastError: unknown;
			for (let attempt = 1; attempt <= attempts; attempt++) {
				// A retry after a deliberate disconnect could outlive a
				// replacement connect and interfere with its shared link (audit r10 L-1).
				this.assertLive();
				try {
					const link = await withConnectGate(this.connectRole, this.connectAbort.signal, () => this.connectAndDiscover(gatt, services));
					this.assertUp(link);
					return link;
				} catch (error) {
					this.assertLive();
					// Quick retries are for flaky-but-fast failures. After a timeout
					// the reconnect loop's backoff takes over (#1055 review).
					if (error instanceof GattTimeoutError) throw error;
					lastError = error;
					if (attempt < attempts) {
						await abortableSleep(backoffMs, this.connectAbort.signal);
					}
				}
			}
			throw lastError;
		});
	}

	private async connectAndDiscover(gatt: FastConnectServer, services: readonly string[]): Promise<Link> {
		// A disconnected device never connects again. Check after waiting for
		// the slot and before checking the shared GATT server: a replacement
		// device on the same DE1 may have connected it (audit r10 L-1).
		this.assertLive();
		const wasConnected = gatt.connected;
		// Beacio's iOS bridge can connect and discover the services we
		// will replay in one round-trip through the extension, saving a
		// separate lookup per service.
		const fastConnect = !wasConnected && services.length > 0 ? gatt.connectAndDiscover : undefined;
		if (!wasConnected) {
			try {
				const connecting = typeof fastConnect === 'function'
					? fastConnect.call(gatt, [...services])
					: gatt.connect();
				await withGattTimeout(
					connecting,
					GATT_CONNECT_TIMEOUT_MS,
					'GATT connect',
					this.connectAbort.signal
				);
			} catch (error) {
				// Abandon a hung connect before handing off the slot: Chromium
				// cancels a pending connect on `disconnect()`. A deliberate
				// disconnect already abandoned it, and the shared server may now
				// carry a replacement's link (#1055 review).
				if (error instanceof GattTimeoutError && !this.userDisconnected) gatt.disconnect();
				throw error;
			}
			this.assertLive();
		}
		this.consecutiveAdvertisementMisses = 0;
		const link = this.linkUp();
		if (typeof fastConnect === 'function') return link;
		if (this.reconnecting && this.timelineLabel !== null) {
			this.timeline.mark(this.timelineLabel, 'discover');
			this.assertLive();
		}
		this.serviceUuids = await this.discoverServiceUuids(gatt, link);
		return link;
	}

	/** GATT is connected: its link, the one there is if only its setup is tried again. */
	private linkUp(): Link {
		if (this.link !== null && this.isUp(this.link)) return this.link;
		this.endLink();
		this.link = new Link();
		return this.link;
	}

	/** The one way a link ends, whatever ended it. Its end is told once. */
	private endLink(): void {
		if (this.link === null || this.link.ended) return;
		this.link.end(new LinkEndedError(false, this.userDisconnected ? DEVICE_DISCONNECTED : undefined));
		this.onLinkEndedListeners.forEach((listener) => listener());
	}

	private isUp(link: Link): boolean {
		return this.link === link && !link.ended && this.device.gatt?.connected === true;
	}

	/** Refuse an operation whose link has ended, or whose device was dropped. */
	private assertUp(link: Link): void {
		this.assertLive();
		if (!this.isUp(link)) throw new LinkEndedError();
	}

	/**
	 * Run one GATT operation of `link`. It ends with the link, and a result
	 * that comes as the link has ended is none: it says nothing of the device
	 * now.
	 *
	 * Its time limit runs from its start, not from when it was queued. An
	 * operation that never settles means the link is wedged: drop it, which
	 * frees the queue and hands recovery to the reconnect loop like any other
	 * drop (not if `optional`). Only its own link: the browser shares one GATT
	 * server per device, so a late timeout could otherwise drop a replacement's
	 * (#1055 review).
	 */
	private async runOn<T>(link: Link, what: string, operation: () => Promise<T>, optional = false): Promise<T> {
		this.assertUp(link);
		let result: T;
		try {
			result = await withGattTimeout(
				operation(),
				optional ? OPTIONAL_SUBSCRIBE_TIMEOUT_MS : GATT_OP_TIMEOUT_MS,
				what,
				link.signal
			);
		} catch (error) {
			if (error instanceof GattTimeoutError && !optional && this.isUp(link)) {
				this.endLink();
				this.device.gatt?.disconnect();
			}
			throw error;
		}
		this.assertUp(link);
		return result;
	}

	/**
	 * Queue one GATT operation ({@link runOn}) on the link that is up now,
	 * `front` ahead of every waiting one. Rejects at once with no link, and at
	 * its turn if the link has ended by then. `done` and `failed` hear of the
	 * outcome before the next queued operation runs.
	 */
	private onLink<T>(
		what: string,
		step: (link: Link, write: { given: boolean }) => Promise<T>,
		{ front = false, optional, done, failed }: { front?: boolean; optional?: boolean; done?: (result: T) => void; failed?: () => void } = {}
	): Promise<T> {
		const link = this.link;
		const operation = async (): Promise<T> => {
			const write = { given: false };
			let result: T;
			try {
				this.assertLive();
				if (link === null) throw new LinkEndedError();
				result = await this.runOn(link, what, () => step(link, write), optional);
			} catch (error) {
				failed?.();
				// The browser may refuse a write for a drop it tells of only later.
				const lost = error instanceof LinkEndedError || (!(error instanceof GattTimeoutError) && link !== null && !this.isUp(link));
				throw write.given && lost ? new LinkEndedError(true, describeError(error)) : error;
			}
			done?.(result);
			return result;
		};
		if (link === null || !this.isUp(link)) return operation();
		return front ? this.gattQueue.enqueueFront(operation) : this.gattQueue.enqueue(operation);
	}

	/**
	 * Resolve a characteristic of `serviceUuid`, caching it for later writes.
	 * The service / characteristic lookups are queued so they cannot overlap
	 * another GATT operation on this device.
	 */
	getCharacteristic(
		serviceUuid: string,
		characteristicUuid: string
	): Promise<BluetoothRemoteGATTCharacteristic> {
		return this.onLink('characteristic lookup', (link) => this.resolveCharacteristic(link, serviceUuid, characteristicUuid));
	}

	/**
	 * Resolve and cache a characteristic. The body of {@link getCharacteristic}
	 * and the reconnect-time replay — kept un-queued so the reconnect loop can
	 * call it from inside its own single queued step without self-deadlocking.
	 */
	private async resolveCharacteristic(
		link: Link,
		serviceUuid: string,
		characteristicUuid: string
	): Promise<BluetoothRemoteGATTCharacteristic> {
		const gatt = this.device.gatt;
		if (gatt === undefined || !gatt.connected) {
			throw new Error('GATT not connected');
		}
		const service = await gatt.getPrimaryService(serviceUuid);
		this.assertUp(link);
		const characteristic = await service.getCharacteristic(characteristicUuid);
		this.assertUp(link);
		link.characteristics.set(characteristicUuid.toLowerCase(), characteristic);
		return characteristic;
	}

	/**
	 * Subscribe to notifications on a characteristic. Web Bluetooth enables the
	 * CCCD as a side effect of `startNotifications()`. Every value-change
	 * routes to the device's single sink — see {@link setSink}.
	 *
	 * The pair is recorded in the subscription set so the auto-reconnect loop
	 * can replay it after a drop. The whole resolve-attach-subscribe sequence
	 * runs as one queued GATT step.
	 */
	async startNotifications(serviceUuid: string, characteristicUuid: string): Promise<void> {
		await this.onLink('subscribe', (link) => this.subscribeRaw(link, serviceUuid, characteristicUuid));
		// Record only after a successful subscribe, so a failed attempt is not
		// replayed on reconnect. Keyed by characteristic UUID — de-duplicated.
		this.subscriptions.set(characteristicUuid.toLowerCase(), {
			serviceUuid,
			characteristicUuid
		});
	}

	/**
	 * Subscribe to a characteristic the link works without — see
	 * {@link De1Transport.startOptionalNotifications}. A timeout doesn't cost
	 * the link. Not recorded, so never replayed.
	 */
	startOptionalNotifications(
		serviceUuid: string,
		characteristicUuid: string,
		guard: () => boolean
	): Promise<boolean> {
		return this.onLink(
			'optional subscribe',
			async (link) => {
				if (!guard()) return false;
				await this.subscribeRaw(link, serviceUuid, characteristicUuid);
				return true;
			},
			{ optional: true }
		);
	}

	/**
	 * Resolve a characteristic, attach the value-change listener, and enable
	 * notifications. The un-queued body of {@link startNotifications}, also
	 * called by the reconnect loop's replay.
	 */
	private async subscribeRaw(link: Link, serviceUuid: string, characteristicUuid: string): Promise<void> {
		const characteristic = await this.resolveCharacteristic(link, serviceUuid, characteristicUuid);
		link.listen(characteristic, {
			characteristicvaluechanged: this.onValueChanged,
			'beacio:overflow': this.onOverflow
		});
		await characteristic.startNotifications();
	}

	/**
	 * Write `data` to a characteristic. Used for scale command writes; the
	 * exact bytes come from the core via `Command.WriteScale`.
	 *
	 * The whole resolve-then-write is one queued GATT step, so a burst of
	 * writes (the scale's three-command mode sequence) runs strictly serially
	 * and cannot collide with a notification subscribe or a reconnect.
	 */
	write(
		serviceUuid: string,
		characteristicUuid: string,
		data: Uint8Array,
		withResponse = true
	): Promise<void> {
		return this.onLink('write', async (link, write) => {
			await this.writeNow(link, write, serviceUuid, characteristicUuid, data, withResponse);
		});
	}

	/**
	 * Write `data` only if `guard()` still holds at the write itself — see
	 * {@link De1Transport.writeIf}. The guard runs after every await of the
	 * step (the characteristic lookup included), immediately before
	 * `writeValue`, so nothing it reads can change between its yes and the
	 * write. Resolves `false` (nothing sent) when the guard refuses.
	 */
	writeIf(
		serviceUuid: string,
		characteristicUuid: string,
		data: Uint8Array,
		guard: () => boolean,
		settled?: (written: boolean) => void,
		withResponse = true
	): Promise<boolean> {
		return this.onLink('write', (link, write) => this.writeNow(link, write, serviceUuid, characteristicUuid, data, withResponse, guard), {
			// A refusal is the guard's own answer: its caller knows.
			done: (written) => {
				if (written) settled?.(true);
			},
			failed: () => settled?.(false)
		});
	}

	/**
	 * Write `data` ahead of every queued write, only if `guard()` still holds
	 * at the write itself (as {@link writeIf}) — see
	 * {@link De1Transport.writeUrgent}.
	 */
	writeUrgent(
		serviceUuid: string,
		characteristicUuid: string,
		data: Uint8Array,
		guard: () => boolean,
		acknowledged?: (atMs: number) => void
	): Promise<boolean> {
		return this.onLink('write', (link, write) => this.writeNow(link, write, serviceUuid, characteristicUuid, data, true, guard), {
			front: true,
			// Not in the write itself: one that finishes after its link ended is no word of the next.
			done: (written) => {
				if (written) acknowledged?.(performance.now());
			}
		});
	}

	/**
	 * The un-queued body of {@link write}, {@link writeIf} and
	 * {@link writeUrgent}: resolve the characteristic (cached after the
	 * first lookup) and write. Callers run it
	 * inside one queued step (V3 #10: the copies could drift).
	 *
	 * `guard`, when given, is the last thing before the write: after every
	 * await, with nothing between its answer and `writeValue`. Resolves
	 * `false` when it refuses (nothing sent), `true` once written.
	 */
	private async writeNow(
		link: Link,
		write: { given: boolean },
		serviceUuid: string,
		characteristicUuid: string,
		data: Uint8Array,
		withResponse: boolean,
		guard?: () => boolean
	): Promise<boolean> {
		const characteristic =
			link.characteristics.get(characteristicUuid.toLowerCase()) ??
			(await this.resolveCharacteristic(link, serviceUuid, characteristicUuid));
		if (guard !== undefined && !guard()) return false;
		// `writeValueWithResponse` is the equivalent of the Android
		// transport's acknowledged write; copy into a fresh buffer for a
		// clean ArrayBuffer. `withResponse = false` for characteristics
		// that only accept unacknowledged writes (gen-1/IPS Acaia).
		const buffer = data.slice().buffer;
		write.given = true;
		if (withResponse) {
			await characteristic.writeValueWithResponse(buffer);
		} else {
			await characteristic.writeValueWithoutResponse(buffer);
		}
		return true;
	}

	/**
	 * Read a characteristic's current value. Used for the DE1 `Version`
	 * characteristic, which is a one-shot Read (not a Notify) — there is no
	 * value-change stream, so the manager reads it once after connecting.
	 *
	 * The resolve-then-read runs as one queued GATT step, so it cannot collide
	 * with a notification subscribe, a write, or a reconnect.
	 */
	/** With `optional`, a read that is never answered is given up sooner and leaves the link alone. */
	readCharacteristic(serviceUuid: string, characteristicUuid: string, optional = false): Promise<Uint8Array> {
		return this.onLink('read', async (link) => {
			const characteristic =
				link.characteristics.get(characteristicUuid.toLowerCase()) ??
				(await this.resolveCharacteristic(link, serviceUuid, characteristicUuid));
			const view = await characteristic.readValue();
			return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
		}, { optional });
	}

	/**
	 * A device is single-use after {@link disconnect}: every public GATT
	 * operation (connect, subscribe, read, write, characteristic lookup)
	 * refuses and service discovery reports nothing, so a stale connect
	 * program that outlives its device can't touch the DE1 / scale or feed
	 * the core (audit r10–r12).
	 */
	private assertLive(): void {
		if (this.userDisconnected) throw new LinkEndedError(false, DEVICE_DISCONNECTED);
	}

	/**
	 * Drop the GATT link *without* marking a user disconnect: the browser's
	 * `gattserverdisconnected` then arms the ordinary reconnect loop. For a
	 * link that stopped answering mid-session (the owner's liveness check).
	 * A no-op while already reconnecting or after {@link disconnect}. A link
	 * judged hollow while held goes through {@link releaseReconnect} instead,
	 * which keeps the backoff ladder's place.
	 */
	recycle(): void {
		if (this.userDisconnected || this.reconnecting) return;
		this.endLink();
		this.device.gatt?.disconnect();
	}

	/**
	 * Hold the auto-reconnect loop while the owner checks a fresh link: its
	 * connect program (first connect) or the re-seed after a reconnect. A
	 * drop during the hold — including one {@link runOn} forces on a hung
	 * read — is noted, not acted on, so no loop races the owner's program.
	 * Call it synchronously from the `onReconnected` listener so nothing can
	 * slip in between the recovery and the hold. Always end it with
	 * {@link releaseReconnect}.
	 */
	holdReconnect(): void {
		this.held = true;
		// A first connect starts the ladder from the bottom; a re-seed resumes
		// where the loop that recovered this link left off.
		this.heldCarry = this.lastRecoveredAttempt;
		this.lastRecoveredAttempt = null;
	}

	/**
	 * End a {@link holdReconnect}. `healthy`: the owner's program succeeded on
	 * this link. Returns true when the link is up and healthy — the owner may
	 * report ready. Otherwise the link goes to the reconnect loop now (it is
	 * dropped first if still up): one loop, started here. A hollow link
	 * resumes the backoff ladder from the attempt that recovered it, so a
	 * link that keeps coming up hollow backs off, reaches the stuck-link hint
	 * and the lurk tier, instead of retrying at attempt 1 forever. A no-op
	 * (false) after {@link disconnect}.
	 */
	releaseReconnect(healthy: boolean): boolean {
		const wasHeld = this.held;
		const carry = this.heldCarry;
		this.heldCarry = null;
		if (this.userDisconnected) {
			this.held = false;
			return false;
		}
		const gatt = this.device.gatt;
		const up = gatt?.connected === true && this.connectionState === 'connected';
		if (healthy && up) {
			this.held = false;
			return true;
		}
		// Still held while dropping: a synchronous `gattserverdisconnected`
		// is only noted, so the loop below is the only one.
		this.endLink();
		if (gatt?.connected) gatt.disconnect();
		this.held = false;
		if (!this.reconnecting) {
			this.connectionState = 'reconnecting';
			this.notifyStateChanged();
			void this.runReconnectLoop(wasHeld ? carry : null);
		}
		return false;
	}

	/**
	 * Disconnect the GATT server and drop the device's listeners. Idempotent.
	 *
	 * Marks the teardown *deliberate*, which suppresses the auto-reconnect loop
	 * — a user-initiated disconnect must stay disconnected.
	 */
	disconnect(): void {
		this.userDisconnected = true;
		this.endLink();
		if (this.reconnecting && this.timelineLabel !== null) {
			this.timeline.end(this.timelineLabel, 'cancelled');
		}
		this.reconnecting = false;
		// End a pending backoff wait now rather than leaving a timer to fire.
		this.waitAbort?.abort();
		// Also when not connected: on current Chromium `disconnect()` aborts a
		// GATT connect still in flight (a reconnect attempt); `connectGattRaw`
		// starts no new one once `userDisconnected` is set (audit r9 / r10 L-1).
		const gatt = this.device.gatt;
		if (gatt !== undefined) {
			gatt.disconnect();
		}
		this.connectAbort.abort(new Error(DEVICE_DISCONNECTED));
		// A device is single-use after a disconnect: drop its sink (and refuse
		// a new one, see setSink) so a link that connected anyway (a browser
		// that doesn't cancel a pending connect, or characteristics shared
		// with a replacement on the same device) feeds nothing more (audit r11
		// L-1).
		this.sink = null;
		if (this.overflowTimer !== null) clearTimeout(this.overflowTimer);
		this.overflowTimer = null;
		this.connectionState = 'disconnected';
		this.notifyStateChanged();
	}

	/**
	 * The auto-reconnect backoff loop — Nordic's auto-reconnect, ported.
	 *
	 * Runs after an *unexpected* drop. Each attempt waits an exponentially
	 * growing delay (≈500 ms, doubling, capped at 30 s), then reconnects GATT,
	 * re-resolves and replays every recorded subscription, and re-stamps the
	 * link `connected`. The sink is untouched — it is replayed implicitly because the re-attached listeners
	 * dispatch to the same `sink` field.
	 *
	 * After {@link RECONNECT_MAX_ATTEMPTS} failed fast attempts the loop drops
	 * to a quiet persistent tier — one attempt every
	 * {@link RECONNECT_LURK_DELAY_MS} for as long as the session lasts — rather
	 * than stranding the device until a manual tap (Android's supervisor has
	 * the same tier; Decenza's ladders end in a 60 s / 5 min forever-tier and
	 * de1app retries continuously). Attempt notifications stop after the burst
	 * so the status line isn't spammed every cycle; the `reconnecting` state
	 * (and its pip) persists. Only a deliberate disconnect ends the loop.
	 *
	 * `startAttempt` resumes the ladder after a hollow link (see
	 * {@link releaseReconnect}), even if a kick had reset it to 0.
	 */
	private async runReconnectLoop(startAttempt: number | null = null): Promise<void> {
		this.reconnecting = true;
		const label = this.timelineLabel;
		if (label !== null) this.timeline.begin(label, 'drop');
		// Clamped so days of slow retries can't grow the counter without bound.
		let attempt = Math.min(startAttempt ?? 0, RECONNECT_MAX_ATTEMPTS + 1);
		// Whether this outage has been announced: a kick before the first
		// backoff ends must not skip that.
		let announced = attempt > 0;
		let needsAdvertisement = startAttempt !== null;
		while (true) {
			// A deliberate disconnect during the wait aborts the loop.
			if (this.userDisconnected) {
				this.reconnecting = false;
				return;
			}
			// A kick that landed while the previous attempt ran couldn't start a
			// second attempt — it asked for the fast burst back instead.
			const reset = this.resetRequested;
			if (reset) {
				this.resetRequested = false;
				attempt = 0;
			}
			attempt = Math.min(attempt + 1, RECONNECT_MAX_ATTEMPTS + 1);
			let lurking = attempt > RECONNECT_MAX_ATTEMPTS;
			if (label !== null) this.timeline.mark(label, 'backoff');
			// The wait is interruptible: a kick (the tab coming back into view,
			// "Retry now") ends it early — attempt now, then 500 ms, 1 s, … —
			// instead of sitting out a lurk timer Chrome throttles in hidden tabs.
			let { kickedBy } = await this.waitOrKick((signal) =>
				abortableSleep(reconnectDelayMs(attempt), signal)
			);
			if (this.userDisconnected) {
				this.reconnecting = false;
				return;
			}
			// An accessory's search shares the radio with a running shot too.
			if (kickedBy === null && this.connectRole === 'accessory') {
				({ kickedBy } = await this.waitOrKick(shotHoldOver));
				if (this.userDisconnected) {
					this.reconnecting = false;
					return;
				}
			}
			let missedAdvertisement = false;
			if (
				kickedBy === null &&
				!reset &&
				needsAdvertisement &&
				typeof this.device.watchAdvertisements === 'function'
			) {
				if (label !== null) this.timeline.mark(label, 'scan');
				const scan = await this.waitOrKick((signal) =>
					waitForAdvertisement(this.device, signal, RECONNECT_ADVERTISEMENT_TIMEOUT_MS, (event) => {
						const rssi = (event as Event & { rssi?: number | null }).rssi;
						this.onAdvertisementListeners.forEach((l) => l(typeof rssi === 'number' ? rssi : null));
					})
				);
				if (this.userDisconnected) {
					this.reconnecting = false;
					return;
				}
				kickedBy = scan.kickedBy;
				if (scan.result.outcome === 'advertised') this.consecutiveAdvertisementMisses = 0;
				missedAdvertisement = scan.result.outcome === 'timeout' && scan.result.watched;
			}
			if (kickedBy !== null) {
				attempt = 0;
				lurking = true; // a kicked attempt isn't a numbered burst step
				if (label !== null) this.timeline.begin(label, kickedBy);
			}
			if (!lurking) {
				this.notifyReconnectAttempt(attempt);
				announced = true;
			} else if (!announced) {
				this.notifyReconnectAttempt(1);
				announced = true;
			}
			if (label !== null) this.timeline.attemptStarted(label);
			if (missedAdvertisement && kickedBy === null) {
				this.consecutiveAdvertisementMisses++;
				if (this.consecutiveAdvertisementMisses % RECONNECT_BLIND_EVERY !== 0) {
					if (label !== null) this.timeline.attemptFailed(label, 'No advertisement received');
					continue;
				}
			}
			needsAdvertisement = true;
			try {
				await this.reconnectAndReplay();
				// A user disconnect landed WHILE this attempt was in flight —
				// it couldn't cancel the promise, so honour it now instead of
				// resurrecting the link as a ghost session (review #34).
				if (this.userDisconnected) {
					this.reconnecting = false;
					this.disconnect();
					return;
				}
				// Recovered.
				this.reconnecting = false;
				this.resetRequested = false;
				this.lastRecoveredAttempt = attempt;
				this.connectionState = 'connected';
				if (label !== null) this.timeline.ready(label, this.timelineExpectsPostConnect);
				this.notifyStateChanged();
				this.notifyReconnected();
				return;
			} catch (error) {
				// This attempt failed — fall through to the next iteration.
				// A `userDisconnected` flip between attempts is caught at the
				// top of the loop.
				if (label !== null) {
					this.timeline.attemptFailed(
						label,
						error instanceof Error ? error.message : String(error)
					);
				}
			}
		}
	}

	/**
	 * Make a backoff or advertisement wait interruptible by kick or disconnect.
	 * An advertisement wait reports `watched` only if the watch started and the
	 * browser was still watching at the end. It can stop when the page is hidden,
	 * so a quiet wait it didn't watch through still gets a blind attempt.
	 */
	private async waitOrKick<T>(wait: (signal: AbortSignal) => Promise<T>): Promise<{
		result: T;
		kickedBy: ReconnectTrigger | null;
	}> {
		const abort = new AbortController();
		if (this.userDisconnected) abort.abort();
		this.waitAbort = abort;
		this.kickTrigger = null;
		try {
			const result = await wait(abort.signal);
			return { result, kickedBy: this.kickTrigger };
		} finally {
			this.waitAbort = null;
			this.kickTrigger = null;
		}
	}

	/**
	 * One reconnect attempt: reconnect GATT, then re-resolve and replay every
	 * recorded subscription: a fresh setup of the new link, in the queue like
	 * all GATT work.
	 */
	private async reconnectAndReplay(): Promise<void> {
		const label = this.timelineLabel;
		if (label !== null) this.timeline.mark(label, 'gatt');
		const services = new Set([...this.subscriptions.values()].map((s) => s.serviceUuid));
		const link = await this.connectGattRaw([...services]);
		// Web Bluetooth discovers services lazily. Even after primary service
		// discovery, resolving each characteristic and subscribing share one span.
		if (label !== null) this.timeline.mark(label, 'subscribe');
		// Replay subscriptions in their recorded order; each is one queued step
		// so they never overlap.
		for (const sub of this.subscriptions.values()) {
			await this.onLink('resubscribe', (l) => this.subscribeRaw(l, sub.serviceUuid, sub.characteristicUuid));
		}
		this.assertUp(link);
	}

	private notifyDisconnected(): void {
		this.onDisconnectedListeners.forEach((listener) => listener());
	}

	private notifyStateChanged(): void {
		this.onStateChangedListeners.forEach((listener) => listener(this.connectionState));
	}

	private notifyReconnectAttempt(attempt: number): void {
		this.onReconnectAttemptListeners.forEach((listener) => listener(attempt));
	}

	private notifyReconnected(): void {
		this.onReconnectedListeners.forEach((listener) => listener());
	}
}

/**
 * Resolve after `ms` milliseconds, or as soon as `signal` aborts — the
 * reconnect loop's interruptible backoff wait. Never rejects.
 */
export function abortableSleep(ms: number, signal: AbortSignal): Promise<void> {
	return new Promise((resolve) => {
		if (signal.aborted) {
			resolve();
			return;
		}
		const timer = setTimeout(done, ms);
		function done(): void {
			clearTimeout(timer);
			signal.removeEventListener('abort', done);
			resolve();
		}
		signal.addEventListener('abort', done, { once: true });
	});
}

/** `0000a00d-0000-1000-8000-00805f9b34fb` → `A00D`, for log lines. */
export function shortUuid(uuid: string): string {
	return /^0000[0-9a-f]{4}-0000-1000-8000-00805f9b34fb$/i.test(uuid)
		? uuid.slice(4, 8).toUpperCase()
		: uuid;
}

/**
 * The status line for an advertisement heard while reconnecting — shared by
 * the DE1 and scale managers. `label` is the device as the user knows it.
 */
export function advertisingStatus(label: string, rssi: number | null): string {
	return `${label} is advertising${rssi === null ? '' : ` (${rssi} dBm)`} — reconnecting`;
}

/** The status line for notifications the browser dropped under load (Safari / Beacio). */
export function droppedNotificationsStatus(
	label: string,
	characteristic: string,
	evicted: number
): string {
	return `${label}: the browser dropped ${evicted} notification${evicted === 1 ? '' : 's'} (${shortUuid(characteristic)})`;
}

/**
 * Whether `requestDevice()` rejected because the user dismissed the chooser
 * (Chrome: `NotFoundError` "User cancelled the requestDevice() chooser.") —
 * a choice, not a failure. Other `NotFoundError`s (no adapter, Bluetooth off)
 * stay failures.
 */
export function isChooserCancelled(error: unknown): boolean {
	const e = error as { name?: unknown; message?: unknown } | null;
	return (
		(e?.name === 'NotFoundError' || e?.name === 'AbortError') &&
		typeof e.message === 'string' &&
		/cancel/i.test(e.message)
	);
}

/** `true` when the running browser exposes the Web Bluetooth API. */
export function isWebBluetoothSupported(): boolean {
	return typeof navigator !== 'undefined' && navigator.bluetooth !== undefined;
}

/**
 * Pop the browser device chooser and wrap the chosen device.
 *
 * This is the web replacement for the Android `BleScanner` — `requestDevice`
 * both discovers and selects, and **must run inside a user gesture** (a click
 * handler). `filters` carries the name-prefix match; `optionalServices` lists
 * every GATT service the shell will later access (Web Bluetooth blocks access
 * to un-listed services).
 *
 * Rejects if the user dismisses the chooser or the browser lacks Web
 * Bluetooth.
 */
export async function requestDevice(options: RequestDeviceOptions): Promise<BleDevice> {
	if (!isWebBluetoothSupported()) {
		throw new Error('Web Bluetooth is not available in this browser');
	}
	const device = await navigator.bluetooth.requestDevice(options);
	return new BleDevice(device);
}
