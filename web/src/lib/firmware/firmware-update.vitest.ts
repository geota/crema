/**
 * `#lib/firmware/firmware-update` — the flow's gating: the alpha warning must
 * be acknowledged, 1359 is never the build it opens on,
 * a CORS-blocked download falls back to the manual file, a bad file never
 * reaches the confirm step, blockers stop the start, cancel and exit are
 * confirmed, the power-cycle marker survives a reload, the shell hears when
 * the flash lets go of the link, and the flow can't close while it runs.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import {
	FlashPhase,
	type FlashBlocker,
	type FlashStatus,
	type FlashStep
} from '#lib/core/crema-core.js';
import { powerCycleLinkAction, waitingText } from './flash-copy';
import {
	AWAITING_KEY,
	FLASH_RUNNING,
	markerFor,
	FirmwareUpdateController,
	type FirmwareUpdateDeps,
	type MarkerStore
} from './firmware-update.svelte';
import type { FlashIo } from './flash-driver';
import { FakeLocks } from '#lib/testing/fake-locks.js';
import { FLASH_REFUSED_FOR_RESTORE, MACHINE_BUSY_LOCK, MachineBusy } from '#lib/restore/tab-safety.js';

beforeAll(initTestWasm);

const noStep = async (): Promise<FlashStep> => ({ actions: [] });

function status(phase: FlashPhase, extra: Partial<FlashStatus> = {}): FlashStatus {
	return {
		phase,
		artifact: {} as never,
		targetBuild: 1358,
		chunksTotal: 10,
		chunksAcked: 3,
		percent: 30,
		etaIsEstimate: false,
		elapsedSeconds: 60,
		canCancel: true,
		locksWrites: true,
		eraseSettling: false,
		canExit: false,
		verifyUnconfirmed: false,
		machineRestarted: false,
		linkUp: false,
		identityUnknown: false,
		...extra
	};
}

function memoryStore(): MarkerStore & { data: Map<string, string> } {
	const data = new Map<string, string>();
	return {
		data,
		getItem: (k) => data.get(k) ?? null,
		setItem: (k, v) => void data.set(k, v),
		removeItem: (k) => void data.delete(k)
	};
}

function deps(over: {
	installed?: number | null;
	blockers?: FlashBlocker[];
	fetchFn?: typeof fetch;
	status?: FlashStep;
	cancel?: FlashStep;
	store?: MarkerStore | null;
	restore?: FlashStep;
	restoreHold?: FlashStep;
	restoreVerify?: FlashStep;
	onRelease?: () => void;
	machineId?: string | null;
	linkUp?: boolean;
	wallNow?: number;
	linkRestored?: () => FlashStep;
}): FirmwareUpdateDeps {
	const io: FlashIo = {
		write: async () => undefined,
		readFwMap: async () => new Uint8Array(7),
		subscribeFwMap: async () => undefined,
		setExclusive: () => undefined,
		setFwMapListener: () => undefined,
		addLinkListener: () => () => undefined
	};
	return {
		core: {
			firmwareFlashBlockers: vi.fn(async () => over.blockers ?? []),
			firmwareFlashStart: vi.fn(noStep),
			firmwareFlashOnWriteAck: noStep,
			firmwareFlashOnWriteFailed: noStep,
			firmwareFlashOnFwMap: noStep,
			firmwareFlashOnReadFailed: noStep,
			firmwareFlashTick: noStep,
			firmwareFlashLinkRestored: vi.fn(async () => over.linkRestored?.() ?? { actions: [] }),
			firmwareFlashBindMachine: vi.fn(async () => undefined),
			firmwareFlashCancel: vi.fn(async () => over.cancel ?? { actions: [] }),
			firmwareFlashDismiss: async () => true,
			firmwareFlashExit: vi.fn(async () => true),
			firmwareFlashStatus: async () => over.status ?? { actions: [] },
			firmwareFlashRestoreAwaiting: vi.fn(async () => over.restore ?? { actions: [] }),
			firmwareFlashRestoreEraseHold: vi.fn(async () => over.restoreHold ?? { actions: [] }),
			firmwareFlashRestoreVerifying: vi.fn(async () => over.restoreVerify ?? { actions: [] })
		},
		io,
		conditions: async () => ({ connected: true, ready: true, guidedBrewActive: false, powerOk: true }),
		installedBuild: () => over.installed ?? 1333,
		log: () => undefined,
		keepAlive: { set: () => undefined },
		store: over.store === undefined ? null : over.store,
		onRelease: over.onRelease,
		machineId: () => over.machineId ?? null,
		linkUp: () => over.linkUp ?? false,
		wallNow: () => over.wallNow ?? 1_000_000,
		fetchFn:
			over.fetchFn ??
			((async () => {
				throw new TypeError('Failed to fetch');
			}) as unknown as typeof fetch)
	};
}

describe('FirmwareUpdateController', () => {
	it('opens on the alpha warning and needs "I understand"', async () => {
		const flow = new FirmwareUpdateController(deps({}));
		await flow.open();
		expect(flow.step).toBe('warning');
		flow.acceptWarning();
		expect(flow.step).toBe('warning');
		flow.acknowledged = true;
		flow.acceptWarning();
		expect(flow.step).toBe('choose');
	});

	it("lists Decenza's 1359 but never opens on it, whatever is installed", async () => {
		const builds = [1238, 1333, 1337, 1341, 1342, 1346, 1352, 1356, 1358, 1359, 1363, 1400];
		for (const installed of [...builds, null]) {
			const flow = new FirmwareUpdateController({ ...deps({}), installedBuild: () => installed });
			await flow.open();
			// Nothing selected on a build newer than all of Decent's, or not read yet.
			const opensOn = installed === null || installed === 1359 || installed === 1400 ? undefined : 1358;
			expect(flow.selected?.build, `${installed}`).toBe(opensOn);
			expect(flow.artifacts.map((a) => a.build)).toContain(1359);
		}
	});

	it('a missing 1359 stops at its own message: no file to pick, nothing started', async () => {
		const d = deps({ fetchFn: (async () => new Response('', { status: 404 })) as unknown as typeof fetch });
		const flow = new FirmwareUpdateController(d);
		await flow.open();
		flow.select('de1-1359');
		await flow.fetchImage();
		expect(flow.step).toBe('source');
		expect(flow.manualNeeded).toBe(false);
		expect(flow.sourceProblem).toContain("Decenza's GitHub no longer has the file");
		await flow.startFlash('de1-1358');
		expect(d.core.firmwareFlashStart).not.toHaveBeenCalled();
	});

	it('a CORS-blocked download offers the manual file, and a bad file is refused', async () => {
		const flow = new FirmwareUpdateController(deps({}));
		await flow.open();
		await flow.fetchImage();
		expect(flow.step).toBe('source');
		expect(flow.manualNeeded).toBe(true);
		await flow.useFile(new Blob([new Uint8Array(4096).fill(7)]));
		expect(flow.sourceProblem).toContain("isn't DE1 firmware");
		expect(flow.step).toBe('source');
		expect(flow.verified).toBeNull();
	});

	it('Back during a download wins over the late result (audit L5)', async () => {
		let resolve: (r: Response) => void = () => undefined;
		const flow = new FirmwareUpdateController(
			deps({
				fetchFn: (() => new Promise<Response>((r) => (resolve = r))) as unknown as typeof fetch
			})
		);
		await flow.open();
		const pending = flow.fetchImage();
		flow.backToChoose();
		resolve(new Response(new Uint8Array(16)));
		await pending;
		expect(flow.step).toBe('choose');
		expect(flow.sourceProblem).toBeNull();
	});

	it('a flash can not start while a restore in any tab holds the machine', async () => {
		const locks = new FakeLocks();
		const release = await locks.hold(MACHINE_BUSY_LOCK);
		const d = { ...deps({}), machineBusy: new MachineBusy(locks) };
		const flow = new FirmwareUpdateController(d);
		await flow.open();
		flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
		await flow.startFlash('de1-1358');
		expect(flow.startProblem).toBe(FLASH_REFUSED_FOR_RESTORE);
		expect(flow.step).toBe('confirm');
		expect(d.core.firmwareFlashStart).not.toHaveBeenCalled();
		release();
	});

	it('a flash holds the machine from its start into the flash itself', async () => {
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		const flow = new FirmwareUpdateController({ ...deps({}), machineBusy: busy });
		await flow.open();
		flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
		await flow.startFlash('de1-1358');
		expect(flow.step).toBe('flash');
		expect(busy.held).toBe(true);
		let refused = false;
		await locks.request(MACHINE_BUSY_LOCK, { mode: 'exclusive', ifAvailable: true }, (lock) => {
			refused = lock === null;
		});
		expect(refused).toBe(true);
	});

	it('the shell seeing no flash yet does not drop the hand-over', async () => {
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		const flow = new FirmwareUpdateController({ ...deps({}), machineBusy: busy });
		await flow.open();
		flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
		await flow.startFlash('de1-1358');
		// The layout's effect, in the gap before `running` turns true.
		busy.set(FLASH_RUNNING, false);
		await new Promise((r) => setTimeout(r, 0));
		expect(busy.held).toBe(true);
	});

	it('a flash that ends lets go of the hand-over, even while it still holds writes', async () => {
		for (const phase of [FlashPhase.Failed, FlashPhase.Cancelled, FlashPhase.Succeeded]) {
			const locks = new FakeLocks();
			const busy = new MachineBusy(locks);
			const flow = new FirmwareUpdateController({ ...deps({}), machineBusy: busy });
			await flow.open();
			flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
			await flow.startFlash('de1-1358');
			const driver = flow['driver'] as unknown as { opts: { onStatus(s: FlashStatus | null): void } };
			// An erase still settling: writes stay locked, the flash itself is over.
			driver.opts.onStatus(status(phase, { locksWrites: true, eraseSettling: true }));
			await new Promise((r) => setTimeout(r, 0));
			expect(busy.held, phase).toBe(false);
		}
	});

	it('a flash that fails to start lets the machine go', async () => {
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		const flow = new FirmwareUpdateController({ ...deps({ blockers: [] }), machineBusy: busy });
		flow['driver'].start = async () => ({ type: 'Blocked', content: { blockers: [{ type: 'LowPower' }] } }) as never;
		await flow.open();
		flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
		await flow.startFlash('de1-1358');
		await new Promise((r) => setTimeout(r, 0));
		expect(busy.held).toBe(false);
	});

	it('blockers keep the flow on the confirm step', async () => {
		const d = deps({ blockers: [{ type: 'LowPower' }] });
		const flow = new FirmwareUpdateController(d);
		await flow.open();
		flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
		await flow.startFlash('de1-1358');
		expect(flow.step).toBe('confirm');
		expect(flow.blockers).toEqual([{ type: 'LowPower' }]);
		expect(d.core.firmwareFlashStart).not.toHaveBeenCalled();
	});

	it('a browser that must not flash (iOS bridge) stops at the warning and never starts', async () => {
		const d = { ...deps({}), unavailableReason: () => 'Not on iPhone.' };
		const flow = new FirmwareUpdateController(d);
		await flow.open();
		expect(flow.unavailable).toBe('Not on iPhone.');
		flow.acknowledged = true;
		flow.acceptWarning();
		expect(flow.step).toBe('warning');
		flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
		await flow.startFlash('de1-1358');
		expect(flow.startProblem).toBe('Not on iPhone.');
		expect(d.core.firmwareFlashStart).not.toHaveBeenCalled();
	});

	it('reopens on the running flash and refuses to close while it runs', async () => {
		const flow = new FirmwareUpdateController(
			deps({ status: { actions: [], status: status(FlashPhase.Uploading) } })
		);
		await flow.open();
		expect(flow.step).toBe('flash');
		expect(flow.running).toBe(true);
		await flow.close();
		expect(flow.step).toBe('flash');
		flow.dispose();
	});

	it('cancel asks first; Keep updating backs out; Stop cancels', async () => {
		const d = deps({
			status: { actions: [], status: status(FlashPhase.Uploading) },
			cancel: { actions: [], status: status(FlashPhase.Cancelled, { locksWrites: false }) }
		});
		const flow = new FirmwareUpdateController(d);
		await flow.open();
		flow.requestCancel();
		expect(flow.confirmingCancel).toBe(true);
		flow.keepUpdating();
		expect(flow.confirmingCancel).toBe(false);
		expect(d.core.firmwareFlashCancel).not.toHaveBeenCalled();
		flow.requestCancel();
		await flow.confirmCancel();
		expect(d.core.firmwareFlashCancel).toHaveBeenCalledTimes(1);
		expect(flow.status?.phase).toBe(FlashPhase.Cancelled);
		flow.dispose();
	});

	it('no cancel once verify started', async () => {
		const flow = new FirmwareUpdateController(
			deps({ status: { actions: [], status: status(FlashPhase.Verifying, { canCancel: false }) } })
		);
		await flow.open();
		flow.requestCancel();
		expect(flow.confirmingCancel).toBe(false);
		flow.dispose();
	});

	it('the power-cycle step cannot be closed, and exit asks first', async () => {
		const store = memoryStore();
		const d = deps({
			store,
			status: {
				actions: [],
				status: status(FlashPhase.AwaitingPowerCycle, { canCancel: false, canExit: true })
			}
		});
		const flow = new FirmwareUpdateController(d);
		await flow.open();
		expect(flow.holdsLink).toBe(true);
		expect(JSON.parse(store.data.get(AWAITING_KEY) ?? 'null')).toEqual({
			build: 1358,
			unconfirmed: false,
			machine: null
		});
		await flow.close();
		expect(flow.step).toBe('flash'); // held: the modal stays up
		expect(flow.status?.phase).toBe(FlashPhase.AwaitingPowerCycle);
		flow.requestExit();
		expect(flow.confirmingExit).toBe(true);
		await flow.confirmExit();
		expect(d.core.firmwareFlashExit).toHaveBeenCalledTimes(1);
		expect(flow.step).toBe('closed');
		expect(store.data.has(AWAITING_KEY)).toBe(false);
		flow.dispose();
	});

	it('a held status arriving while the flow is closed reopens it', async () => {
		const awaiting = status(FlashPhase.AwaitingPowerCycle, { canCancel: false, canExit: true });
		const flow = new FirmwareUpdateController(
			deps({ status: { actions: [], status: awaiting }, linkRestored: () => ({ actions: [], status: awaiting }) })
		);
		await flow.open();
		flow.step = 'closed'; // e.g. a view that was closed before the hold began
		await flow.onLinkUp('dev');
		expect(flow.step).toBe('flash');
		flow.dispose();
	});

	it('a persisted power-cycle marker is restored into the core after a reload and shown', async () => {
		const store = memoryStore();
		store.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: true }));
		const awaiting = status(FlashPhase.AwaitingPowerCycle, { canExit: true });
		const d = deps({
			store,
			restore: { actions: [], status: awaiting },
			status: { actions: [], status: awaiting }
		});
		const flow = new FirmwareUpdateController(d);
		await flow.restore();
		expect(d.core.firmwareFlashRestoreAwaiting).toHaveBeenCalledWith(1358, true, expect.any(Number));
		expect(flow.holdsLink).toBe(true);
		expect(flow.step).toBe('flash'); // visible at once (audit r2 M-B)
		expect(d.core.firmwareFlashLinkRestored).not.toHaveBeenCalled(); // not connected yet
		// Any later connect path reads the build (audit r2 M-A).
		await flow.onLinkUp('dev-1');
		expect(d.core.firmwareFlashLinkRestored).toHaveBeenCalledTimes(1);
		flow.dispose();
	});

	it('a restore while already connected reads the build at once', async () => {
		const store = memoryStore();
		store.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: false, machine: 'dev-1' }));
		const awaiting = status(FlashPhase.AwaitingPowerCycle, { canExit: true });
		const d = deps({
			store,
			linkUp: true,
			machineId: 'dev-1',
			restore: { actions: [], status: awaiting },
			status: { actions: [], status: awaiting }
		});
		const flow = new FirmwareUpdateController(d);
		await flow.restore();
		expect(d.core.firmwareFlashLinkRestored).toHaveBeenCalledTimes(1);
		flow.dispose();
	});

	it('every link-up hands the core the connected DE1, which it compares (audit r3 LOW-2)', async () => {
		const store = memoryStore();
		store.setItem(
			AWAITING_KEY,
			JSON.stringify({ build: 1358, unconfirmed: false, machine: 'dev-A', serial: 4242 })
		);
		const awaiting = status(FlashPhase.AwaitingPowerCycle, { canExit: true });
		const d = deps({
			store,
			restore: { actions: [], status: awaiting },
			status: { actions: [], status: awaiting },
			linkRestored: () => ({ actions: [], status: { ...awaiting, foreignMachine: 'serial 9999' } })
		});
		const flow = new FirmwareUpdateController(d);
		await flow.restore();
		// The serial, never the earlier session's device.id (audit r4 LOW-1).
		expect(d.core.firmwareFlashBindMachine).toHaveBeenCalledWith(4242, '');
		await flow.onLinkUp('dev-B');
		expect(d.core.firmwareFlashLinkRestored).toHaveBeenLastCalledWith(expect.any(Number), 'dev-B');
		expect(d.core.firmwareFlashExit).not.toHaveBeenCalled(); // never released by another DE1
		expect(flow.holdsLink).toBe(true);
		flow.dispose();
	});

	it('a restored erase hold is capped at 60 s whatever the wall clock says (audit r3 LOW-1)', async () => {
		// The clock jumped back an hour between the kill and the relaunch.
		const store = memoryStore();
		store.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: false, eraseHoldUntil: 1_000_000 + 3_600_000 }));
		const d = deps({ store, wallNow: 1_000_000 });
		await new FirmwareUpdateController(d).restore();
		expect(d.core.firmwareFlashRestoreEraseHold).toHaveBeenCalledWith(1358, 60_000, expect.any(Number));
		// …and forward a day: expired, dropped.
		const fwd = memoryStore();
		fwd.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: false, eraseHoldUntil: 1_030_000 }));
		const d2 = deps({ store: fwd, wallNow: 1_000_000 + 86_400_000 });
		await new FirmwareUpdateController(d2).restore();
		expect(d2.core.firmwareFlashRestoreEraseHold).not.toHaveBeenCalled();
		expect(fwd.data.has(AWAITING_KEY)).toBe(false);
	});

	it('an erase hold is restored from its deadline; an expired one is dropped', async () => {
		const store = memoryStore();
		store.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: false, eraseHoldUntil: 1_030_000 }));
		const held = status(FlashPhase.Failed, { eraseSettling: true, eraseHoldMsLeft: 30_000 });
		const d = deps({
			store,
			restoreHold: { actions: [], status: held },
			status: { actions: [], status: held }
		});
		const flow = new FirmwareUpdateController(d);
		await flow.restore();
		expect(d.core.firmwareFlashRestoreEraseHold).toHaveBeenCalledWith(1358, 30_000, expect.any(Number));
		expect(flow.holdsLink).toBe(true);
		flow.dispose();
		const stale = memoryStore();
		stale.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: false, eraseHoldUntil: 900_000 }));
		const d2 = deps({ store: stale });
		await new FirmwareUpdateController(d2).restore();
		expect(d2.core.firmwareFlashRestoreEraseHold).not.toHaveBeenCalled();
		expect(stale.data.has(AWAITING_KEY)).toBe(false);
	});

	it('a reload inside the verify window restores verifying, not the power-cycle (report 06 #7)', async () => {
		expect(
			markerFor(status(FlashPhase.Verifying, { canCancel: false, verifyHoldMsLeft: 90_000 }), 'dev', 100_000)
		).toEqual({ build: 1358, unconfirmed: true, verifyHoldUntil: 190_000, machine: 'dev' });
		const store = memoryStore();
		store.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: true, verifyHoldUntil: 1_090_000 }));
		const verifying = status(FlashPhase.Verifying, { canCancel: false, verifyHoldMsLeft: 90_000 });
		const d = deps({
			store,
			restoreVerify: { actions: [], status: verifying },
			status: { actions: [], status: verifying }
		});
		const flow = new FirmwareUpdateController(d);
		await flow.restore();
		expect(d.core.firmwareFlashRestoreVerifying).toHaveBeenCalledWith(1358, 90_000, expect.any(Number));
		expect(d.core.firmwareFlashRestoreAwaiting).not.toHaveBeenCalled();
		expect(flow.holdsLink).toBe(true);
		flow.dispose();
		// Window over (or a wall clock that jumped forward): the unconfirmed
		// power-cycle wait, as before.
		const late = memoryStore();
		late.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: true, verifyHoldUntil: 999_000 }));
		const d2 = deps({ store: late });
		await new FirmwareUpdateController(d2).restore();
		expect(d2.core.firmwareFlashRestoreVerifying).not.toHaveBeenCalled();
		expect(d2.core.firmwareFlashRestoreAwaiting).toHaveBeenCalledWith(1358, true, expect.any(Number));
		// A clock that jumped back can't stretch the window past 120 s.
		const back = memoryStore();
		back.setItem(AWAITING_KEY, JSON.stringify({ build: 1358, unconfirmed: true, verifyHoldUntil: 1_000_000 + 3_600_000 }));
		const d3 = deps({ store: back });
		await new FirmwareUpdateController(d3).restore();
		expect(d3.core.firmwareFlashRestoreVerifying).toHaveBeenCalledWith(1358, 120_000, expect.any(Number));
	});

	it('the marker covers verify, the erase hold and the power-cycle wait (audit r2 LOW 2)', () => {
		expect(markerFor(status(FlashPhase.Verifying, { canCancel: false }), 'dev', 0)).toEqual({
			build: 1358,
			unconfirmed: true,
			machine: 'dev'
		});
		expect(markerFor(status(FlashPhase.AwaitingPowerCycle, { machineSerial: 4242 }), 'dev', 0)).toEqual({
			build: 1358,
			unconfirmed: false,
			machine: 'dev',
			serial: 4242
		});
		expect(markerFor(status(FlashPhase.Erasing, { eraseHoldMsLeft: 45_000 }), 'dev', 100_000)).toEqual({
			build: 1358,
			unconfirmed: false,
			eraseHoldUntil: 145_000,
			machine: 'dev'
		});
		expect(markerFor(status(FlashPhase.Uploading), 'dev', 0)).toBeNull();
		expect(markerFor(status(FlashPhase.Succeeded, { locksWrites: false }), 'dev', 0)).toBeNull();
		expect(markerFor(null, 'dev', 0)).toBeNull();
	});

	it('the waiting copy follows the status', () => {
		const awaiting = status(FlashPhase.AwaitingPowerCycle);
		expect(waitingText({ ...awaiting, machineRestarted: true, linkUp: true })).toContain(
			'Reading its build'
		);
		expect(waitingText({ ...awaiting, machineRestarted: true })).toContain('offline');
		expect(waitingText({ ...awaiting, restartedOnBuild: 1333, verifyUnconfirmed: true })).toContain(
			"didn't take"
		);
		expect(waitingText({ ...awaiting, foreignMachine: 'dev-B' })).toContain('A different DE1 is connected');
		expect(waitingText({ ...awaiting, machineRestarted: true, linkUp: true, identityUnknown: true })).toContain(
			"can't confirm this is the DE1 it updated"
		);
	});

	it('the power-cycle step offers Connect / Disconnect from the link state', () => {
		const awaiting = status(FlashPhase.AwaitingPowerCycle);
		const foreign = { ...awaiting, foreignMachine: 'dev-B' };
		for (const s of ['idle', 'disconnected', 'failed'] as const) {
			expect(powerCycleLinkAction(awaiting, s)).toBe('connect');
		}
		expect(powerCycleLinkAction(awaiting, 'reconnecting')).toBe('connect-now');
		for (const s of ['connecting', 'subscribing'] as const) {
			expect(powerCycleLinkAction(awaiting, s)).toBeNull();
		}
		expect(powerCycleLinkAction(awaiting, 'ready')).toBeNull();
		expect(powerCycleLinkAction(foreign, 'ready')).toBe('disconnect');
		expect(powerCycleLinkAction(foreign, 'reconnecting')).toBe('connect-now');
	});

	it('the shell hears when the flash lets go of the link', async () => {
		const onRelease = vi.fn();
		const d = deps({
			onRelease,
			status: { actions: [], status: status(FlashPhase.Uploading) },
			cancel: { actions: [], status: status(FlashPhase.Cancelled, { locksWrites: false }) }
		});
		const flow = new FirmwareUpdateController(d);
		await flow.open();
		expect(onRelease).not.toHaveBeenCalled();
		await flow.confirmCancel();
		expect(onRelease).toHaveBeenCalledTimes(1);
		flow.dispose();
	});

	it('retry waits for an interrupted erase to settle', async () => {
		const flow = new FirmwareUpdateController(
			deps({
				status: {
					actions: [],
					status: status(FlashPhase.Failed, { eraseSettling: true, locksWrites: true })
				}
			})
		);
		await flow.open();
		flow.verified = { artifact: flow.artifacts[1], image: new Uint8Array(16) };
		await flow.retry();
		expect(flow.step).toBe('flash');
		flow.dispose();
	});

	it.skipIf(!process.env.CREMA_FIRMWARE_DIR)(
		'a real downloaded file goes to confirm (skipped: needs CREMA_FIRMWARE_DIR; no firmware is committed)',
		async () => {
			const { readFile } = await import('node:fs/promises');
			const bytes = new Uint8Array(await readFile(`${process.env.CREMA_FIRMWARE_DIR}/de1nightly.dat`));
			const flow = new FirmwareUpdateController(deps({}));
			await flow.open();
			await flow.fetchImage();
			await flow.useFile(new Blob([bytes]));
			expect(flow.sourceProblem).toBeNull();
			expect(flow.step).toBe('confirm');
		}
	);
});
