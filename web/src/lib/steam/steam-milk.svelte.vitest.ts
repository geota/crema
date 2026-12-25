/**
 * Steam from milk weight through the real app and core (#848): the
 * calibration and the recorded stops survive a reload per DE1 serial, a DE1
 * with no readable serial is never saved, and the taps reach the core. Only
 * the DE1's GATT write is replaced.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { CalibrationSource, ContainerShape, MachineState, MmrRegister, RunPhase, SteamMilkStatus, SteamNotSet, SteamTopUp, UsualScale, type CalibrationPoint } from '#lib/core/crema-core.js';
import { loadCore, type CremaCore } from '#lib/core/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { resetStorageStateForTest, storeHealth } from '#lib/utils/storage.js';
import { resetSteamCalibrationStoreForTest, saveSteamCalibration, seedSteamCalibration, STEAM_CALIBRATION_KEY } from './calibration-store.js';
import CalibrateSteamSheet from '#lib/components/steam/CalibrateSteamSheet.svelte';
import SteamRunCard from '#lib/components/steam/SteamRunCard.svelte';
import { getSteamMilkStore } from './store.svelte.js';

const SERIAL = 4242;
const JUG_G = 226;
const IDLE = [2, 0];
const STEAMING = [5, 7];
const PUFFING = [5, 20];

/** 200 g in 45 s at 1.5 ml/s: 0.225 s/g. */
const POINT: CalibrationPoint = { flowMlS: 1.5, milkG: 200, seconds: 45, finishC: 60, atMs: 1, source: CalibrationSource.Guided };

/** A Bookoo weight frame. */
function bookoo(grams: number): Uint8Array {
	const cg = Math.round(grams * 100);
	const p = new Uint8Array(20);
	p.set([0x03, 0x0b, 0, 0, 0, 0, 0x2b, cg >> 16, (cg >> 8) & 0xff, cg & 0xff]);
	p[19] = p.reduce((a, b) => a ^ b, 0);
	return p;
}

/** An MMR read's reply. */
function mmr(address: number, value: number): Uint8Array {
	const p = new Uint8Array(20);
	p.set([4, (address >> 16) & 0xff, (address >> 8) & 0xff, address & 0xff]);
	new DataView(p.buffer).setUint32(4, value, true);
	return p;
}

const steam = getSteamMilkStore();
let core: CremaCore;
let app: { applyCoreOutput(o: unknown): void; startSteamMilk(): Promise<void>; setSteamTime(s: number): Promise<void> };
/** The core's clock on web: the app's tick reads it too. */
let epoch = 0;
const pass = (ms: number) => vi.advanceTimersByTime(ms);

const settle = () => new Promise((done) => setTimeout(done, 5));
async function feed(source: string, data: Uint8Array, at = performance.now()): Promise<void> {
	app.applyCoreOutput(await core.onNotification(source as never, data, at));
}
const de1 = (state: number[]) => feed('De1State', new Uint8Array(state));

/** Hold `grams` on the cup scale at 10 Hz for `ms`. */
async function hold(grams: number, ms: number): Promise<void> {
	for (let t = 0; t < ms; t += 100) {
		await feed('ScaleWeight', bookoo(grams));
		pass(100);
	}
	await settle();
}

