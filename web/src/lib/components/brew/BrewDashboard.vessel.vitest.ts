/** Brew's weight tile with a container on the scale (#670), wide and phone, and tap to tare. */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';

const layout = vi.hoisted(() => ({ current: false }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));
vi.mock('$app/navigation', () => ({ goto: vi.fn(), beforeNavigate: vi.fn(), afterNavigate: vi.fn() }));

import { ContainerShape, MachineState, ScaleRole, StartPolicy, TargetMode, VesselSource, type MeasureView } from '#lib/core/crema-core.js';
import { getBeanStore } from '#lib/bean/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState, NO_VESSEL, type VesselView } from '#lib/state/ui-state.svelte.js';
import type { CremaApp, UiSnapshot } from '#lib/state/index.js';
import { fakeCupApp } from '#lib/testing/fake-cup.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';

Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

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
	const ui = {
		...getCremaUiState().current,
		startPolicy: StartPolicy.AppStart,
		de1State: 'ready',
		machineStateName: MachineState.Idle,
		scaleState: 'ready',
		...patch
	} as UiSnapshot;
	const calls = { tareScale: vi.fn(async () => {}), sayTareRefused: vi.fn(), pickContainer: vi.fn(async () => {}) };
	const app = fakeCupApp({
		state: { current: ui },
		setBrewParamsSnapshot: vi.fn(),
		grinderSettingsFor: () => null,
		steamSteamingElapsedMs: () => 0,
		...calls
	}) as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app, component: BrewDashboard, props: { ui } } });
	flushSync();
	await tick();
	const text = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
	const tile = () =>
		layout.current
			? target.querySelector('.pmstat-scale')!
			: [...target.querySelectorAll('.crema-readout')].find((r) => /WEIGHT|CUP/.test(text(r.querySelector('.crema-readout-label'))))!;
	return { target, calls, text, tile };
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
