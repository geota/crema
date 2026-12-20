/** Steam from milk weight on Brew and the Steam card (#848): each state's words and buttons. */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';

import { initTestWasm } from '#lib/testing/test-init.js';
import { getBeanStore } from '#lib/bean/index.js';
import { ContainerShape, UsualScale } from '#lib/bean/container.js';
import { CalibrationSource, SteamMilkStatus, SteamNotSet, SteamTopUp, type SteamMilkNote, type SteamMilkView, type SteamRunView, type SteamStopRecord } from '#lib/core/crema-core.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
import { newDraft } from '#lib/steam/draft.js';
import CalibrateSteamSheet from './CalibrateSteamSheet.svelte';
import SteamCardLine from './SteamCardLine.svelte';
import SteamFromMilkRows from './SteamFromMilkRows.svelte';
import SteamPointsSheet from './SteamPointsSheet.svelte';
import SteamRestCard from './SteamRestCard.svelte';
import SteamRunCard from './SteamRunCard.svelte';

Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

const steam = getSteamMilkStore();
let component: ReturnType<typeof mount> | null = null;
let jugId: string;

beforeAll(async () => {
	await initTestWasm();
});
beforeEach(() => {
	getSettingsStore().reset();
	const library = getBeanStore();
	library.clearAll();
	library.addContainer({ name: 'Small jug', emptyG: 226, capacityG: 600, shape: ContainerShape.Jug, usualScale: UsualScale.Any, usualContents: 'milk' });
	jugId = library.containers[0].id;
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	steam.view = null;
	steam.draft = null;
	document.body.innerHTML = '';
});

const view = (over: Partial<SteamMilkView> = {}): SteamMilkView =>
	({ status: SteamMilkStatus.NoMilk, milkG: null, containerId: jugId, flowMlS: 1.2, note: null, running: null, topUp: null, calibrating: null, ...over }) as SteamMilkView;
const note = (over: Partial<SteamMilkNote> = {}): SteamMilkNote => ({ milkG: 142, containerId: jugId, seconds: null, neededS: null, notSet: null, ...over }) as SteamMilkNote;
const run = (over: Partial<SteamRunView> = {}): SteamRunView => ({ stopsAtS: 34, milkG: 142, appStop: true, canStopSooner: true, puffing: false, ...over }) as SteamRunView;

function render<P extends Record<string, unknown>>(what: Component<P>, props: P) {
	if (component) unmount(component);
	document.body.innerHTML = '';
	component = mount(what, { target: document.body, props });
	flushSync();
	const text = () => document.body.textContent?.replace(/\s+/g, ' ').trim() ?? '';
	const buttons = () => [...document.querySelectorAll('button')].map((b) => b.textContent?.trim());
	const button = (name: string) => [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === name)!;
	return { text, buttons, button };
}

describe('the steam card at rest', () => {
	const rest = (v: SteamMilkView, phone = false, lastStop: SteamStopRecord | null = null) => {
		const onTopUp = vi.fn();
		const onCalibrate = vi.fn();
		return { ...render(SteamRestCard as never, { view: v, lastStop, unit: 'g', phone, onTopUp, onCalibrate }), onTopUp, onCalibrate };
	};

	it('says the time set, and for what milk', () => {
		const set = view({ note: note({ seconds: 34 }) });
		expect(rest(set).text()).toBe('Steam Steam set · 34 s 142 g milk in Small jug');
		expect(rest(set, true).text()).toBe('Steam set · 34 s 142 g milk');
	});

	it.each([
		[SteamNotSet.SteamOff, 'Steam is off.', false],
		[SteamNotSet.TooLittle, '142 g milk is too little.', false],
		[SteamNotSet.OverCapacity, '142 g is more than Small jug holds.', false],
		[SteamNotSet.NotCalibrated, "This DE1 isn't calibrated. · Calibrate", true],
		[SteamNotSet.FlowNotCalibrated, '1.2 ml/s isn’t calibrated. · Calibrate', true]
	])('says why none is set: %s', (notSet, reason, calibrates) => {
		for (const phone of [false, true]) {
			const c = rest(view({ note: note({ notSet }) }), phone);
			expect(c.text()).toContain('Steam time not set');
			expect(c.text()).toContain(reason);
			expect(c.buttons()).toEqual(calibrates ? ['Calibrate'] : []);
			if (calibrates) {
				c.button('Calibrate').click();
				expect(c.onCalibrate).toHaveBeenCalledOnce();
			}
		}
	});

	it('after a steam, offers Top up 5 s once, over an older note', () => {
		const stop = { steamingS: 34, milkG: 142 } as unknown as SteamStopRecord;
		const v = view({ note: note({ seconds: 34 }), topUp: SteamTopUp.Offered });
		const c = rest(v, false, stop);
		expect(c.text()).toBe('Steam Steamed 34 s 142 g milk Wipe the wand. The DE1 purged it. Top up 5 s');
		c.button('Top up 5 s').click();
		expect(c.onTopUp).toHaveBeenCalledOnce();
		expect(rest({ ...v, topUp: SteamTopUp.Waiting }, true, stop).button('Top up 5 s').disabled).toBe(true);
		const set = rest({ ...v, topUp: SteamTopUp.Set }, false, stop);
		expect(set.text()).toBe('Steam Set to 5 s Wand back in the milk · press Steam');
		expect(set.buttons()).toEqual([]);
	});
});

