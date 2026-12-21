/**
 * `#lib/mqtt/inputs.js` — what the web knows now, as the core's
 * `MqttInputs` (#828). Pure: the caller passes the snapshot and the few
 * facts the snapshot doesn't carry, so a test can build any moment.
 *
 * What the web doesn't track yet stays `null` and the state topic carries
 * `null` for it (shots today / week / month, the espresso count).
 */
import {
	MachineState,
	MqttReadiness,
	SubState,
	TtrStatus,
	type MqttCompletedShot,
	type MqttInputs,
	type MqttLastShot,
	type MqttLiveSample
} from '#lib/core/crema-core.js';
import type { UiSnapshot } from '#lib/state/ui-state.svelte.js';

/** What the snapshot leaves out. */
export interface MqttShellFacts {
	readonly nowMs: number;
	/** A firmware flash runs, or holds the link for its power cycle. */
	readonly firmwareUpdate: boolean;
	/** The active bag's name, if any. */
	readonly bean: string | null;
	/** The maintenance readout's due flags; `null` before it loads. */
	readonly descaleDue: boolean | null;
	readonly filterDue: boolean | null;
	/** The last shot this tab finished, for the state topic. */
	readonly lastShot: MqttLastShot | null;
	/** The last shot this tab finished, for the `shot` topic (once per id). */
	readonly completedShot: MqttCompletedShot | null;
	/** The tank in ml and percent, and its depth in mm. */
	readonly tank: { readonly ml: number | null; readonly pct: number | null; readonly mm: number | null };
}

/**
 * Crema's readiness, as Brew shows it (`brewReadiness`), plus what the
 * machine is making.
 */
export function mqttReadiness(connected: boolean, state: MachineState | null, substate: SubState | null): MqttReadiness {
	if (!connected) return MqttReadiness.NotConnected;
	if (state == null) return MqttReadiness.Syncing;
	switch (state) {
		case MachineState.Sleep:
			return MqttReadiness.Asleep;
		case MachineState.Espresso:
			return MqttReadiness.Brewing;
		case MachineState.Steam:
		case MachineState.SteamRinse:
			return MqttReadiness.Steaming;
		case MachineState.HotWater:
			return MqttReadiness.Water;
		case MachineState.HotWaterRinse:
			return MqttReadiness.Flushing;
		default:
			return substate === SubState.Heating ? MqttReadiness.Heating : MqttReadiness.Ready;
	}
}

function finite(v: number | null | undefined): number | null {
	return v != null && Number.isFinite(v) ? v : null;
}

/** The live numbers while something is being made, for the opt-in `live` topic. */
function liveSample(s: UiSnapshot, making: boolean): MqttLiveSample | undefined {
	const t = s.latestTelemetry;
	if (!making || t == null) return undefined;
	return {
		t: Math.max(0, s.shotElapsed),
		pressure: finite(t.pressure) ?? undefined,
		flow: finite(t.flow) ?? undefined,
		weight: finite(s.scaleWeight) ?? undefined,
		groupC: finite(t.temp) ?? undefined
	};
}

/** `MqttInputs` for this moment. */
export function mqttInputs(s: UiSnapshot, f: MqttShellFacts): MqttInputs {
	const connected = s.de1State === 'ready';
	const state = connected ? s.machineStateName : null;
	const substate = connected ? s.machineSubstate : null;
	const readiness = mqttReadiness(connected, state, substate);
	const making =
		readiness === MqttReadiness.Brewing ||
		readiness === MqttReadiness.Steaming ||
		readiness === MqttReadiness.Water ||
		readiness === MqttReadiness.Flushing;
	const ttr = s.timeToReady;
	const heating = ttr != null && ttr.status !== TtrStatus.Inactive;
	const t = connected ? s.latestTelemetry : null;
	return {
		nowMs: Math.max(0, Math.floor(f.nowMs)),
		connected,
		state: state ?? undefined,
		substate: substate ?? undefined,
		readiness,
		firmwareUpdate: f.firmwareUpdate,
		groupC: finite(t?.temp) ?? undefined,
		steamC: finite(t?.steamTemp) ?? undefined,
		tankMl: connected ? (finite(f.tank.ml) ?? undefined) : undefined,
		tankPct: connected ? (finite(f.tank.pct) ?? undefined) : undefined,
		tankMm: connected ? (finite(f.tank.mm) ?? undefined) : undefined,
		readyInS: connected && heating ? (finite(ttr?.secs) ?? undefined) : undefined,
		profile: s.activeProfileName ?? undefined,
		bean: f.bean ?? undefined,
		scaleConnected: s.scaleState === 'ready',
		lastShot: f.lastShot ?? undefined,
		descaleDue: f.descaleDue ?? undefined,
		filterDue: f.filterDue ?? undefined,
		machineError: connected ? (s.machineError ?? undefined) : undefined,
		completedShot: f.completedShot ?? undefined,
		live: liveSample(s, connected && making)
	};
}
