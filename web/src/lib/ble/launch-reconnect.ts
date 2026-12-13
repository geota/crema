/**
 * `#lib/ble/launch-reconnect.js` — reconnect the DE1 and scale the user last
 * connected, automatically, when the app starts.
 *
 * Web Bluetooth only opens its device chooser from a click, so a PWA can't
 * scan for a machine at launch the way Android does. Where the browser
 * exposes `navigator.bluetooth.getDevices()` (the devices this site was
 * already allowed to use), it can find the remembered device without a
 * chooser, wait for it to advertise (`watchAdvertisements()`, when present)
 * and connect. Chrome keeps `getDevices()` behind
 * `chrome://flags/#enable-experimental-web-platform-features` (plus
 * `#enable-web-bluetooth-new-permissions-backend` for permissions that
 * survive a restart); Firefox and Safari have no Web Bluetooth at all.
 * Without it this is a silent no-op — no UI, no setting, no message.
 *
 * ## What's remembered
 *
 * Every successful connect stores the device's identity (`BluetoothDevice.id`
 * + name) per device under {@link LAST_DEVICES_KEY}, through the shared
 * `#lib/utils/storage` helpers. It's device-local (the browser's id is
 * per-origin, per-profile), so it is not part of a backup. A remembered
 * device reconnects at every launch, even after a deliberate Disconnect in
 * the previous session (decision X11, as Android: a Disconnect holds for the
 * session it was made in). Only Forget drops it. Within a session, a
 * deliberate Disconnect keeps the app from reconnecting that link until the
 * user connects it again: that's the app's in-memory flag, not this store.
 *
 * Entries saved before X11 carry an `auto` field (`false` after a Disconnect);
 * it's ignored, so such a device reconnects too.
 */

import { isJsonObject, readJson, writeJson } from '#lib/utils/storage.js';

/**
 * The devices the app connects (the grinder only with the beta on). `scale`
 * is the cup scale; `dose-scale` the second scale beside the grinder (#666).
 */
export type DeviceKind = 'de1' | 'scale' | 'dose-scale' | 'grinder';

/** Every {@link DeviceKind}, in launch order. */
export const DEVICE_KINDS: readonly DeviceKind[] = ['de1', 'scale', 'dose-scale', 'grinder'];

/**
 * The kinds whose launch connect goes out before the dose scale's: it never
 * slows the DE1 or the cup scale (as Android's, #879). The dose scale's
 * connect waits until each of these has started its connect or given up.
 */
const BEFORE_DOSE_SCALE: readonly DeviceKind[] = ['de1', 'scale'];

/**
 * How long launch waits for the remembered dose scale to advertise, ms: the
 * dose scan's limit on Android (10 s, the grinder's), so it never keeps the
 * radio watching for long.
 */
export const DOSE_SCALE_ADVERTISEMENT_TIMEOUT_MS = 10_000;

/** The browser's identity for a connected device. */
export interface DeviceIdentity {
	readonly id: string;
	readonly name: string | null;
}

/** A remembered device: launch reconnects it. */
export type RememberedDevice = DeviceIdentity;

export type LastDevices = Record<DeviceKind, RememberedDevice | null>;

/** localStorage key for the last-connected devices (not in backups). */
export const LAST_DEVICES_KEY = 'crema.ble.lastDevices.v1';

/** How long launch waits for the remembered device to advertise, ms. */
export const ADVERTISEMENT_TIMEOUT_MS = 30_000;

/**
 * How long after a pass that couldn't reach a remembered scale the next one
 * runs, ms: Android's 60 s lurk tier (`LURK_INTERVAL_MS`).
 */
export const SCALE_LAUNCH_RETRY_MS = 60_000;

/** A stored entry, whatever its (pre-X11) `auto` says. */
function isRemembered(v: unknown): v is RememberedDevice {
	return isJsonObject(v) && typeof v.id === 'string' && (v.name === null || typeof v.name === 'string');
}

/** `v` as a remembered device, dropping any old `auto` field. */
function asRemembered(v: unknown): RememberedDevice | null {
	return isRemembered(v) ? { id: v.id, name: v.name } : null;
}

/** Read the remembered devices (missing / malformed entries read as null). */
export function readLastDevices(): LastDevices {
	const raw = readJson<Record<string, unknown> | null>(LAST_DEVICES_KEY, null, {
		valid: isJsonObject
	});
	return {
		de1: raw ? asRemembered(raw.de1) : null,
		scale: raw ? asRemembered(raw.scale) : null,
		'dose-scale': raw ? asRemembered(raw['dose-scale']) : null,
		grinder: raw ? asRemembered(raw.grinder) : null
	};
}

/** A successful connect: remember the device for the next launch. */
export function rememberDevice(kind: DeviceKind, device: DeviceIdentity): void {
	const prev = readLastDevices();
	const cur = prev[kind];
	if (cur && cur.id === device.id && cur.name === device.name) return;
	writeJson(LAST_DEVICES_KEY, { ...prev, [kind]: { id: device.id, name: device.name } });
}

