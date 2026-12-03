/**
 * Every explicit profile load asks the core first (#650): refused with the
 * pick lock's note while a shot or a guided brew runs, as Brew's picker is.
 * What runs is read from the app's state, not passed in.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { getGuidedBrewStore } from './session.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { currentPickLockInput, loadProfile, SaveOrigin, saveLoadPlan, savedMessage } from './load-verdict';

const profiles = getProfileStore();
let before: string;
let other: string;

beforeEach(async () => {
	await profiles.ensureLoaded();
	[before, other] = profiles.all.filter((p) => p.source === 'builtin').map((p) => p.id);
	profiles.setActive(before);
});

afterEach(() => {
	getCremaUiState().patch({ shotInProgress: false });
	getGuidedBrewStore().phase = 'idle';
	for (const t of getToasts()) dismissToast(t.id);
});

describe('loadProfile', () => {
	it('loads with nothing running', () => {
		expect(currentPickLockInput()).toEqual({ shotRunning: false, guidedBrewRunning: false });
		expect(loadProfile(other)).toBe(true);
		expect(profiles.activeId).toBe(other);
		expect(getToasts()).toEqual([]);
	});

	it('is refused mid-shot with the lock\'s note, and nothing changes', () => {
		getCremaUiState().patch({ shotInProgress: true });
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
		expect(getToasts().map((t) => t.message)).toEqual(['Finish the current shot first']);
	});

	it.each(['armed', 'running', 'paused'] as const)('is refused during a guided brew (%s)', (phase) => {
		getGuidedBrewStore().phase = phase;
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
		expect(getToasts().map((t) => t.message)).toEqual(['Finish the current brew first']);
	});

	it('loads again once a finished brew is done', () => {
		getGuidedBrewStore().phase = 'done';
		expect(loadProfile(other)).toBe(true);
	});
});

describe('saveLoadPlan', () => {
	it('reads the core: a library save offers Load now, a Brew save mid-shot names the lock', () => {
		const idle = { shotRunning: false, guidedBrewRunning: false };
		const shot = { shotRunning: true, guidedBrewRunning: false };
		expect(saveLoadPlan(SaveOrigin.Library, idle)).toEqual({ load: false, offerLoadNow: true, note: null });
		expect(saveLoadPlan(SaveOrigin.Brew, idle)).toEqual({ load: true, offerLoadNow: false, note: null });
		const held = saveLoadPlan(SaveOrigin.Brew, shot);
		expect(held).toEqual({ load: false, offerLoadNow: true, note: 'Finish the current shot first' });
		expect(savedMessage('X', held)).toBe('Saved “X” · Finish the current shot first');
		expect(saveLoadPlan(SaveOrigin.Import, shot)).toEqual({ load: false, offerLoadNow: false, note: null });
	});
});

describe('the lock facts', () => {
	it('a shot starting holds the pick, as on Android (shotInProgress || shotStarting)', () => {
		getCremaUiState().patch({ shotStarting: true });
		expect(currentPickLockInput()).toEqual({ shotRunning: true, guidedBrewRunning: false });
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
		getCremaUiState().patch({ shotStarting: false });
	});
});
