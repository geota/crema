/** The saver's appearance on this display (SS3, #841). */
import { afterEach, describe, expect, it } from 'vitest';
import { DEFAULT_SAVER_PREFS, SAVER_PREFS_KEY, SaverPrefsStore, saverPrefsOf } from './prefs.svelte.js';

afterEach(() => localStorage.clear());

describe('saver prefs', () => {
	it("default to Android's: clock, machine and clock overlays, night 22:00 to 06:00", () => {
		expect(new SaverPrefsStore().current).toEqual(DEFAULT_SAVER_PREFS);
		expect(DEFAULT_SAVER_PREFS).toMatchObject({ background: 'clock', clockOn: true, machineOn: true, beansOn: false, nightStart: 1320, nightEnd: 360 });
	});

	it('save a change and read bad values as the default', () => {
		new SaverPrefsStore().update({ background: 'photos', everySeconds: 60, brightness: 40 });
		expect(new SaverPrefsStore().current).toMatchObject({ background: 'photos', everySeconds: 60, brightness: 40 });
		expect(saverPrefsOf({ background: 'video', everySeconds: 7, brightness: 500, nightStart: 2000, corner: 'middle' })).toMatchObject({
			background: 'clock', everySeconds: 30, brightness: 100, nightStart: 1320, corner: 'bottomLeft'
		});
		localStorage.setItem(SAVER_PREFS_KEY, '"nonsense"');
		expect(new SaverPrefsStore().current).toEqual(DEFAULT_SAVER_PREFS);
	});
});
