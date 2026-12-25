/** Brew's weight tile with a container on the scale (#670), wide and phone, and tap to tare. */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';

const layout = vi.hoisted(() => ({ current: false }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));
vi.mock('$app/navigation', () => ({ goto: vi.fn(), beforeNavigate: vi.fn(), afterNavigate: vi.fn() }));

import { ContainerShape, MachineState, ScaleRole, StartPolicy, TargetMode, UsualScale, VesselSource, WeightChipShows, type MeasureView } from '#lib/core/crema-core.js';
import { getBeanStore } from '#lib/bean/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { applyEvent, getCremaUiState, INITIAL_SNAPSHOT, NO_DOSE_SCALE, NO_VESSEL, type VesselView } from '#lib/state/ui-state.svelte.js';
import type { CremaApp, UiSnapshot } from '#lib/state/index.js';
import { fakeCupApp } from '#lib/testing/fake-cup.js';
import { ReactiveBox } from '#lib/testing/reactive-box.svelte.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';

// Each one ends at once, so a closed sheet leaves the page.
Element.prototype.animate = vi.fn(() => {
	const animation = { cancel: vi.fn(), finish: vi.fn(), onfinish: null as (() => void) | null };
	queueMicrotask(() => animation.onfinish?.());
	return animation as unknown as Animation;
});
const settled = () => new Promise((done) => setTimeout(done));

const library = getBeanStore();
let component: ReturnType<typeof mount> | null = null;

beforeEach(async () => {
	library.clearAll();
	layout.current = false;
	const profiles = getProfileStore();
	await profiles.ensureLoaded();
	profiles.setActive(profiles.all[0].id);
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

function glassOn(view: Partial<VesselView> = {}) {
	const out = library.addContainer({ name: 'Example glass', emptyG: 350, shape: ContainerShape.Glass });
	if (out.kind !== 'saved') throw new Error(out.details);
	return {
		[ScaleRole.Cup]: { ...NO_VESSEL, containerId: out.details.id, source: VesselSource.Recognised, ...view },
		[ScaleRole.Dose]: NO_VESSEL
	};
}
const measure = (m: Partial<MeasureView>): MeasureView => ({ scale: ScaleRole.Cup, stepG: 0, vesselTotalG: 0, ledger: [], ...m });

async function render(patch: Partial<UiSnapshot>) {
	const box = new ReactiveBox({
		...getCremaUiState().current,
		startPolicy: StartPolicy.AppStart,
		de1State: 'ready',
		machineStateName: MachineState.Idle,
		scaleState: 'ready',
		...patch
	} as UiSnapshot);
	const calls = {
		tareScale: vi.fn(async () => {}),
		tareDoseScale: vi.fn(async () => {}),
		sayTareRefused: vi.fn(),
		pickContainer: vi.fn(async () => {}),
		weightChip: vi.fn(() => WeightChipShows.Scale)
	};
	const app = fakeCupApp({
		state: {
			get current() {
				return box.value;
			}
		},
		setBrewParamsSnapshot: vi.fn(),
		grinderSettingsFor: () => null,
		steamSteamingElapsedMs: () => 0,
		...calls
	}) as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app, component: BrewDashboard, props: { get ui() { return box.value; } } } });
	flushSync();
	await tick();
	const text = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
	const tile = () =>
		layout.current
			? target.querySelector('.pmstat-scale')!
			: [...target.querySelectorAll('.crema-readout')].find((r) => /WEIGHT|CUP/.test(text(r.querySelector('.crema-readout-label'))))!;
	/** The app's snapshot moves on. */
	const set = (next: Partial<UiSnapshot>) => {
		box.value = { ...box.value, ...next };
		flushSync();
	};
	const openPicker = () => {
		(tile().querySelector('button.pmstat') ?? tile()).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
		flushSync();
	};
	const menu = (name: string) => [...target.querySelectorAll<HTMLButtonElement>('.vmenu-row')].find((b) => text(b).startsWith(name));
	return { target, calls, text, tile, set, openPicker, menu };
}

