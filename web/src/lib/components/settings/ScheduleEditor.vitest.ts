/**
 * #678: on a Bengle, the schedule editor says how many wake times its
 * firmware can't hold (the core's `firmware_wake_window_plan`); a classic
 * DE1 has no limit and shows nothing.
 */
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { MachineSchedule } from '#lib/core/crema-core.js';
import ScheduleEditor from './ScheduleEditor.svelte';

beforeAll(async () => {
	await initTestWasm();
});

/** 5 daily wakes (35 entries) on top of nothing: 3 past the 32. */
const busy: MachineSchedule = {
	enabled: true,
	wakes: [6, 8, 10, 12, 14].map((hour) => ({ hour, minute: 0, days: [], enabled: true, keepAwakeMin: 60 })),
	sleeps: []
};

describe('ScheduleEditor dropped wake times (#678)', () => {
	let component: ReturnType<typeof mount> | null = null;
	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	function render(isBengle: boolean): HTMLElement {
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(ScheduleEditor, { target, props: { schedule: busy, isBengle, onChange: () => {} } });
		flushSync();
		return target;
	}

	it('names the wake times a Bengle cannot hold', () => {
		expect(render(true).textContent).toContain("Your Bengle can hold 32 wake times. The last 3 won't wake it.");
	});

	it('says nothing on a classic DE1', () => {
		expect(render(false).textContent).not.toContain('can hold');
	});
});
