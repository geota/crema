/**
 * `FirmwareUpdateFlow` — the picker: what it says about each build before one
 * is chosen. 1359 is listed as Decenza's and never shown as an update.
 */

import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { pinnedFirmware } from '#lib/firmware/source.js';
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
	const flow = { step: 'choose', artifacts: pinnedFirmware(), selectedId: null, selected: null, status: null };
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
	it('never shows 1359 as an update, on any installed build', () => {
		for (const installed of [null, 1238, 1333, 1337, 1341, 1342, 1346, 1352, 1356, 1358, 1363]) {
			expect(choices(installed).get('Build 1359 · Decenza build'), `${installed}`).toBe('');
		}
		expect(choices(1359).get('Build 1359 · Decenza build')).toBe('Reinstalls the installed build');
		expect(choices(1400).get('Build 1359 · Decenza build')).toContain('downgrade');
	});

	it('still says how the others relate, and the way back from 1359', () => {
		expect(choices(1333).get('Build 1358 · Nightly (early access)')).toBe('Newer than installed');
		const from1359 = choices(1359);
		expect(from1359.get('Build 1358 · Nightly (early access)')).toContain('downgrade');
		expect(from1359.get('Build 1333 · Stable')).toContain('downgrade');
	});

	it('says what 1359 is and where it comes from before it is chosen', () => {
		choices(1358);
		const text = document.body.textContent ?? '';
		for (const words of ['hot water right after a shot', 'early build Decent made for the Decenza app', "isn't on Decent's own channels", "downloads it from Decenza's GitHub"]) {
			expect(text).toContain(words);
		}
	});
});