describe('Brew\'s weight tile with a container', () => {
	it('shows the chip, the net and the gross', async () => {
		const p = await render({ scaleWeight: 350, scaleNet: 0, vessels: glassOn() });
		expect(p.text(p.tile().querySelector('.vchip'))).toBe('Example glass');
		expect(p.text(p.tile().querySelector('.crema-readout-val'))).toBe('0.0 g net');
		expect(p.text(p.tile().querySelector('.crema-readout-target'))).toBe('gross 350.0 g · tap to tare');
	});

	it('the ratio never counts the glass', async () => {
		const ratio = (p: Awaited<ReturnType<typeof render>>) =>
			p.text([...p.target.querySelectorAll('.crema-target')].find((c) => /^Ratio/.test(p.text(c)))?.querySelector('.crema-target-val span'));
		const vessels = glassOn();
		expect(ratio(await render({ scaleWeight: 350, scaleNet: 0, vessels }))).toBe('1:0');
		unmount(component!);
		document.body.innerHTML = '';
		// No container: the scale's own weight, as before.
		expect(ratio(await render({ scaleWeight: 350, scaleNet: null }))).not.toBe('1:0');
	});

	it('milk is no yield and no ratio between shots (#1131)', async () => {
		const stopTargets = { weightG: 36 } as UiSnapshot['stopTargets'];
		const cards = async (contents: string) => {
			const p = await render({
				scaleWeight: 492,
				scaleNet: 142,
				stopTargets,
				vessels: glassOn({ measure: measure({ stepG: 142, vesselTotalG: 142, contents }) })
			});
			const card = (name: RegExp) => [...p.target.querySelectorAll('.crema-target')].find((c) => name.test(p.text(c)))!;
			const read = {
				tile: p.text(p.tile().querySelector('.crema-readout-val')),
				live: p.text(card(/^Stop conditions/).querySelector('.crema-stopcond-live')),
				bar: card(/^Stop conditions/).querySelector<HTMLElement>('.crema-stopcond-bar span')!.style.width,
				ratio: p.text(card(/^Ratio/).querySelector('.crema-target-val span'))
			};
			unmount(component!);
			component = null;
			document.body.innerHTML = '';
			library.clearAll();
			return read;
		};
		expect(await cards('milk'), 'as an empty scale; the tile keeps the milk').toEqual({ tile: '142.0 g milk', live: '0.0', bar: '0%', ratio: '1:0' });
		const coffee = await cards('beverage');
		expect(coffee.live).toBe('142.0');
		expect(coffee.bar).toBe('100%');
		expect(coffee.ratio).not.toBe('1:0');
	});

	it('a shot into a container of milk still shows its own yield (#1131)', async () => {
		const vessels = glassOn({ measure: measure({ stepG: 20, vesselTotalG: 120, contents: 'milk' }) });
		const p = await render({
			scaleWeight: 20,
			scaleNet: 120,
			vessels,
			stopTargets: { weightG: 36 } as UiSnapshot['stopTargets'],
			machineStateName: MachineState.Espresso,
			shotInProgress: true
		});
		expect(p.text(p.target.querySelector('.crema-stopcond-live'))).toBe('20.0');
	});

	it.each([
		['a volume stop', { volumeMl: 36 }],
		['no stop set', {}]
	])('Stop conditions leave the page while steam, hot water or a flush runs (%s)', async (_n, stops) => {
		const p = await render({ stopTargets: stops as UiSnapshot['stopTargets'], dispensedVolume: 28 });
		const card = () => [...p.target.querySelectorAll('.crema-target')].find((c) => /^Stop conditions/.test(p.text(c))) ?? null;
		expect(card(), 'at rest').not.toBeNull();
		for (const flow of [MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse]) {
			p.set({ machineStateName: flow });
			expect(card(), flow).toBeNull();
		}
		p.set({ machineStateName: MachineState.Espresso, shotInProgress: true });
		expect(card(), 'during a shot').not.toBeNull();
	});

	it.each([
		[MachineState.Steam, 'Steaming'],
		[MachineState.HotWater, 'Pouring'],
		[MachineState.HotWaterRinse, 'Pouring']
	])('at rest after %s, the volume row is still the last shot\'s', async (flow, substate) => {
		type Event = Parameters<typeof applyEvent>[1];
		const state = (s: MachineState, sub: string) => ({ type: 'MachineStateChanged', content: { state: s, substate: sub } }) as Event;
		const telemetry = (ml: number) => ({
			type: 'Telemetry',
			content: {
				elapsed: 0, group_pressure: 1, group_flow: 1, head_temp: 93, mix_temp: 92, steam_temp: 150, dispensed_volume: ml,
				set_head_temp: 93, set_group_pressure: 9, set_group_flow: 0, counted_ml: 0
			}
		}) as Event;
		const run = (from: UiSnapshot, ...events: Event[]) => events.reduce((s, e) => applyEvent(s, e), from);
		const start = { ...INITIAL_SNAPSHOT, de1State: 'ready', stopTargets: { volumeMl: 36 } as UiSnapshot['stopTargets'] } as UiSnapshot;
		const p = await render(start);
		const row = () => {
			const card = [...p.target.querySelectorAll('.crema-target')].find((c) => /^Stop conditions/.test(p.text(c)));
			return card && [p.text(card.querySelector('.crema-stopcond-val')), card.querySelector<HTMLElement>('.crema-stopcond-bar span')!.style.width];
		};
		// The core counts the flow's water from 0, or on top of the shot's: neither shows.
		const flowRuns = (s: UiSnapshot) => run(s, state(flow, substate), telemetry(41), state(MachineState.Idle, 'Ready'), telemetry(41));
		let now = flowRuns(start);
		p.set(now);
		expect(row(), 'no shot yet').toEqual(['0 / 36ml', '0%']);

		now = run(now, state(MachineState.Espresso, 'Heating'), { type: 'ShotStarted' } as Event, state(MachineState.Espresso, 'Pouring'), telemetry(18));
		p.set(now);
		expect(row(), 'during a shot').toEqual(['18 / 36ml', '50%']);
		now = run(now, state(MachineState.Idle, 'Ready'), telemetry(18));
		p.set(now);
		expect(row(), 'after it').toEqual(['18 / 36ml', '50%']);

		now = flowRuns(now);
		p.set(now);
		expect(now.dispensedVolume, 'the water readout keeps the flow\'s').toBe(41);
		expect(row(), 'after the flow').toEqual(['18 / 36ml', '50%']);
	});

	it('a step counts to its target, and the line opens what went in', async () => {
		const vessels = glassOn({
			measure: measure({
				stepG: 112,
				vesselTotalG: 262,
				contents: 'milk',
				target: { mode: TargetMode.Add, g: 150 },
				ledger: [{ contents: 'ice', grams: 150, atMs: 0 }]
			})
		});
		const p = await render({ scaleWeight: 612, scaleNet: 262, vessels });
		expect(p.text(p.tile().querySelector('.crema-readout-val'))).toBe('+112 / 150 g milk');
		const line = p.tile().querySelector<HTMLButtonElement>('button.vline')!;
		expect(p.text(line)).toBe('262 g in Example glass ›');
		line.click();
		flushSync();
		expect([...p.target.querySelectorAll('.vledger li')].map((li) => p.text(li))).toEqual(['Ice150 g', 'Milk112 g']);
		expect(p.calls.tareScale, 'the line isn\'t a tare').not.toHaveBeenCalled();
	});

	it.each([['wide', false], ['phone', true]])('a tap tares as before; mid-shot it says why not (%s)', async (_n, phone) => {
		layout.current = phone;
		const vessels = glassOn();
		const tapTile = (p: Awaited<ReturnType<typeof render>>) =>
			(phone ? p.tile().querySelector<HTMLElement>('button.pmstat') : (p.tile() as HTMLElement))!.click();
		const idle = await render({ scaleWeight: 350, scaleNet: 0, vessels });
		tapTile(idle);
		expect(idle.calls.tareScale).toHaveBeenCalledOnce();
		expect(idle.calls.sayTareRefused).not.toHaveBeenCalled();
		unmount(component!);
		document.body.innerHTML = '';
		const shot = await render({ scaleWeight: 20, scaleNet: 20, vessels, machineStateName: MachineState.Espresso });
		tapTile(shot);
		expect(shot.calls.tareScale).not.toHaveBeenCalled();
		expect(shot.calls.sayTareRefused).toHaveBeenCalledOnce();
	});

	it('mid-shot the tile keeps the yield target beside the vessel line', async () => {
		const vessels = glassOn({ measure: measure({ stepG: 36.4, vesselTotalG: 138.4, scaleZeroG: 452, contents: 'beverage' }) });
		const p = await render({ scaleWeight: 36.4, scaleNet: 138.4, vessels, machineStateName: MachineState.Espresso });
		expect(p.text(p.tile().querySelector('.crema-readout-val'))).toBe('36.4 g');
		expect(p.text(p.tile().querySelector('.crema-readout-target'))).toMatch(/^target [\d.]+ g · 138 g in Example glass$/);
	});

	it('a shot shows its own weight, not the ice already in the glass, until it completes', async () => {
		// Auto-tare off: the core's reading is the shot's, its net the glass's contents.
		const vessels = glassOn({ measure: measure({ stepG: 36, vesselTotalG: 136, contents: 'beverage' }) });
		const p = await render({ scaleWeight: 36, scaleNet: 136, vessels, machineStateName: MachineState.Espresso, shotInProgress: true });
		const value = () => p.text(p.tile().querySelector('.crema-readout-val'));
		expect(value()).toBe('36.0 g');
		p.set({ machineStateName: MachineState.Idle });
		expect(value(), 'the drip').toBe('36.0 g');
		p.set({ scaleWeight: 486, shotInProgress: false });
		expect(value(), 'between shots').toMatch(/^136\.0 g/);
	});

	it('on the phone too', async () => {
		layout.current = true;
		const p = await render({ scaleWeight: 36, scaleNet: 136, vessels: glassOn(), machineStateName: MachineState.Espresso });
		expect(p.text(p.tile().querySelector('button.pmstat'))).toMatch(/(^|\D)36\.0/);
	});

	it('Tare now tares the sheet\'s scale, though the tile moved to the dose scale', async () => {
		const p = await render({ scaleWeight: 350, scaleNet: 0, vessels: glassOn(), doseScale: { ...NO_DOSE_SCALE, state: 'ready', weight: 0 } });
		p.openPicker();
		p.calls.weightChip.mockReturnValue(WeightChipShows.Dose);
		p.set({ scaleWeight: 350.1 });
		expect(p.target.textContent, 'the tile moved').toContain('DOSE');
		p.menu('Tare now')!.click();
		expect(p.calls.tareScale).toHaveBeenCalledOnce();
		expect(p.calls.tareDoseScale).not.toHaveBeenCalled();
	});

	it.each([
		['its scale drops', { scaleState: 'reconnecting' }, { scaleState: 'ready' }],
		['a shot starts', { machineStateName: MachineState.Espresso }, { machineStateName: MachineState.Idle }],
		['hot water starts', { machineStateName: MachineState.HotWater }, { machineStateName: MachineState.Idle }]
	] as [string, Partial<UiSnapshot>, Partial<UiSnapshot>][])('the picker closes when %s, and stays closed after', async (_n, ends, after) => {
		const p = await render({ scaleWeight: 350, scaleNet: 0, vessels: glassOn() });
		p.openPicker();
		expect(p.menu('No container'), 'it was open').toBeDefined();
		p.set(ends);
		await settled();
		expect(p.target.querySelector('.vmenu')).toBeNull();
		p.set(after);
		await settled();
		expect(p.target.querySelector('.vmenu')).toBeNull();
	});

	it('the chip picks nothing while the scale is away', async () => {
		const vessels = glassOn();
		const mug = library.addContainer({ name: 'Example mug', emptyG: 350.4, shape: ContainerShape.Mug, usualScale: UsualScale.Cup });
		if (mug.kind !== 'saved') throw new Error(mug.details);
		vessels[ScaleRole.Cup] = { ...vessels[ScaleRole.Cup], others: [mug.details.id] };
		const p = await render({ scaleWeight: 350, scaleNet: 0, vessels });
		const chip = () => p.tile().querySelector<HTMLButtonElement>('button.vchip')!;
		chip().click();
		expect(p.calls.pickContainer).toHaveBeenCalledOnce();
		p.set({ scaleState: 'reconnecting' });
		chip()?.click();
		expect(p.calls.pickContainer).toHaveBeenCalledOnce();
	});

	it('the phone tile shows the chip and the net, and a hold opens the picker', async () => {
		layout.current = true;
		const p = await render({ scaleWeight: 350, scaleNet: 0, vessels: glassOn() });
		expect(p.text(p.tile())).toContain('0.0g');
		expect(p.text(p.tile().querySelector('.vchip'))).toBe('Example glass');
		p.tile().querySelector('button.pmstat')!.dispatchEvent(new MouseEvent('contextmenu', { cancelable: true }));
		flushSync();
		expect(p.text(p.target.querySelector('.vmenu'))).toContain('No container');
	});

	it('with no container the tile is today\'s', async () => {
		const p = await render({ scaleWeight: 12.3 });
		expect(p.tile().querySelector('.vchip')).toBeNull();
		expect(p.text(p.tile().querySelector('.crema-readout-val'))).toBe('12.3 g');
		expect(p.text(p.tile().querySelector('.crema-readout-target'))).toMatch(/^target /);
	});
});
