/**
 * `#lib/scale/vessel.js` — the vessel on a scale as a weight readout shows it
 * (#670). Every word and number is the core's (`de1_app::vessel_readout`),
 * so both shells read the same; this only gathers what it draws from.
 */
import {
	ScaleRole,
	VesselSource,
	type Container,
	type ContainerRow,
	type VesselReadout,
	type VesselReadoutInput
} from '#lib/core/crema-core.js';
import { MachineState } from '#lib/core/index.js';
import { isLiveContainer } from '#lib/bean/container.js';
import type { WeightUnit } from '#lib/settings/index.js';
import { NO_VESSEL, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import { closeWarningJson, containerRowsJson, vesselReadoutJson } from '#lib/wasm/de1_wasm.js';

export { ScaleRole };
export type { ContainerRow, VesselReadout };

const wireUnit = (unit: WeightUnit): string => (unit === 'oz' ? 'ounces' : 'grams');

/** The parts of the snapshot a readout reads. */
export type VesselSnapshot = Partial<
	Pick<UiSnapshot, 'vessels' | 'scaleWeight' | 'scaleNet' | 'doseScale' | 'machineStateName'>
>;

/** A shot or hot water runs on the cup scale: no tare, and nothing is asked. */
export function cupScaleBusy(snap: VesselSnapshot): boolean {
	return snap.machineStateName === MachineState.Espresso || snap.machineStateName === MachineState.HotWater;
}

/** The vessel on `role`'s scale, or null for the plain scale readout. `quiet`: for a tile that neither tares nor asks. */
export function vesselReadout(
	role: ScaleRole,
	snap: VesselSnapshot,
	library: readonly Container[],
	unit: WeightUnit,
	quiet = false
): VesselReadout | null {
	const view = snap.vessels?.[role] ?? NO_VESSEL;
	if (view.source === null) return null;
	const live = library.filter(isLiveContainer);
	const byId = (id: string | null) => live.find((c) => c.id === id);
	const dose = role === ScaleRole.Dose;
	const input: VesselReadoutInput = {
		scale: role,
		container: byId(view.containerId),
		otherNames: view.others.flatMap((id) => byId(id)?.name ?? []),
		unrecognised: view.source === VesselSource.Unrecognised,
		anySaved: live.length > 0,
		measure: view.measure ?? undefined,
		rawG: (dose ? snap.doseScale?.weight : snap.scaleWeight) ?? undefined,
		netG: (dose ? snap.doseScale?.net : snap.scaleNet) ?? undefined,
		busy: quiet || (!dose && cupScaleBusy(snap)),
		unit: wireUnit(unit)
	};
	return JSON.parse(vesselReadoutJson(JSON.stringify(input))) as VesselReadout | null;
}

/** The live containers as rows: all of them, or those looked for on `role`'s scale. */
export function containerRows(library: readonly Container[], unit: WeightUnit, role?: ScaleRole): ContainerRow[] {
	return JSON.parse(
		containerRowsJson(JSON.stringify({ containers: library, scale: role, unit: wireUnit(unit) }))
	) as ContainerRow[];
}

/** "Close to Mug: Crema may mix them up", or null. */
export function closeWarning(container: Partial<Container>, library: readonly Container[]): string | null {
	return closeWarningJson(JSON.stringify({ container, library })) ?? null;
}
