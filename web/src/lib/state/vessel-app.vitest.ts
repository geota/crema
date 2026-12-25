/**
 * Containers through the real app and the real core (#670): the stored library
 * reaches the core, a vessel set on the scale is recognised, a tap to tare
 * sends the scale's own tare and keeps the vessel, and what ends it clears it.
 */
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { flushSync } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { CremaCore } from '#lib/core/index.js';
import { DoseFollowStatus, ScaleRole, UsualScale, WeightChipShows } from '#lib/core/crema-core.js';
import { weightChipDisplay } from '#lib/brew/dose-brew.js';
import { ContainerShape } from '#lib/bean/container.js';
import { getBeanStore } from '#lib/bean/index.js';
import { vesselReadout } from '#lib/scale/vessel.js';
import { getCremaUiState, INITIAL_SNAPSHOT } from './ui-state.svelte';
import type { CremaApp } from './app.svelte';

interface Internals {
	applyCoreOutput(output: unknown): void;
	scale: { callbacks: { onState(s: string): void } };
}

const library = getBeanStore();
let core: CremaCore;
let app: CremaApp;
let internals: Internals;
let writes: number[][];
let clock = 0;

/** A Bookoo weight frame for `g` grams. */
function bookoo(g: number): Uint8Array {
	const c = Math.round(Math.abs(g) * 100);
	const p = new Uint8Array(20);
	p.set([3, 0x0b, 0, 0, 0, 0, g < 0 ? 0x2d : 0x2b, (c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff]);
	p[19] = p.slice(0, 19).reduce((a, b) => a ^ b, 0);
	return p;
}

/** `g` on the cup scale for 1.5 s at 10 Hz. */
async function hold(g: number): Promise<void> {
	for (let i = 0; i < 15; i++) {
		clock += 100;
		internals.applyCoreOutput(await core.onNotification('ScaleWeight', bookoo(g), clock));
	}
}
const shown = () => vesselReadout(ScaleRole.Cup, app.state.current, library.allContainers, 'g');
/** The library's effect ran and the core took it. */
async function settled(): Promise<void> {
	flushSync();
	await new Promise((r) => setTimeout(r, 0));
}

beforeAll(async () => {
	await initTestWasm();
	core = await (await import('#lib/core/index.js')).loadCore();
});

beforeEach(async () => {
	localStorage.clear();
	library.clearAll();
	getCremaUiState().current = INITIAL_SNAPSHOT;
	await core.reset();
	const { ScaleManager } = await import('#lib/ble/index.js');
	writes = [];
	vi.spyOn(ScaleManager.prototype, 'writeScale').mockImplementation(async (data: Uint8Array) => {
		writes.push([...data]);
	});
	library.addContainer({ name: 'Example glass', emptyG: 350, shape: ContainerShape.Glass });
	app = new (await import('./app.svelte')).CremaApp(core, null);
	internals = app as unknown as Internals;
	await settled();
	await core.connectScale('BOOKOO_SC', []);
	internals.scale.callbacks.onState('ready');
});
afterEach(async () => {
	app.dispose();
	await core.disconnectScale();
	vi.restoreAllMocks();
});

it('recognises the vessel, and a tap to tare keeps it and carries what is in it', async () => {
	await hold(0);
	// The scale's own settings queries went out on connect.
	writes.length = 0;
	await hold(350);
	expect(shown()).toMatchObject({ chip: 'Example glass', number: '0.0', line: 'gross 350.0 g · tap to tare' });
	expect(writes, 'a container never tares').toEqual([]);
	await hold(350);
	expect(app.steadyWeightG(ScaleRole.Cup)).toBeCloseTo(350, 1);

	await hold(452);
	await app.tareScale();
	const direct = (await core.tareScale()).commands;
	expect(writes, 'the scale\'s own tare, unchanged').toEqual(
		direct.map((c) => [...(c as unknown as { content: { data: number[] } }).content.data])
	);
	await hold(0);
	expect(shown()).toMatchObject({ chip: 'Example glass', number: '0.0', line: 'Tared · 102 g in Example glass' });

	// Lifted, then put back: the same vessel with the same contents.
	await hold(-452);
	expect(shown()?.chip).toBe('Example glass · off the scale');
	await hold(0);
	expect(shown()?.line).toBe('Tared · 102 g in Example glass');
});

it('a container added later is recognised; deleting it clears it', async () => {
	const out = library.addContainer({ name: 'Example jug', emptyG: 226, shape: ContainerShape.Jug });
	await settled();
	await hold(0);
	await hold(226);
	expect(shown()?.chip).toBe('Example jug');
	if (out.kind === 'saved') library.deleteContainer(out.details.id);
	await settled();
	expect(app.state.current.vessels[ScaleRole.Cup].containerId).toBeNull();
	expect(shown()).toBeNull();
});

it('a pick by hand, and no container', async () => {
	await hold(0);
	await hold(500);
	expect(shown()?.chip).toBe('Which container?');
	await app.pickContainer(ScaleRole.Cup, library.containers[0].id);
	await hold(500);
	expect(shown()).toMatchObject({ chip: 'Example glass', number: '150.0' });
	await app.pickContainer(ScaleRole.Cup, null);
	expect(shown()).toBeNull();
});

it('a link that drops keeps the vessel for when it is back; a disconnect drops it', async () => {
	await hold(0);
	await hold(350);
	internals.scale.callbacks.onState('reconnecting');
	internals.scale.callbacks.onState('ready');
	await hold(360);
	expect(shown()).toMatchObject({ chip: 'Example glass', number: '10.0' });
	await core.disconnectScale();
	internals.scale.callbacks.onState('disconnected');
	expect(app.state.current.vessels[ScaleRole.Cup].containerId).toBeNull();
	expect(shown()).toBeNull();
});

it('a second container on the scale: each reads its own, and the first is itself when it is back', async () => {
	library.addContainer({ name: 'Example jug', emptyG: 226, shape: ContainerShape.Jug });
	await settled();
	await hold(0);
	await hold(350);
	await hold(386);
	await app.tareScale();
	await hold(0);
	// The glass comes off and the jug goes on, over the glass's tare.
	await hold(-386);
	await hold(226 - 386);
	expect(shown()).toMatchObject({ chip: 'Example jug', number: '0.0', line: 'gross 226.0 g · tap to tare' });
	await hold(326 - 386);
	expect(shown()).toMatchObject({ chip: 'Example jug', number: '100.0' });
	await hold(-386);
	await hold(0);
	expect(shown()).toMatchObject({ chip: 'Example glass', number: '0.0', line: 'Tared · 36 g in Example glass' });
	await hold(60);
	expect(shown()).toMatchObject({ number: '60.0', line: '96 g in Example glass' });
});

it('Brew\'s dose tile follows the live weight less the cup, in every status that shows it', async () => {
	library.addContainer({ name: 'Example dosing cup', emptyG: 42.6, shape: ContainerShape.DoseCup, usualScale: UsualScale.Dose });
	await settled();
	await core.connectDoseScale('BOOKOO_SC', []);
	const feed = async (...readings: number[]) => {
		for (const g of readings) {
			clock += 200;
			internals.applyCoreOutput(await core.onNotification('DoseScaleWeight', bookoo(g), clock));
		}
	};
	const still = (g: number) => feed(...Array.from({ length: 10 }, () => g));
	const tile = () => {
		const { follow } = app.state.current.doseScale;
		const { doseG, weighed } = weightChipDisplay(WeightChipShows.Dose, { follow, doseName: 'Example scale', ratio: null });
		return { status: follow?.status, doseG: doseG == null ? null : Math.round(doseG * 10) / 10, weighed };
	};
	await still(0);
	await still(42.6);
	expect(tile()).toEqual({ status: DoseFollowStatus.Waiting, doseG: 0, weighed: false });
	await feed(45.6);
	expect(tile()).toEqual({ status: DoseFollowStatus.Waiting, doseG: 3, weighed: false });
	await feed(54.6, 56.6, 58.6);
	expect(tile()).toEqual({ status: DoseFollowStatus.Weighing, doseG: 16, weighed: false });
	await still(60.6);
	expect(tile()).toEqual({ status: DoseFollowStatus.Captured, doseG: 18, weighed: true });
	// The cup off: the dose as it was weighed, not what the scale reads now.
	await still(0);
	expect(tile()).toEqual({ status: DoseFollowStatus.Captured, doseG: 18, weighed: true });
	await still(60.6);
	await app.setDoseFollowPaused(true);
	await feed(62.6);
	expect(tile()).toEqual({ status: DoseFollowStatus.Paused, doseG: 20, weighed: false });
	// The cup off: the scale's own number, as the core reads it.
	await still(0);
	expect(tile()).toEqual({ status: DoseFollowStatus.Paused, doseG: 0, weighed: false });
	await core.disconnectDoseScale();
});
