/**
 * "Start from this shot" (#610): Brew's apply step carries out the core's
 * plan and never writes a global setting. Every plan in the shared vector
 * file (core/de1-domain/tests/fixtures/conformance/dial_in_from_shot.json)
 * goes through the apply step here, with the real settings store watched.
 */
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { DialInContext, DialInPlan, DialInShot } from '#lib/core/crema-core.js';
import { getSettingsStore } from '#lib/settings/index.js';
import type { AnyShot } from '#lib/history/index.js';
import { applyDialInPlan, dialInContext, dialInPlan, dialInShot, type DialInSteps } from './dial-in-plan';

interface Vector {
	name: string;
	input: { shot: DialInShot; live: DialInContext };
	expected: DialInPlan;
}
const VECTORS = (
	JSON.parse(
		readFileSync(
			resolve(process.cwd(), '../core/de1-domain/tests/fixtures/conformance/dial_in_from_shot.json'),
			'utf8'
		)
	) as { cases: Vector[] }
).cases;

/** Steps that record what they were asked to do, in order. */
function recorder(): { calls: string[]; steps: DialInSteps } {
	const calls: string[] = [];
	return {
		calls,
		steps: {
			activateBean: async (id) => void calls.push(`bean ${id}`),
			activateGrinder: (id) => void calls.push(`grinder ${id}`),
			loadProfile: (id) => void calls.push(`profile ${id}`),
			settle: async () => void calls.push('settle'),
			setGrind: (g) => void calls.push(`grind ${g}`),
			setOverride: (k, v) => void calls.push(`${k} ${v}`),
			notify: (m, warn) => void calls.push(`${warn ? 'info' : 'success'} ${m}`)
		}
	};
}

describe('applyDialInPlan over the shared vectors', () => {
	it.each(VECTORS.map((v) => [v.name, v] as const))('%s: applies the plan, no global setting changes', async (_, v) => {
		const settings = getSettingsStore();
		const snapshot = (): unknown => JSON.parse(JSON.stringify(settings.current));
		const before = snapshot();
		const plan = dialInPlan(v.input.shot, v.input.live);
		expect(plan).toEqual(v.expected);

		const { calls, steps } = recorder();
		await applyDialInPlan(plan, steps);

		const want: string[] = [];
		if (plan.apply) {
			if (plan.beanId) want.push(`bean ${plan.beanId}`);
			if (plan.grinderId) want.push(`grinder ${plan.grinderId}`);
			if (plan.profileId) want.push(`profile ${plan.profileId}`);
			want.push('settle');
			if (plan.grind) want.push(`grind ${plan.grind}`);
			for (const k of ['dose', 'yield', 'brewTemp', 'preinf'] as const) {
				if (plan.overrides[k] != null) want.push(`${k} ${plan.overrides[k]}`);
			}
		}
		want.push(`${!plan.apply || plan.notices.length ? 'info' : 'success'} ${plan.message}`);
		expect(calls).toEqual(want);
		expect(snapshot(), 'no global setting changed').toEqual(before);
	});
});

describe('the plan inputs', () => {
	it('reads the shot fields the plan needs, the grind as the shot shows it', () => {
		const shot = {
			completedAt: 0,
			profileName: 'Blooming',
			profileId: 'p:1',
			grinderId: 'g:1',
			bean: { beanId: 'bean:1', grinderSetting: '12' },
			metadata: { dose: 18 },
			yieldTarget: 36,
			brewTempTarget: 93,
			preinfuseTarget: 0,
			stopOnWeight: false,
			autoTare: true
		} as unknown as AnyShot;
		expect(dialInShot(shot, 'Dec 2')).toEqual({
			dateLabel: 'Dec 2',
			beanId: 'bean:1',
			grinderId: 'g:1',
			profileId: 'p:1',
			profileName: 'Blooming',
			grind: '12',
			dose: 18,
			yieldTarget: 36,
			brewTemp: 93,
			preinf: 0,
			stopOnWeight: false,
			autoTare: true
		});
	});

	it('counts an archived or deleted grinder as gone', () => {
		const ctx = dialInContext({
			beans: [{ id: 'b', archivedAt: 5 }],
			grinders: [
				{ id: 'g1' },
				{ id: 'g2', archivedAt: 1 },
				{ id: 'g3', deletedAt: 2 }
			],
			profiles: [{ id: 'p', name: 'P' }],
			activeBeanId: null,
			activeGrinderId: 'g1',
			stopOnWeight: true,
			autoTare: false,
			lock: { shotRunning: false, guidedBrewRunning: false }
		});
		expect(ctx.beans).toEqual([{ id: 'b', archived: true }]);
		expect(ctx.grinders.map((g) => g.archived)).toEqual([false, true, true]);
		expect(ctx.activeBeanId).toBeUndefined();
	});
});
