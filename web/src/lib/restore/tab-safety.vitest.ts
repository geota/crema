/**
 * A restore, a shot and a flash keep apart (restore-safety design, section 2),
 * and the shots an older build kept are read back. jsdom has no Web Locks, so
 * they are stood in for.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeLocks } from '#lib/testing/fake-locks.js';
import {
	FROZEN_SHOTS_KEY,
	MACHINE_BUSY_LOCK,
	MachineBusy,
	SHOT_LINK_GRACE_MS,
	dropFrozenShots,
	getMachineBusy,
	peekFrozenShots,
	resetTabSafetyForTest,
	machineInEspresso,
	shotAbandoned,
	shotFinished,
	shotIsOpen,
	shotLinkDown,
	shotStarted,
	type LockManagerLike
} from './tab-safety';

const settle = () => new Promise((r) => setTimeout(r, 0));

beforeEach(() => resetTabSafetyForTest());
afterEach(() => vi.useRealTimers());

describe('MachineBusy', () => {
	it('holds the lock shared while a shot runs, and lets it go after', async () => {
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		expect(await busy.hold('shot')).toBe(true);
		expect(locks.held).toEqual([{ name: MACHINE_BUSY_LOCK, mode: 'shared' }]);
		busy.release('shot');
		await settle();
		expect(locks.held).toEqual([]);
	});

	it('a shot refuses a restore', async () => {
		const locks = new FakeLocks();
		await new MachineBusy(locks).hold('shot');
		let refused = false;
		await locks.request(MACHINE_BUSY_LOCK, { mode: 'exclusive', ifAvailable: true }, (lock) => {
			refused = lock === null;
		});
		expect(refused).toBe(true);
	});

	it('a flash can not start while a restore holds the machine', async () => {
		const locks = new FakeLocks();
		const release = await locks.hold(MACHINE_BUSY_LOCK);
		const busy = new MachineBusy(locks);
		expect(await busy.hold('flash-start')).toBe(false);
		expect(busy.held).toBe(false);
		release();
	});

	it('hands over between reasons without letting go', async () => {
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		await busy.hold('flash-start');
		void busy.hold('flash');
		busy.release('flash-start');
		await settle();
		expect(busy.held).toBe(true);
		busy.release('flash');
		await settle();
		expect(busy.held).toBe(false);
	});

	it('without Web Locks a shot or flash just runs', async () => {
		expect(await new MachineBusy(undefined).hold('flash-start')).toBe(true);
	});

	it('a shot refused during a restore queues, so a later restore still sees it', async () => {
		const locks = new FakeLocks();
		const release = await locks.hold(MACHINE_BUSY_LOCK);
		const busy = new MachineBusy(locks);
		busy.set('shot', true);
		await settle();
		expect(busy.held).toBe(false);
		release();
		await settle();
		expect(busy.held).toBe(true);
		let refused = false;
		await locks.request(MACHINE_BUSY_LOCK, { mode: 'exclusive', ifAvailable: true }, (lock) => {
			refused = lock === null;
		});
		expect(refused).toBe(true);
		busy.set('shot', false);
		await settle();
		expect(locks.held).toEqual([]);
	});

	it('a queued shot that ends before the restore does withdraws its request', async () => {
		const locks = new FakeLocks();
		const release = await locks.hold(MACHINE_BUSY_LOCK);
		const busy = new MachineBusy(locks);
		busy.set('shot', true);
		await settle();
		expect((await locks.query()).pending).toHaveLength(1);
		busy.set('shot', false);
		await settle();
		expect((await locks.query()).pending).toEqual([]);
		release();
		await settle();
		expect(busy.held).toBe(false);
		expect(locks.held).toEqual([]);
	});
});

describe('MachineBusy, racing its retry', () => {
	it('keeps one shared hold when a retry and a fresh request are both granted', async () => {
		// A lock manager the test answers by hand, in the order it likes.
		const asks: { options: { ifAvailable?: boolean }; answer: (lock: unknown) => void }[] = [];
		let outstanding = 0;
		const locks: LockManagerLike = {
			request: (_name, options, callback) =>
				new Promise((done) => {
					asks.push({
						options,
						answer: (lock) => {
							const held = Promise.resolve(callback(lock));
							outstanding++;
							void held.then(() => {
								outstanding--;
								done(undefined);
							});
						}
					});
				})
		};
		const busy = new MachineBusy(locks);
		busy.set('shot', true);
		asks[0].answer(null); // refused: a restore holds it
		await settle();
		expect(asks).toHaveLength(2); // the queued retry
		void busy.hold('flash'); // a fresh request, in flight
		expect(asks).toHaveLength(3);
		asks[1].answer({}); // the retry is granted first
		asks[2].answer({}); // then the fresh one
		await settle();
		expect(busy.held).toBe(true);
		busy.release('shot');
		busy.release('flash');
		await settle();
		expect(outstanding).toBe(0);
	});
});

describe('a shot', () => {
	it('holds the machine from ShotStarted until its completion is committed', async () => {
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		resetTabSafetyForTest(busy);
		shotStarted();
		await settle();
		expect(shotIsOpen()).toBe(true);
		expect(busy.held).toBe(true);
		shotFinished();
		await settle();
		expect(busy.held).toBe(false);
	});

	it('lets the hold go when the session ends with the shot unfinished', async () => {
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		resetTabSafetyForTest(busy);
		shotStarted();
		await settle();
		shotAbandoned();
		await settle();
		expect(shotIsOpen()).toBe(false);
		expect(busy.held).toBe(false);
	});

	it('keeps the hold while a reconnect could finish the shot, then lets it go', async () => {
		vi.useFakeTimers();
		const locks = new FakeLocks();
		const busy = new MachineBusy(locks);
		resetTabSafetyForTest(busy);
		shotStarted();
		await vi.advanceTimersByTimeAsync(0);
		// Down, then back within the grace: the shot is still open.
		shotLinkDown(true);
		await vi.advanceTimersByTimeAsync(SHOT_LINK_GRACE_MS - 1);
		shotLinkDown(false);
		await vi.advanceTimersByTimeAsync(SHOT_LINK_GRACE_MS);
		expect(shotIsOpen()).toBe(true);
		expect(busy.held).toBe(true);
		// Down for the whole grace: gone.
		shotLinkDown(true);
		await vi.advanceTimersByTimeAsync(SHOT_LINK_GRACE_MS - 1);
		expect(busy.held).toBe(true);
		await vi.advanceTimersByTimeAsync(1);
		expect(shotIsOpen()).toBe(false);
		expect(busy.held).toBe(false);
	});

	it('holds again for the tail of a shot still pulling after a long outage', async () => {
		vi.useFakeTimers();
		const busy = new MachineBusy(new FakeLocks());
		resetTabSafetyForTest(busy);
		machineInEspresso();
		expect(shotIsOpen()).toBe(false);
		shotStarted();
		shotLinkDown(true);
		await vi.advanceTimersByTimeAsync(SHOT_LINK_GRACE_MS);
		expect(shotIsOpen()).toBe(false);
		shotLinkDown(false);
		machineInEspresso();
		await vi.advanceTimersByTimeAsync(0);
		expect(shotIsOpen()).toBe(true);
		expect(busy.held).toBe(true);
		shotFinished();
		machineInEspresso();
		expect(shotIsOpen()).toBe(false);
	});

});

describe('shots an older build kept', () => {
	beforeEach(() => localStorage.clear());

	it('stay until each is recorded', () => {
		const shot = (id: string) => ({ captured: { id }, beanId: 'b', dose: 18, live: true });
		localStorage.setItem('crema-frozen-shots', JSON.stringify([shot('s1'), shot('s2')]));
		expect(peekFrozenShots().map((s) => s.captured.id)).toEqual(['s1', 's2']);
		// Looking doesn't take them: only a recorded shot is forgotten.
		expect(peekFrozenShots()).toHaveLength(2);
		dropFrozenShots(['s1']);
		expect(peekFrozenShots().map((s) => s.captured.id)).toEqual(['s2']);
		dropFrozenShots(['s2']);
		expect(localStorage.getItem(FROZEN_SHOTS_KEY)).toBeNull();
	});
});
