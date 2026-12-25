/**
 * A finished shot reaches MQTT's `shot` topic with what the shot itself
 * recorded (#827): its own profile and bag, its own end, why it stopped.
 */
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getActiveShotStore } from '#lib/state/active-shot.svelte.js';
import type { MqttCompletedShot } from '#lib/core/crema-core.js';

vi.mock('#lib/bean/bag-empty-prompt.js', () => ({ promptBagEmpty: () => {} }));

const { commitShotCompletion } = await import('./shot-persistence');
type Args = Parameters<typeof commitShotCompletion>;

beforeAll(async () => {
	await initTestWasm();
});

function complete(source: 'live' | 'replay', disposition: string): MqttCompletedShot[] {
	const told: MqttCompletedShot[] = [];
	getActiveShotStore().set({ bean: null, profileName: 'Picked since', dose: 18, brewParams: null, grinderModel: null, source });
	const event = { type: 'ShotCompleted', content: { duration: 28_400, final_weight: 36.2, disposition } };
	const context = {
		snapshot: { activeProfileName: 'Picked since' },
		shotStartedAtMs: null,
		lastNotificationAtMs: null,
		sliceJsonl: async () => '',
		fireWebhook: () => {},
		mqttShot: (s: MqttCompletedShot) => told.push(s),
		takeStoredShot: () => ({
			formatVersion: 3,
			id: 'shot:example',
			completedAt: 1_700_000_000_000,
			profileName: 'Example profile',
			bean: { name: 'Example bag' },
			stopReason: 'Weight',
			stopEstimated: true,
			metadata: { dose: 18 },
			record: { duration: 28_400, samples: [{ elapsed: 0 }] }
		}),
		runtime: null
	};
	commitShotCompletion(event as unknown as Args[0], context as unknown as Args[1]);
	return told;
}

describe("the finished shot for MQTT's shot topic", () => {
	it.each(['Record', 'DiscardAborted'])('is the recorded one: %s', (disposition) => {
		expect(complete('live', disposition)).toEqual([
			{
				id: 'shot:example',
				effects: { disposition, recordedHere: true, replay: false },
				completedAtMs: 1_700_000_000_000,
				profile: 'Example profile',
				bean: 'Example bag',
				doseG: 18,
				yieldG: 36.2,
				durationS: 28.4,
				stopReason: 'Weight',
				stopEstimated: true,
				stopByScaleButton: false
			}
		]);
	});

	it('is none for a replay or a cleaning run', () => {
		expect(complete('replay', 'Record')).toEqual([]);
		expect(complete('live', 'SkipCleaning')).toEqual([]);
	});
});
