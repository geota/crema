import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { CalTarget } from '#lib/core/index.js';
import { calibrationRowText } from '#lib/calibration/refusal.js';
import CalibrationSection from './CalibrationSection.svelte';

beforeAll(async () => {
	await initTestWasm();
});

/**
 * The temperature / pressure "Reset to factory" buttons send DE1
 * calibration command 2, which no reference app sends and Decent has not
 * documented — they stay hidden behind `SHOW_CALIBRATION_FACTORY_RESET`
 * until the command is verified. Read + Apply flows stay rendered.
 */
describe('CalibrationSection factory reset', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	function render(): HTMLElement {
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(CalibrationSection, { target, props: { app: null } });
		flushSync();
		return target;
	}

	function buttonLabels(root: HTMLElement): string[] {
		return [...root.querySelectorAll('button')].map((b) => b.textContent?.trim() ?? '');
	}

	it('keeps the flag off (the core\'s CALIBRATION_SHOW_FACTORY_RESET)', () => {
		expect(calibrationRowText(CalTarget.Temperature).showFactoryReset).toBe(false);
		expect(calibrationRowText(CalTarget.Pressure).confirmWord).toBe('pressure');
	});

	it('does not render the command-2 Reset to factory controls', () => {
		const root = render();
		const labels = buttonLabels(root);
		// Temperature, Pressure and the Machine default each keep Apply.
		expect(labels.filter((l) => l === 'Apply')).toHaveLength(3);
		// No command-2 reset; the Machine default's (an MMR write of 1.000,
		// #674: "Reset to ×1.00") is the one reset left.
		expect(labels).not.toContain('Reset to factory');
		const resets = [...root.querySelectorAll('button')].filter(
			(b) => b.textContent?.trim() === 'Reset to ×1.00'
		);
		expect(resets).toHaveLength(1);
		expect(resets[0].closest('.cal-control')?.querySelector('input[aria-label="Flow calibration multiplier"]')).not.toBeNull();
		expect(labels).toContain('Refresh');
		expect(root.textContent).not.toContain('Reset to factory restores the original');
	});
});