/** Whether a device of `kind` is remembered. */
export function hasRememberedDevice(kind: DeviceKind): boolean {
	return readLastDevices()[kind] !== null;
}

/**
 * Forget a device: drop it from launch memory and, where the browser has
 * `BluetoothDevice.forget()`, revoke this site's permission for it, so the
 * next connect has to pick it in the chooser again. `live` is the device the
 * app holds right now (Chrome only lists permitted devices through the
 * flagged `getDevices()`); otherwise it's looked up by its remembered id.
 * Resolves whether the browser permission was revoked.
 */
export async function forgetDevice(
	kind: DeviceKind,
	live: BluetoothDevice | null,
	bluetooth: Bluetooth | undefined
): Promise<boolean> {
	const remembered = readLastDevices()[kind];
	writeJson(LAST_DEVICES_KEY, { ...readLastDevices(), [kind]: null });
	let device = live;
	if (device === null && remembered !== null && supportsLaunchReconnect(bluetooth)) {
		try {
			device = (await bluetooth!.getDevices()).find((d) => d.id === remembered.id) ?? null;
		} catch {
			device = null;
		}
	}
	if (device === null || typeof device.forget !== 'function') return false;
	try {
		await device.forget();
		return true;
	} catch {
		return false;
	}
}

/** Whether this browser can reconnect on launch (`navigator.bluetooth.getDevices`). */
export function supportsLaunchReconnect(bluetooth: Bluetooth | undefined): boolean {
	return bluetooth !== undefined && typeof bluetooth.getDevices === 'function';
}

/** Find the remembered device among the permitted ones. Never infer a scale ID from its name. */
export function findRemembered(
	devices: readonly BluetoothDevice[],
	remembered: DeviceIdentity,
	allowNameFallback = false
): BluetoothDevice | null {
	return (
		devices.find((d) => d.id === remembered.id) ??
		(allowNameFallback && remembered.name !== null ? devices.find((d) => d.name === remembered.name) : undefined) ??
		null
	);
}

/** What the launch pass did for one device. */
export type LaunchOutcome =
	| 'unsupported'
	| 'not-remembered'
	| 'not-found'
	| 'aborted'
	| 'connecting';

/**
 * Wait for `device`'s first advertisement. Resolves `'advertised'`,
 * `'timeout'`, `'aborted'` (the `signal` fired), or `'unavailable'` (the
 * browser refused to watch — the caller then tries a connect directly).
 */
async function waitForAdvertisement(
	device: BluetoothDevice,
	signal: AbortSignal,
	timeoutMs: number
): Promise<'advertised' | 'timeout' | 'aborted' | 'unavailable'> {
	const watch = new AbortController();
	let resolve!: (v: 'advertised' | 'timeout' | 'aborted') => void;
	const outcome = new Promise<'advertised' | 'timeout' | 'aborted'>((r) => (resolve = r));
	const onAdvert = (): void => resolve('advertised');
	const onAbort = (): void => resolve('aborted');
	const timer = setTimeout(() => resolve('timeout'), timeoutMs);
	device.addEventListener('advertisementreceived', onAdvert);
	signal.addEventListener('abort', onAbort);
	const cleanup = (): void => {
		clearTimeout(timer);
		device.removeEventListener('advertisementreceived', onAdvert);
		signal.removeEventListener('abort', onAbort);
		watch.abort();
	};
	try {
		await device.watchAdvertisements({ signal: watch.signal });
	} catch {
		cleanup();
		return 'unavailable';
	}
	const result = await outcome;
	cleanup();
	return result;
}

/**
 * Reconnect one remembered device at launch: look it up among the permitted
 * devices and hand it to `connect` — after its first advertisement when the
 * browser can watch for one (giving up after `timeoutMs`), straight away
 * otherwise. `signal` cancels the wait (the user connected or disconnected
 * meanwhile).
 */
export async function reconnectOnLaunch(opts: {
	bluetooth: Bluetooth | undefined;
	remembered: RememberedDevice | null;
	connect: (device: BluetoothDevice) => Promise<void | boolean> | void | boolean;
	allowNameFallback?: boolean;
	signal: AbortSignal;
	timeoutMs?: number;
}): Promise<LaunchOutcome> {
	const { bluetooth, remembered, connect, signal } = opts;
	if (!supportsLaunchReconnect(bluetooth)) return 'unsupported';
	if (remembered === null) return 'not-remembered';
	let devices: BluetoothDevice[];
	try {
		devices = await bluetooth!.getDevices();
	} catch {
		return 'not-found';
	}
	if (signal.aborted) return 'aborted';
	const device = findRemembered(devices, remembered, opts.allowNameFallback);
	if (device === null) return 'not-found';
	if (typeof device.watchAdvertisements === 'function') {
		const seen = await waitForAdvertisement(
			device,
			signal,
			opts.timeoutMs ?? ADVERTISEMENT_TIMEOUT_MS
		);
		if (seen === 'timeout') return 'not-found';
		if (seen === 'aborted') return 'aborted';
	}
	if (signal.aborted) return 'aborted';
	return (await connect(device)) === false ? 'aborted' : 'connecting';
}