/** A page load: a fresh core and app, then the DE1 `serial` connects, Idle. Its GhcInfo reads `ghc`. */
async function load(serial: number, ghc = 0): Promise<void> {
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const { De1Manager } = await import('#lib/ble/index.js');
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation((async () => true) as never);
	resetSteamCalibrationStoreForTest();
	resetStorageStateForTest();
	core = await loadCore();
	await core.reset();
	await core.loadSteamCalibrationJson(null);
	app = new CremaApp(core, null) as never;
	await app.startSteamMilk();
	// The connect's seed read: steam 148 °C for 60 s, then Idle and the sweep.
	await feed('De1ShotSettings', new Uint8Array([0, 148, 60, 80, 200, 60, 36, 93, 0]));
	await de1(IDLE);
	(app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1.callbacks.onState('ready');
	await settle();
	await feed('De1MmrRead', mmr(0x80381c, ghc));
	await feed('De1MmrRead', mmr(0x803830, serial));
	await (app as unknown as { setSteamFlow(v: number): Promise<void> }).setSteamFlow(1.5);
	await core.connectScale('BOOKOO_SC', []);
	app.applyCoreOutput(
		await core.setContainers([
			{ id: 'container:jug', name: 'Small jug', emptyG: JUG_G, capacityG: 600, shape: ContainerShape.Jug, usualScale: UsualScale.Any, usualContents: 'milk' } as never
		])
	);
	await settle();
}

/** The empty jug placed and recognised, then `milkG` poured and steady. */
async function weigh(milkG: number): Promise<void> {
	await hold(0, 1_300);
	await hold(JUG_G, 1_500);
	await hold(JUG_G + milkG, 2_500);
}

const stored = () => JSON.parse(localStorage.getItem(STEAM_CALIBRATION_KEY) ?? 'null') as { machines: Record<string, { calibration: { points: unknown[] }; stops: unknown[] }> } | null;

beforeEach(() => {
	vi.useFakeTimers({ toFake: ['performance', 'setInterval', 'clearInterval'] });
	// One core serves the file and its clock never goes back.
	pass((epoch += 1_000_000));
	localStorage.clear();
	getSettingsStore().reset();
	getSettingsStore().set('qcSteamTimeS', 60);
});
afterEach(async () => {
	await steam.closeSheet();
	vi.restoreAllMocks();
	vi.useRealTimers();
});

/** Steam for `ms`, then end it through the puff. */
async function steamFor(ms: number): Promise<void> {
	await de1(STEAMING);
	pass(ms);
	await de1(PUFFING);
	await de1(IDLE);
	await settle();
}

describe('the steam calibration and the recorded stops', () => {
	it('survive a reload, for their own DE1 only', async () => {
		await load(SERIAL);
		expect(await steam.addPoint(POINT)).toBeNull();
		await steamFor(20_000);
		expect(stored()?.machines[SERIAL].stops).toHaveLength(1);

		await load(SERIAL);
		expect(steam.points).toEqual([POINT]);
		const doc = JSON.parse(await core.steamCalibrationJson());
		expect(doc.machines[SERIAL].stops).toHaveLength(1);

		await load(777);
		expect(steam.points).toEqual([]);
	});

	it('follow the DE1 that connects, with no milk weighed', async () => {
		await load(SERIAL);
		await steam.addPoint(POINT);
		const { onState } = (app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1.callbacks;
		app.applyCoreOutput(await core.reset());
		onState('disconnected');
		await settle();
		expect(steam.points).toEqual([]);
		expect(steam.summary.flows).toEqual([]);

		const serialOnly = async (serial: number) => {
			onState('ready');
			await de1(IDLE);
			await settle();
			await feed('De1MmrRead', mmr(0x803830, serial));
			await settle();
		};
		await serialOnly(SERIAL);
		expect(steam.points).toEqual([POINT]);
		app.applyCoreOutput(await core.reset());
		await serialOnly(777);
		expect(steam.points).toEqual([]);
	});

	it('of a DE1 whose serial reads 0 are never saved', async () => {
		await load(0);
		expect(await steam.addPoint(POINT)).toBeNull();
		await steamFor(20_000);
		expect(steam.points).toEqual([POINT]);
		expect(Object.keys(stored()?.machines ?? {})).toEqual([]);
	});

	it('are never overwritten by a core that has not loaded them', async () => {
		await load(SERIAL);
		await steam.addPoint(POINT);
		const before = localStorage.getItem(STEAM_CALIBRATION_KEY);
		resetSteamCalibrationStoreForTest();
		await core.loadSteamCalibrationJson(null);
		expect(await saveSteamCalibration(core)).toBe(false);
		// Nor by one a panic reset has just emptied.
		await seedSteamCalibration(core);
		const real = core.panicRecoveries;
		core.panicRecoveries = () => 99;
		expect(await saveSteamCalibration(core)).toBe(false);
		core.panicRecoveries = real;
		expect(localStorage.getItem(STEAM_CALIBRATION_KEY)).toBe(before);
	});

	it('that cannot be read are kept aside', async () => {
		localStorage.setItem(STEAM_CALIBRATION_KEY, '{"machines":');
		await load(SERIAL);
		expect(storeHealth(STEAM_CALIBRATION_KEY)).toBe('damaged');
		expect(localStorage.getItem(`${STEAM_CALIBRATION_KEY}.corrupt`)).toBe('{"machines":');
		expect(await steam.addPoint(POINT)).toBeNull();
		await settle();
		expect(stored()?.machines[SERIAL].calibration.points).toHaveLength(1);
	});
});

describe('the steam time from milk', () => {
	it('is set on a steady weigh, and a typed time wins', async () => {
		await load(SERIAL);
		await steam.addPoint(POINT);
		await weigh(150);
		expect(steam.view).toMatchObject({ status: SteamMilkStatus.Set, appliedS: 34, note: { seconds: 34, containerId: 'container:jug' } });
		// The user's own time is kept as it was.
		expect(getSettingsStore().current.qcSteamTimeS).toBe(60);
		await app.setSteamTime(40);
		expect(steam.view).toMatchObject({ status: SteamMilkStatus.Manual });
		expect(steam.view?.appliedS ?? null).toBeNull();
	});

	it('is not set on an uncalibrated DE1, and the note says so', async () => {
		await load(SERIAL);
		await weigh(150);
		expect(steam.view?.note).toMatchObject({ notSet: SteamNotSet.NotCalibrated });
	});

	it('−5 s moves the stop, and Top up sets 5 s once', async () => {
		await load(SERIAL);
		await de1(STEAMING);
		expect(steam.view?.running).toMatchObject({ stopsAtS: 60, appStop: true, canStopSooner: true });
		await steam.stopSooner();
		expect(steam.view?.running?.stopsAtS).toBe(55);
		pass(30_000);
		await de1(PUFFING);
		expect(steam.view?.running?.puffing).toBe(true);
		await de1(IDLE);
		expect(steam.view?.topUp).toBe(SteamTopUp.Offered);
		expect(steam.lastStop?.steamingS).toBe(30);
		await steam.topUp();
		expect([SteamTopUp.Waiting, SteamTopUp.Set]).toContain(steam.view?.topUp);
	});
});

describe('Settings › Steam from milk weight', () => {
	it('shows each flow with its time, and the stops, of a DE1 whose serial reads 0 too', async () => {
		for (const serial of [SERIAL, 0]) {
			localStorage.clear();
			await load(serial);
			await steam.addPoint({ ...POINT, flowMlS: 1.2, milkG: 150, seconds: 36 });
			await steam.addPoint({ ...POINT, flowMlS: 0.8, milkG: 142, seconds: 48, atMs: 2 });
			await steamFor(20_000);
			// The example is the newest point's milk until a weigh sets a time.
			expect(steam.summary.flows.map((f) => [f.flowMlS, f.seconds, f.points.length])).toEqual([
				[expect.closeTo(1.2), 34, 1],
				[expect.closeTo(0.8), 48, 1]
			]);
			expect(steam.summary.stops).toBe(1);
			await steam.removePoint(2);
			expect(steam.summary.flows).toHaveLength(1);
		}
	});

	it('the switch reaches the core on an edit, and again after a panic reset', async () => {
		await load(SERIAL);
		await steam.addPoint(POINT);
		await weigh(150);
		expect(steam.view?.appliedS).toBe(34);
		getSettingsStore().set('steamFromMilk', false);
		flushSync();
		await settle();
		expect(steam.view?.status).toBe(SteamMilkStatus.Off);
		expect(steam.view?.appliedS ?? null).toBeNull();
		// A fresh core has it on until the app says otherwise.
		await core.setSteamFromMilk(true);
		await app.startSteamMilk();
		expect((await core.steamFromMilkView()).status).toBe(SteamMilkStatus.Off);
	});
});

describe('"Learn from my stops"', () => {
	/** 150 g weighed, steamed for `ms` of its 34 s, then Stop. */
	async function stoppedAfter(ms: number): Promise<void> {
		await weigh(150);
		await de1(STEAMING);
		pass(ms);
		app.applyCoreOutput(await core.requestMachineState(MachineState.Idle));
		await de1(IDLE);
		await settle();
	}
	const learned = () => steam.points.filter((p) => p.source === CalibrationSource.Learned).map((p) => p.seconds);

	it('adds a point once it is on, keeps it, and deletes it', async () => {
		await load(SERIAL);
		core.setWallClock(performance.now(), Date.now());
		await steam.addPoint(POINT);
		await stoppedAfter(28_000);
		expect(learned()).toEqual([]);

		getSettingsStore().set('steamLearnFromStops', true);
		flushSync();
		await stoppedAfter(28_000);
		expect(learned()).toEqual([28]);

		// A reload: saved, and still on.
		await load(SERIAL);
		core.setWallClock(performance.now(), Date.now() + 60_000);
		expect(learned()).toEqual([28]);
		await stoppedAfter(27_000);
		expect(learned()).toEqual([28, 27]);
		await steam.removePoint(steam.points[1].atMs);
		expect(learned()).toEqual([27]);
	});
});

describe('the calibration sheet', () => {
	it('holds 120 s while it is open, and fills in the milk and the steam', async () => {
		await load(SERIAL);
		await weigh(150);
		await steam.openSheet();
		expect(steam.view?.calibrating).toBeTruthy();
		expect(steam.draft?.milkWeighedG).toBeCloseTo(150, 0);
		await steamFor(36_000);
		expect(steam.draft?.timeSteamedS).toBe(36);
		await steam.closeSheet();
		expect(steam.view?.calibrating ?? null).toBeNull();
	});

	it('weighs the milk with "Steam from milk weight" off, and sets no time from it', async () => {
		await load(SERIAL);
		await steam.addPoint(POINT);
		getSettingsStore().set('steamFromMilk', false);
		flushSync();
		await settle();
		await steam.openSheet();
		await weigh(150);
		expect(steam.view).toMatchObject({ status: SteamMilkStatus.Off, containerId: 'container:jug' });
		expect(steam.view?.appliedS ?? null).toBeNull();
		expect(steam.draft?.milkWeighedG).toBeCloseTo(150, 0);
		// Lifted to steam it: the sheet keeps the milk.
		await hold(0, 1_500);
		await steamFor(36_000);
		expect(steam.draft?.milkWeighedG).toBeCloseTo(150, 0);
		expect(steam.draft?.timeSteamedS).toBe(36);
		expect(steam.lastStop?.milkG).toBeCloseTo(150, 0);
	});

	it('asks the next DE1 for the 120 s again when it is still open', async () => {
		await load(SERIAL);
		await steam.openSheet();
		const { onState } = (app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1.callbacks;
		app.applyCoreOutput(await core.reset());
		onState('disconnected');
		expect(steam.view?.calibrating ?? null).toBeNull();
		onState('ready');
		await settle();
		expect(steam.view?.calibrating).toBeTruthy();
		await steam.closeSheet();
		app.applyCoreOutput(await core.reset());
		onState('disconnected');
		onState('ready');
		await settle();
		expect(steam.view?.calibrating ?? null).toBeNull();
	});

	it('says why a point was refused', async () => {
		await load(SERIAL);
		expect(await steam.addPoint({ ...POINT, seconds: 0 })).toBe('Not a usable point');
	});
});

describe("the calibration sheet's Steam button (X55)", () => {
	Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);
	let sheet: ReturnType<typeof mount> | null = null;
	afterEach(() => {
		if (sheet) unmount(sheet);
		sheet = null;
		document.body.innerHTML = '';
	});

	/** The sheet, open, over the real app; every machine request it makes. */
	async function open() {
		const asked = vi.spyOn(app as unknown as { requestMachineState(s: MachineState): Promise<void> }, 'requestMachineState');
		await steam.openSheet();
		sheet = mount(CalibrateSteamSheet, { target: document.body, props: { app: app as never } });
		flushSync();
		return asked;
	}
	const button = () => {
		flushSync();
		const found = [...document.querySelectorAll('button')].filter((b) => ['Steam', 'Stop', 'Purge'].includes(b.textContent?.trim() ?? ''));
		expect(found.length).toBeLessThanOrEqual(1);
		return found[0] ?? null;
	};
	const label = () => button()?.textContent?.trim() ?? null;
	const link = (s: string) => (app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1.callbacks.onState(s);

	it('starts, stops and purges with the requests Brew sends', async () => {
		await load(SERIAL);
		const asked = await open();
		expect(label()).toBe('Steam');
		button()!.click();
		expect(asked.mock.calls).toEqual([[MachineState.Steam]]);
		await settle();
		await de1(STEAMING);
		expect(label()).toBe('Stop');
		pass(36_000);
		const stop = button()!;
		stop.click();
		expect(asked.mock.calls).toEqual([[MachineState.Steam], [MachineState.Idle]]);
		await settle();
		await de1(PUFFING);
		expect(label()).toBe('Purge');
		// A press held on Stop since before the puff went with that button.
		expect(stop.isConnected).toBe(false);
		button()!.click();
		expect(asked.mock.calls).toEqual([[MachineState.Steam], [MachineState.Idle], [MachineState.Idle]]);
		await settle();
		await de1(IDLE);
		expect(label()).toBe('Steam');
		expect(steam.draft?.timeSteamedS).toBe(36);
	});

	// 4: a controller the app can start past, but whose steam it isn't known to stop.
	it.each([3, 4])('shows no button with GhcInfo %s, at rest, steaming or puffing', async (ghc) => {
		await load(SERIAL, ghc);
		const asked = await open();
		for (const state of [IDLE, STEAMING, PUFFING, IDLE]) {
			await de1(state);
			expect(label()).toBeNull();
		}
		expect(asked).not.toHaveBeenCalled();
	});

	it('shows none on the next DE1 until that one says it has no group head controls', async () => {
		await load(SERIAL);
		await open();
		expect(label()).toBe('Steam');
		app.applyCoreOutput(await core.reset());
		link('disconnected');
		link('ready');
		for (const state of [IDLE, STEAMING, IDLE]) {
			await de1(state);
			expect(label()).toBeNull();
		}
		await feed('De1MmrRead', mmr(0x80381c, 0));
		expect(label()).toBe('Steam');
	});

	it('shows none on a reconnect that kept the policy, until GhcInfo is read again', async () => {
		await load(SERIAL, 4);
		await open();
		const ui = getCremaUiState();
		expect(ui.current.startPolicy).toBe('AppStart');
		const { [MmrRegister.GhcInfo]: _, ...unread } = ui.current.de1MachineInfo;
		ui.patch({ de1MachineInfo: unread });
		expect(label()).toBeNull();
		await feed('De1MmrRead', mmr(0x80381c, 4));
		expect(label()).toBeNull();
		await feed('De1MmrRead', mmr(0x80381c, 0));
		expect(label()).toBe('Steam');
	});

	it('only starts a DE1 at rest', async () => {
		await load(SERIAL);
		const asked = await open();
		const can = () => button()?.disabled === false;
		// Asleep or on its schedule, the DE1 wakes for steam, as from Brew.
		for (const rest of [0, 21, 2]) {
			await de1([rest, 0]);
			expect(can()).toBe(true);
		}
		// A shot, hot water, a flush, a descale, a clean, a refill.
		for (const busy of [[4, 5], [6, 5], [15, 5], [10, 8], [18, 13], [17, 0]]) {
			await de1(busy);
			expect(label()).toBe('Steam');
			expect(can()).toBe(false);
			button()!.click();
			await de1(IDLE);
			await settle();
			expect(can()).toBe(true);
		}
		const ui = getCremaUiState();
		ui.patch({ shotStarting: true });
		expect(can()).toBe(false);
		ui.patch({ shotStarting: false });
		expect(can()).toBe(true);
		// A descale held while the DE1 preheats.
		ui.patch({ maintenance: {} as never });
		expect(can()).toBe(false);
		ui.patch({ maintenance: null });
		expect(asked).not.toHaveBeenCalled();
	});

	it('can’t start over a recipe run', async () => {
		await load(SERIAL);
		const phase = vi.spyOn(app as unknown as { localRecipeView: unknown }, 'localRecipeView', 'get');
		for (const [p, can] of [[RunPhase.Running, false], [RunPhase.Paused, false], [RunPhase.Armed, true], [RunPhase.Done, true]] as const) {
			phase.mockReturnValue({ runId: 'run', phase: p });
			await open();
			expect(button()?.disabled, p).toBe(!can);
			unmount(sheet!);
			sheet = null;
		}
	});

	it.each([MachineState.HotWater, MachineState.HotWaterRinse, MachineState.Steam])('can’t start while %s is asked for and hasn’t begun', async (flow) => {
		await load(SERIAL);
		await open();
		const ask = async (s: MachineState) => {
			await (app as unknown as { requestMachineState(s: MachineState): Promise<void> }).requestMachineState(s);
			await settle();
		};
		await ask(flow);
		expect(button()?.disabled).toBe(true);
		// Called off.
		await ask(MachineState.Idle);
		expect(button()?.disabled).toBe(false);
		// Never begun: the core gives up after 5 s.
		await ask(flow);
		pass(5_100);
		app.applyCoreOutput(await core.onTick(performance.now()));
		expect(button()?.disabled).toBe(false);
	});

	it('can’t start while the link is being recovered, and goes with the DE1', async () => {
		await load(SERIAL);
		await open();
		expect(button()?.disabled).toBe(false);
		link('reconnecting');
		expect(label()).toBe('Steam');
		expect(button()?.disabled).toBe(true);
		app.applyCoreOutput(await core.de1LinkLost());
		link('ready');
		// Until the DE1 says what it does.
		expect(button()?.disabled ?? true).toBe(true);
		await de1(IDLE);
		expect(button()?.disabled).toBe(false);
		link('disconnected');
		expect(label()).toBeNull();
	});
});

it.each([false, true])('Brew takes Stop away once the wand puffs, so a held press can’t purge (phone: %s)', (phone) => {
	const run = { stopsAtS: 34, milkG: 142, appStop: true, canStopSooner: true, puffing: false };
	const props = $state({ run, elapsedSec: 12, unit: 'g' as never, phone, onSooner: vi.fn(), onStop: vi.fn() });
	const card = mount(SteamRunCard, { target: document.body, props });
	flushSync();
	const named = (name: string) => [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === name);
	const stop = named('Stop')!;
	props.run.puffing = true;
	flushSync();
	expect(named('Purge')).toBeTruthy();
	expect(stop.isConnected).toBe(false);
	unmount(card);
});
