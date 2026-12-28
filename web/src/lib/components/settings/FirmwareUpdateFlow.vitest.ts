/**
 * `FirmwareUpdateFlow` — the picker: what it says about each build before one
 * is chosen. 1359 is on its own channel, marked as a pre-release.
 */

import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { offeredFirmware } from '#lib/firmware/source.js';
import type { FirmwareUpdateController } from '#lib/firmware/firmware-update.svelte.js';
import FirmwareUpdateFlow from './FirmwareUpdateFlow.svelte';

beforeAll(initTestWasm);

let component: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (component) void unmount(component);
	component = null;
	document.body.innerHTML = '';
});

/** Each choice's title and its line about the installed build. */
function choices(installedBuild: number | null): Map<string, string> {
	const flow = { step: 'choose', artifacts: offeredFirmware(), selectedId: null, selected: null, status: null };
	if (component) void unmount(component);
	component = mount(FirmwareUpdateFlow, {
		target: document.body,
		props: { flow: flow as unknown as FirmwareUpdateController, installedBuild }
	});
	flushSync();
	return new Map(
		[...document.querySelectorAll('.fu-choice')].map((c) => [
			c.querySelector('.fu-choice-title')?.textContent ?? '',
			c.querySelector('.fu-choice-rel')?.textContent ?? ''
		])
	);
}

describe('the firmware picker', () => {
	it('says how 1359 relates to the installed build, like any other', () => {
		const line = (installed: number) => choices(installed).get('Build 1359 · Nightly (Decenza)');
		for (const installed of [1238, 1333, 1352, 1358]) expect(line(installed), `${installed}`).toBe('Newer than installed');
		expect(line(1359)).toBe('Reinstalls the installed build');
		expect(line(1363)).toBe('Replaces the withdrawn installed build');
		expect(line(1400)).toContain('downgrade');
	});

	it('still says how the others relate, and the way back from 1359', () => {
		expect(choices(1333).get('Build 1358 · Nightly (early access)')).toBe('Newer than installed');
		const from1359 = choices(1359);
		expect(from1359.get('Build 1358 · Nightly (early access)')).toContain('downgrade');
		expect(from1359.get('Build 1333 · Stable')).toContain('downgrade');
	});

	it('has nothing to download until a build is picked', () => {
		choices(1359);
		const button = [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Download and verify');
		expect(button?.disabled).toBe(true);
		expect(document.querySelectorAll('input:checked')).toHaveLength(0);
	});

	it('says what 1359 is and where it comes from before it is chosen', () => {
		choices(1358);
		const text = document.body.textContent ?? '';
		for (const words of ['Pre-release.', 'start hot water within 5 seconds after a shot', 'early build Decent made for the Decenza app', "isn't on Decent's channels", "downloads it from Decenza's GitHub"]) {
			expect(text).toContain(words);
		}
	});
});
