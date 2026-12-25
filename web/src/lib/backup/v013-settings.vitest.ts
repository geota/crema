/**
 * The settings line v0.13.0 wrote, every setting off its default (from the
 * release rehearsal): the upgrade in place and a restore read it the same way,
 * the settings that have moved or changed their name since included.
 */
import { readFileSync } from 'node:fs';
import { beforeEach, describe, expect, it } from 'vitest';
import { getSettingsStore } from '#lib/settings/index.js';
import { DEFAULT_SETTINGS, SettingsStore } from '#lib/settings/store.svelte.js';
import { restoreBackup } from './index';

const SETTINGS_KEY = 'crema.settings.v1';
const fixture = (shell: string) =>
	readFileSync(`../core/de1-domain/tests/fixtures/backup/v0.13.0-${shell}-settings.crema.jsonl`, 'utf8');
const settingsLine = (jsonl: string) => jsonl.trimEnd().split('\n').at(-1)!;

/** A fresh install (a plain reset keeps the weight unit and the grinder). */
function fresh(): void {
	localStorage.clear();
	getSettingsStore().replaceAll(DEFAULT_SETTINGS);
}

beforeEach(() => {
	fresh();
});

describe("v0.13.0's settings", () => {
	it('a web backup comes back as an upgrade in place reads it', async () => {
		localStorage.setItem(SETTINGS_KEY, settingsLine(fixture('web')));
		const upgraded = new SettingsStore().current;
		expect(upgraded.screensaverAfterMin, 'the old Screensaver switch, off').toBe(0);
		expect(upgraded.smoothPressure).toBe(false);
		expect(upgraded.grinderInDevices).toBe(true);
		expect(upgraded.density).toBe('compact');

		fresh();
		expect((await restoreBackup(fixture('web'), 'wipe')).outcome.kind).toBe('done');
		expect(getSettingsStore().current).toEqual(upgraded);
	});

	it("an Android backup's Devices switch comes back", async () => {
		expect((await restoreBackup(fixture('android'), 'merge')).outcome.kind).toBe('done');
		const s = getSettingsStore().current;
		expect(s.grinderInDevices).toBe(true);
		expect(s.tempUnit).toBe('F');
	});
});
