/**
 * What ended each step of a stored shot, in the core's words: the Steps card,
 * and the graph's step lines behind the legend's Steps, off by default.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { StoredShot } from '#lib/history/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import ShotDetail from './ShotDetail.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';

const { phoneLayout } = vi.hoisted(() => ({ phoneLayout: { current: false } }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout }));
Element.prototype.animate = vi.fn(
	() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation
);

const step = (name: string, seconds: number, exit: object | null = null) => ({
	name,
	pump: 'pressure',
	target: 6,
	temperature_c: 92,
	temp_sensor: 'coffee',
	transition: 'fast',
	duration_seconds: seconds,
	exit,
	volume_limit_ml: 0,
	limiter: null
});

/** Fill to 4 bar, soak for 3 s, then hold: stopped at 36 g. */
const shot = (over: Partial<StoredShot> = {}, frameOf = (s: number) => (s < 6 ? 0 : s < 9 ? 1 : 2)) =>
	({
		formatVersion: 3,
		id: 'shot:steps',
		completedAt: 1_790_000_000_000,
		profileName: 'Example profile',
		profile: {
			id: 'profile:steps',
			title: 'Example profile',
			notes: '',
			steps: [
				step('Fill', 10, { metric: 'pressure', compare: 'over', threshold: 4 }),
				step('Soak', 3),
				step('Hold', 30)
			],
			preinfuse_step_count: 2,
			minimum_pressure: 0,
			maximum_flow: 0,
			max_total_volume_ml: 0
		},
		stopReason: 'Weight',
		stopTargetG: 36,
		stepSkips: [],
		metadata: { notes: '', rating: 0 },
		record: {
			duration: 24_000,
			samples: Array.from({ length: 97 }, (_, i) => {
				const s = i / 4;
				return {
					elapsed: s * 1000,
					sample: {
						sampleTime: 0,
						groupPressure: s < 6 ? s * 0.68 : s < 9 ? 4.1 - (s - 6) * 0.3 : 9,
						groupFlow: 2,
						headTemp: 92,
						mixTemp: 92,
						setMixTemp: 0,
						setHeadTemp: 0,
						setGroupPressure: 0,
						setGroupFlow: 0,
						frameNumber: frameOf(s),
						steamTemp: 0
					}
				};
			})
		},
		bean: null,
		tags: [],
		...over
	}) as unknown as StoredShot;

describe('steps in shot detail', () => {
	let host: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (host) unmount(host);
		host = null;
		document.body.innerHTML = '';
		getSettingsStore().set('showSteps', false);
	});

	function show(s: StoredShot) {
		host = mount(WithAppContext, {
			target: document.body,
			props: { app: null, component: ShotDetail, props: { shot: s } }
		});
		flushSync();
	}
	const card = () => document.querySelector('[data-testid="steps-card"]');
	const texts = (cls: string) =>
		[...(card()?.querySelectorAll(cls) ?? [])].map((e) => e.textContent?.trim());

	it.each([false, true])('says what ended each step (phone: %s)', async (phone) => {
		phoneLayout.current = phone;
		show(shot());
		await vi.waitFor(() => expect(card()).not.toBeNull());
		expect(texts('.hi-step-name')).toEqual(['Fill', 'Soak', 'Hold']);
		expect(texts('.hi-step-time')).toEqual(['6 s', '3 s', '15 s']);
		expect(texts('.hi-step-why')).toEqual(['Reached 4 bar', 'Time was up', 'Stopped at 36 g']);
	});

	it.each([false, true])('the legend turns the step lines on and off (phone: %s)', async (phone) => {
		phoneLayout.current = phone;
		show(shot());
		const button = () => document.querySelector<HTMLButtonElement>('.hi-leg-steps');
		await vi.waitFor(() => expect(button()).not.toBeNull());
		expect(button()?.getAttribute('aria-pressed')).toBe('false');
		button()?.click();
		flushSync();
		expect(button()?.getAttribute('aria-pressed')).toBe('true');
		expect(getSettingsStore().current.showSteps).toBe(true);
		button()?.click();
		flushSync();
		expect(getSettingsStore().current.showSteps).toBe(false);
	});

	it('shows neither when every sample is on the first step', async () => {
		phoneLayout.current = false;
		show(shot({ id: 'shot:untold' }, () => 0));
		// The quality read is asked after the steps, so they have answered by then.
		await new Promise((r) => setTimeout(r, 50));
		flushSync();
		expect(card()).toBeNull();
		expect(document.querySelector('.hi-leg-steps')).toBeNull();
	});
});
