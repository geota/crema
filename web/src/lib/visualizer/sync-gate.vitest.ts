/**
 * Whether Crema may write to the Visualizer account (#628): the core's
 * `can_push_shots` and `can_delete_remote`, read by History's upload and
 * "Delete on Visualizer too". Every vector in the shared files
 * (core/de1-domain/tests/fixtures/conformance/can_*.json) goes through the
 * adapter History calls, from the persisted config's shape.
 */
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { RemoteDeleteInput, ShotPushInput } from '#lib/core/crema-core.js';
import {
	DEFAULT_SYNC_CONFIG,
	canDeleteRemote,
	canPushShots,
	directionPulls,
	directionPushes,
	uploadsHeld,
	type SyncDirection,
	type VisualizerSyncConfig
} from './sync-config';

function vectors<I>(fn: string): { name: string; input: I; expected: boolean }[] {
	return JSON.parse(
		readFileSync(resolve(process.cwd(), `../core/de1-domain/tests/fixtures/conformance/${fn}.json`), 'utf8')
	).cases;
}

/** The persisted config a push input describes. */
function configFor(push: ShotPushInput): VisualizerSyncConfig {
	return {
		...DEFAULT_SYNC_CONFIG,
		direction: { ...DEFAULT_SYNC_CONFIG.direction, shots: push.shotsDirection as SyncDirection },
		accountUnconfirmed: push.hold.accountUnconfirmed,
		accountChangeAsk: push.hold.accountChangeAsk
	};
}

describe('the Visualizer gates', () => {
	it('canPushShots answers every vector as the core does', () => {
		const cases = vectors<ShotPushInput>('can_push_shots');
		expect(cases.length).toBeGreaterThan(0);
		for (const v of cases) expect(canPushShots(v.input.signedIn, configFor(v.input)), v.name).toBe(v.expected);
	});

	it('canDeleteRemote answers every vector as the core does', () => {
		const cases = vectors<RemoteDeleteInput>('can_delete_remote');
		expect(cases.length).toBeGreaterThan(0);
		for (const v of cases) {
			const shot = { hasRemoteId: v.input.hasRemoteId, uploadPending: v.input.uploadPending };
			expect(canDeleteRemote(v.input.push.signedIn, shot, configFor(v.input.push)), v.name).toBe(v.expected);
		}
	});

	it('the direction and hold helpers are the core’s', () => {
		expect(['off', 'backup', 'pull', 'two-way'].map((d) => directionPushes(d as SyncDirection))).toEqual([
			false,
			true,
			false,
			true
		]);
		expect(['off', 'backup', 'pull', 'two-way'].map((d) => directionPulls(d as SyncDirection))).toEqual([
			false,
			false,
			true,
			true
		]);
		expect(uploadsHeld({ ...DEFAULT_SYNC_CONFIG, accountUnconfirmed: false, accountChangeAsk: false })).toBe(false);
		expect(uploadsHeld({ ...DEFAULT_SYNC_CONFIG, accountChangeAsk: true })).toBe(true);
		expect(uploadsHeld({ ...DEFAULT_SYNC_CONFIG, accountUnconfirmed: true })).toBe(true);
	});
});
