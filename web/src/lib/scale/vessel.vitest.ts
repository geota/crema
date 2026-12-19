/** The vessel on a scale (#670): the core's events folded into the snapshot, then the core's words for it. */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ContainerShape, ScaleRole, UsualScale, VesselChipTap, VesselSource, type Container, type Event } from '#lib/core/crema-core.js';
import { MachineState } from '#lib/core/index.js';
import { applyEvent, INITIAL_SNAPSHOT, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import { closeWarning, containerRows, vesselReadout } from './vessel';

beforeAll(async () => {
	await initTestWasm();
});

const container = (id: string, name: string, emptyG: number, usualScale = UsualScale.Cup): Container => ({
	id,
	name,
	emptyG,
	usualScale,
	shape: ContainerShape.Glass,
	createdAt: 1,
	updatedAt: 1
});
const GLASS = container('container:glass', 'Example glass', 350);
const MUG = container('container:mug', 'Example mug', 351);
const LIB = [GLASS, MUG];

const on = (container_id: string | undefined, source: VesselSource, others: string[] = []): Event => ({
	type: 'VesselChanged',
	content: { scale: ScaleRole.Cup, container_id, source, others }
});
const reads = (weight: number, net?: number) => ({ type: 'ScaleReading', content: { weight, net } }) as unknown as Event;
const measure = (stepG: number, vesselTotalG?: number): Event => ({
	type: 'MeasureChanged',
	content: { measure: { scale: ScaleRole.Cup, stepG, vesselTotalG, ledger: [] } }
});
const after = (...events: Event[]): UiSnapshot => events.reduce((s, e) => applyEvent(s, e), INITIAL_SNAPSHOT as UiSnapshot);
const shown = (s: UiSnapshot, lib = LIB) => vesselReadout(ScaleRole.Cup, s, lib, 'g');

describe('the vessel on a weight readout', () => {
	it('recognised: its name, and the net', () => {
		const s = after(on(GLASS.id, VesselSource.Recognised), reads(350, 0));
		expect(shown(s)).toMatchObject({ chip: 'Example glass', number: '0.0', unit: 'g net' });
		expect(vesselReadout(ScaleRole.Dose, s, LIB, 'g'), 'the other scale').toBeNull();
	});

	it('several match: the chip offers the other, and a pick ends the offer', () => {
		const many = after(on(GLASS.id, VesselSource.Recognised, [MUG.id]), reads(350.4, 0.4));
		expect(shown(many)).toMatchObject({ chip: 'Example glass · or Example mug?', chipTap: VesselChipTap.Switch });
		expect(shown(applyEvent(many, on(MUG.id, VesselSource.Picked)))?.chip).toBe('Example mug');
	});

	it('unrecognised: asks, but not with nothing saved or during a shot', () => {
		const s = after(on(undefined, VesselSource.Unrecognised), reads(412));
		expect(shown(s)).toMatchObject({ chip: 'Which container?', number: '412.0' });
		expect(shown(s, [])).toBeNull();
		expect(shown({ ...s, machineStateName: MachineState.Espresso })).toBeNull();
	});

	it('lifted and put back keeps what was in it; cleared drops it', () => {
		const full = after(on(GLASS.id, VesselSource.Recognised), reads(386, 36), measure(36, 36));
		const lifted = applyEvent(full, reads(0));
		expect(shown(lifted)).toMatchObject({ chip: 'Example glass · off the scale', number: '36.0', unit: 'g held' });
		const back = [on(GLASS.id, VesselSource.Returned), reads(386, 36)].reduce((s, e) => applyEvent(s, e), lifted);
		expect(back.vessels[ScaleRole.Cup].measure?.vesselTotalG).toBe(36);
		expect(shown(back)?.number).toBe('36.0');
		expect(shown(applyEvent(back, on(undefined, VesselSource.Cleared)))).toBeNull();
	});

	it('a container gone from the library, and a stale scale, read as the plain scale', () => {
		const s = after(on(GLASS.id, VesselSource.Recognised), reads(350, 0));
		expect(shown(s, [MUG])).toBeNull();
		expect(shown(s, [{ ...GLASS, deletedAt: 2 }])).toBeNull();
		expect(shown(applyEvent(s, { type: 'ScaleStale' } as Event))).toBeNull();
	});
});

it('the picker\'s rows fit the scale; the warning names the close one', () => {
	const cup = container('container:dose', 'Example dosing cup', 42.6, UsualScale.Dose);
	expect(containerRows([...LIB, cup], 'g', ScaleRole.Dose).map((r) => r.name)).toEqual(['Example dosing cup']);
	expect(containerRows([...LIB, cup], 'g')).toHaveLength(3);
	expect(closeWarning({ ...MUG, id: '' }, [GLASS])).toBe('Close to Example glass: Crema may mix them up');
	expect(closeWarning(cup, LIB)).toBeNull();
});