/**
 * The app's launch-reconnect pass for both devices, plus the cancel hook a
 * user Connect / Disconnect calls while a wait is pending.
 */
export class LaunchReconnect {
	readonly #pending: Record<DeviceKind, AbortController | null> = {
		de1: null,
		scale: null,
		'dose-scale': null,
		grinder: null
	};

	/** Stop a pending launch reconnect for `kind` (the user took over). */
	cancel(kind: DeviceKind): void {
		this.#pending[kind]?.abort();
		this.#pending[kind] = null;
	}

	/** Whether a launch wait is pending for `kind` (tests). */
	isPending(kind: DeviceKind): boolean {
		return this.#pending[kind] !== null;
	}

	/**
	 * Run the pass: for each remembered device the app says may reconnect
	 * (`isIdle`: idle, and not disconnected by the user this session),
	 * reconnect it via `connect`. Best effort; a no-op without `getDevices`.
	 * The dose scale's connect goes out after the DE1's and the cup scale's
	 * (each started, or given up), and its advertisement wait is shorter
	 * ({@link DOSE_SCALE_ADVERTISEMENT_TIMEOUT_MS}).
	 */
	async run(opts: {
		bluetooth: Bluetooth | undefined;
		isIdle: (kind: DeviceKind) => boolean;
		connect: (kind: DeviceKind, device: BluetoothDevice) => Promise<void>;
		timeoutMs?: number;
	}): Promise<Record<DeviceKind, LaunchOutcome>> {
		const { bluetooth } = opts;
		if (!supportsLaunchReconnect(bluetooth)) {
			return {
				de1: 'unsupported',
				scale: 'unsupported',
				'dose-scale': 'unsupported',
				grinder: 'unsupported'
			};
		}
		const last = readLastDevices();
		// Each kind the dose scale waits for opens its gate once its connect
		// has gone out, or its pass ended without one.
		const opened = new Map<DeviceKind, () => void>();
		const gates = BEFORE_DOSE_SCALE.map(
			(kind) => new Promise<void>((resolve) => opened.set(kind, resolve))
		);
		const open = (kind: DeviceKind): void => opened.get(kind)?.();
		const [de1, scale, doseScale, grinder] = await Promise.all(
			DEVICE_KINDS.map(async (kind): Promise<LaunchOutcome> => {
				try {
					return await this.#runOne(kind, last[kind], opts, open, gates);
				} finally {
					open(kind);
				}
			})
		);
		return { de1: de1!, scale: scale!, 'dose-scale': doseScale!, grinder: grinder! };
	}

	/** One kind's launch pass (see {@link run}). */
	async #runOne(
		kind: DeviceKind,
		remembered: RememberedDevice | null,
		opts: {
			bluetooth: Bluetooth | undefined;
			isIdle: (kind: DeviceKind) => boolean;
			connect: (kind: DeviceKind, device: BluetoothDevice) => Promise<void>;
			timeoutMs?: number;
		},
		open: (kind: DeviceKind) => void,
		gates: readonly Promise<void>[]
	): Promise<LaunchOutcome> {
		const { bluetooth } = opts;
		if (remembered === null || !opts.isIdle(kind)) return 'not-remembered';
		// A re-run (the page back in view) replaces an earlier wait: the
		// browser stops watching advertisements while the page is hidden,
		// so that wait may never hear the device.
		this.#pending[kind]?.abort();
		const abort = new AbortController();
		this.#pending[kind] = abort;
		try {
			return await reconnectOnLaunch({
				bluetooth,
				remembered,
				allowNameFallback: kind !== 'scale' && kind !== 'dose-scale',
				signal: abort.signal,
				timeoutMs:
					opts.timeoutMs ??
					(kind === 'dose-scale' ? DOSE_SCALE_ADVERTISEMENT_TIMEOUT_MS : undefined),
				connect: async (device) => {
					if (kind === 'dose-scale') {
						await Promise.all(gates);
						if (abort.signal.aborted) return false;
					}
					// From here the connect is the managers' — no longer cancellable here.
					if (this.#pending[kind] === abort) this.#pending[kind] = null;
					if (!opts.isIdle(kind)) return false;
					if (kind === 'scale' || kind === 'dose-scale') {
						const current = readLastDevices();
						const other = kind === 'scale' ? 'dose-scale' : 'scale';
						if (current[kind]?.id !== device.id || current[other]?.id === device.id) return false;
					}
					const connecting = opts.connect(kind, device);
					// The connect went out (its synchronous start ran): the dose
					// scale may follow.
					open(kind);
					await connecting;
				}
			});
		} finally {
			if (this.#pending[kind] === abort) this.#pending[kind] = null;
		}
	}
}