describe('the steam card while steaming', () => {
	const running = (r: SteamRunView, phone = false) => {
		const onSooner = vi.fn();
		const onStop = vi.fn();
		return { ...render(SteamRunCard as never, { run: r, elapsedSec: 12, unit: 'g', phone, onSooner, onStop }), onSooner, onStop };
	};

	it.each([false, true])('has −5 s and Stop (phone: %s)', (phone) => {
		const c = running(run(), phone);
		expect(c.text()).toContain('142 g milk · stops at 34 s');
		expect(c.buttons()).toEqual(['−5 s', 'Stop']);
		c.button('−5 s').click();
		expect(c.onSooner).toHaveBeenCalledOnce();
		c.button('Stop').click();
		expect(c.onStop).toHaveBeenCalledOnce();
		expect(running(run({ canStopSooner: false }), phone).button('−5 s').disabled).toBe(true);
		expect(running(run({ milkG: undefined }), phone).text()).toContain('Stops at 34 s');
		// Just after a dropped link, the DE1's timer isn't known.
		const unknown = running(run({ stopsAtS: undefined, canStopSooner: false }), phone).text();
		expect(unknown).toContain('12.0 s');
		expect(unknown).toContain('142 g milk');
		expect(unknown).not.toMatch(/stops at|\//i);
	});

	it.each([false, true])('only purges once the timer has ended (phone: %s)', (phone) => {
		const c = running(run({ puffing: true }), phone);
		expect(c.text()).toContain('Lift the jug away');
		expect(c.text()).toContain('The wand puffs until you purge it.');
		expect(c.buttons()).toEqual(['Purge']);
	});

	it.each([false, true])('has no buttons where the group head stops it (phone: %s)', (phone) => {
		const c = running(run({ appStop: false, canStopSooner: false }), phone);
		expect(c.text()).toContain('Stop at the group head.');
		expect(c.buttons()).toEqual([]);
		const puff = running(run({ appStop: false, puffing: true }), phone);
		expect(puff.text()).toContain('The wand puffs until you purge it at the group head.');
		expect(puff.buttons()).toEqual([]);
	});
});

describe("the Steam card's line", () => {
	const line = (over: Partial<SteamMilkView>) => {
		steam.view = view({ milkG: 142, ...over });
		return render(SteamCardLine as never, { onCalibrate: vi.fn() }).text();
	};

	it.each<[string, Partial<SteamMilkView>]>([
		['', { status: SteamMilkStatus.Off }],
		['', { status: SteamMilkStatus.Recipe }],
		['', { status: SteamMilkStatus.NoMilk }],
		['Steam is off, so nothing is set.', { status: SteamMilkStatus.SteamOff }],
		['142 g milk · weighing…', { status: SteamMilkStatus.Weighing }],
		['Set for 142 g milk', { status: SteamMilkStatus.Set, appliedS: 34, appliedMilkG: 142 }],
		['142 g milk · Calibrate', { status: SteamMilkStatus.NotCalibrated }],
		['1.2 ml/s isn’t calibrated · Calibrate', { status: SteamMilkStatus.FlowNotCalibrated }],
		['142 g milk is too little. Not set.', { status: SteamMilkStatus.TooLittle }],
		['142 g is more than Small jug holds. Not set.', { status: SteamMilkStatus.OverCapacity }],
		['142 g milk · set after this steam', { status: SteamMilkStatus.Waiting, running: run() }],
		['520 g milk needs 125 s. 120 s is the most.', { status: SteamMilkStatus.Set, milkG: 520, neededS: 125, appliedS: 120, appliedMilkG: 520 }],
		['Typed. The next milk weigh sets it again.', { status: SteamMilkStatus.Manual }]
	])('%s', (text, over) => {
		expect(line(over)).toBe(text);
	});

	it('says how old a time is once the jug is gone', () => {
		const at = performance.now() - 12 * 60_000;
		expect(line({ status: SteamMilkStatus.NoMilk, appliedS: 34, appliedMilkG: 142, appliedAtMs: at })).toBe('Set for 142 g milk, 12 min ago');
	});
});

describe('the Settings rows', () => {
	const guided = (atMs: number) => ({ flowMlS: 1.2, milkG: 150, seconds: 36, finishC: 60, atMs, source: CalibrationSource.Guided });

	it('lists the flows, opens their points and has both switches', () => {
		const calls = { onToggle: vi.fn(), onLearn: vi.fn(), onCalibrate: vi.fn(), onDeletePoint: vi.fn() };
		const flows = [
			{ flowMlS: 0.8, seconds: 48, points: [guided(1)] },
			{ flowMlS: 1.2, seconds: 34, points: [guided(2), guided(3)] }
		];
		const c = render(SteamFromMilkRows as never, { on: true, flows, exampleG: 142, unit: 'g', learn: false, stops: 212, ...calls });
		expect(c.text()).toContain('1 point · 142 g steams for 48 s');
		expect(c.text()).toContain('2 points · 142 g steams for 34 s');
		expect(c.text()).toContain('Crema works out flows between 0.8 and 1.2 ml/s.');
		expect(c.text()).toContain('It keeps the newest 500');
		expect(c.text()).toContain('212');
		c.button('Calibrate').click();
		expect(calls.onCalibrate).toHaveBeenCalledOnce();
		const click = (label: string) => {
			document.querySelector<HTMLElement>(`[aria-label="${label}"]`)!.click();
			flushSync();
		};
		click('Steam from milk weight');
		expect(calls.onToggle).toHaveBeenCalledWith(false);
		click('Learn from my stops');
		expect(calls.onLearn).toHaveBeenCalledWith(true);
		click('Edit 1.2 ml/s');
		[...document.querySelectorAll('button')].filter((b) => b.textContent?.trim() === 'Delete')[1].click();
		expect(calls.onDeletePoint).toHaveBeenCalledWith(3);
	});

	it('says how to start with nothing calibrated', () => {
		const c = render(SteamFromMilkRows as never, { on: true, onToggle: vi.fn(), flows: [], exampleG: null, unit: 'g', learn: false, onLearn: vi.fn(), stops: 0, onCalibrate: vi.fn(), onDeletePoint: vi.fn() });
		expect(c.text()).toContain('Steam a weighed jug once, and Crema works out the rest.');
	});
});

describe('the calibration sheets', () => {
	it('save a point only once it is complete, and show a refusal', async () => {
		steam.view = view();
		steam.draft = newDraft(0);
		const add = vi.spyOn(steam, 'addPoint').mockResolvedValue('Calibrated at four flows already');
		const c = render(CalibrateSteamSheet as never, { app: null });
		expect(c.buttons().filter((b) => b?.startsWith('≈'))).toEqual(['≈ 55 °C', '≈ 60 °C', '≈ 65 °C']);
		expect(c.button('Save').disabled).toBe(true);
		const [milk, time] = [...document.querySelectorAll('input')] as HTMLInputElement[];
		for (const [field, value] of [[milk, '150'], [time, '36']] as const) {
			field.value = value;
			field.dispatchEvent(new Event('input', { bubbles: true }));
			flushSync();
		}
		expect(c.text()).toContain('150 g in 36 s at 1.2 ml/s.');
		c.button('Save').click();
		await Promise.resolve();
		await Promise.resolve();
		flushSync();
		expect(add).toHaveBeenCalledWith(expect.objectContaining({ flowMlS: 1.2, milkG: 150, seconds: 36, finishC: 60, source: CalibrationSource.Typed }));
		expect(c.text()).toContain('Calibrated at four flows already');
		expect(steam.draft).not.toBeNull();
		add.mockRestore();
	});

	it('deletes a point, and closes with the last one', () => {
		const onDelete = vi.fn();
		const onClose = vi.fn();
		const points = [{ flowMlS: 1.2, milkG: 150, seconds: 36, finishC: 60, atMs: 5, source: CalibrationSource.Guided }];
		const c = render(SteamPointsSheet as never, { flowMlS: 1.2, points, onDelete, onClose });
		expect(c.text()).toContain('150 g in 36 s');
		c.button('Delete').click();
		expect(onDelete).toHaveBeenCalledWith(5);
		expect(onClose).toHaveBeenCalled();
	});
});
