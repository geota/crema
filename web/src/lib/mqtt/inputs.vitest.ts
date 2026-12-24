/**
 * `#lib/mqtt/inputs.vitest` — the snapshot as the core's `MqttInputs` (#828):
 * readiness with what is being made, nothing machine-side once the DE1 is
 * gone, and the live numbers only while something is made.
 */
import { describe, expect, it } from 'vitest';
import { MachineState, MqttReadiness, SubState, TtrStatus, type TimeToReadyView } from '#lib/core/crema-core.js';
import { INITIAL_SNAPSHOT, type TelemetrySample, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import { mqttInputs, mqttReadiness, type MqttShellFacts } from './inputs.ts';

const FACTS: MqttShellFacts = {
	nowMs: 5_000,
	firmwareUpdate: false,
	bean: 'House blend',
	descaleDue: false,
	filterDue: true,
	lastShot: null,
	completedShot: null,
	tank: { ml: 1200, pct: 60, mm: 25 }
};

const TELEMETRY = { elapsed: 12, pressure: 9, flow: 2, temp: 93, mixTemp: 92, steamTemp: 150, weight: 20, resistance: null } as TelemetrySample;

function snap(over: Partial<UiSnapshot>): UiSnapshot {
	return { ...INITIAL_SNAPSHOT, ...over };
}

describe('mqttReadiness', () => {
	it('is Brew\'s readiness, plus what is being made', () => {
		expect(mqttReadiness(false, MachineState.Idle, null)).toBe(MqttReadiness.NotConnected);
		expect(mqttReadiness(true, null, null)).toBe(MqttReadiness.Syncing);
		expect(mqttReadiness(true, MachineState.Sleep, null)).toBe(MqttReadiness.Asleep);
		expect(mqttReadiness(true, MachineState.Idle, SubState.Heating)).toBe(MqttReadiness.Heating);
		expect(mqttReadiness(true, MachineState.Idle, SubState.Ready)).toBe(MqttReadiness.Ready);
		expect(mqttReadiness(true, MachineState.Espresso, SubState.Pouring)).toBe(MqttReadiness.Brewing);
		expect(mqttReadiness(true, MachineState.Steam, null)).toBe(MqttReadiness.Steaming);
		expect(mqttReadiness(true, MachineState.HotWater, null)).toBe(MqttReadiness.Water);
		expect(mqttReadiness(true, MachineState.HotWaterRinse, null)).toBe(MqttReadiness.Flushing);
	});
});

describe('mqttInputs', () => {
	it('carries the machine while the DE1 is connected', () => {
		const ttr = { status: TtrStatus.Estimating, secs: 240, priorRows: 0 } as TimeToReadyView;
		const i = mqttInputs(
			snap({ de1State: 'ready', machineStateName: MachineState.Idle, machineSubstate: SubState.Heating, latestTelemetry: TELEMETRY, timeToReady: ttr, activeProfileName: 'Blooming', scaleState: 'ready' }),
			FACTS
		);
		expect(i).toMatchObject({
			nowMs: 5_000,
			connected: true,
			state: MachineState.Idle,
			readiness: MqttReadiness.Heating,
			groupC: 93,
			steamC: 150,
			tankMl: 1200,
			readyInS: 240,
			profile: 'Blooming',
			bean: 'House blend',
			scaleConnected: true,
			filterDue: true,
			descaleDue: false
		});
		// Nothing is being made: no live numbers.
		expect(i.live).toBeUndefined();
	});

	it('keeps nothing machine-side once the DE1 is gone', () => {
		const i = mqttInputs(
			snap({ de1State: 'idle', machineStateName: MachineState.Idle, latestTelemetry: TELEMETRY, machineError: 'ErrorNoAc' }),
			FACTS
		);
		expect(i.connected).toBe(false);
		expect(i.readiness).toBe(MqttReadiness.NotConnected);
		expect(i.state).toBeUndefined();
		expect(i.groupC).toBeUndefined();
		expect(i.tankMl).toBeUndefined();
		expect(i.machineError).toBeUndefined();
	});

	it('sends the live numbers while a shot pours', () => {
		const i = mqttInputs(
			snap({ de1State: 'ready', machineStateName: MachineState.Espresso, latestTelemetry: TELEMETRY, shotElapsed: 12, scaleWeight: 20 }),
			FACTS
		);
		expect(i.readiness).toBe(MqttReadiness.Brewing);
		expect(i.live).toEqual({ t: 12, pressure: 9, flow: 2, weight: 20, groupC: 93 });
	});
});
