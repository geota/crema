/**
 * X44: the confirm words from the approved copy table. A body names the
 * object, and says "This can't be undone." only when that is true.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { CalTarget } from '#lib/core/crema-core.js';
import { choiceText } from './confirm-dialog.svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import {
	confirmText,
	deleteBagText,
	deleteBrewMethodText,
	deleteRoasterText,
	deleteShotText,
	eraseAllText,
	mainsText,
	shotWhen
} from './confirm-copy';

beforeAll(async () => {
	await initTestWasm();
});

describe('confirm words (X44)', () => {
	it('a shot is named by its profile, date and time', () => {
		const when = shotWhen(new Date(2026, 11, 6, 18, 33), new Date(2026, 11, 10));
		expect(when).toBe('Dec 6, 18:33');
		expect(deleteShotText({ name: 'Synthetic Espresso', when, pinned: false }, false)).toEqual({
			title: 'Delete shot?',
			message: '“Synthetic Espresso” from Dec 6, 18:33 will be removed from this device. This can’t be undone.',
			confirmLabel: 'Delete'
		});
		expect(deleteShotText({ name: 'Synthetic Espresso', when, pinned: true }, true).message).toBe(
			'“Synthetic Espresso” from Dec 6, 18:33 will be removed from this device and from Visualizer. It’s pinned. This can’t be undone.'
		);
	});

	it('a shot from another year carries the year', () => {
		expect(shotWhen(new Date(2025, 0, 2, 7, 5), new Date(2026, 11, 10))).toBe('Jan 2, 2025, 07:05');
	});

	it('the object is always a bag', () => {
		const bag = deleteBagText('Placeholder Blend', false);
		expect(bag.title).toBe('Delete bag?');
		expect(bag.message).toBe('“Placeholder Blend” will be removed from this device. This can’t be undone.');
	});

	it('names move from the title into the body', () => {
		expect(confirmText({ type: 'removeGrinder', content: 'Test Grinder' }).title).toBe('Remove grinder?');
		expect(deleteBrewMethodText('Test Method', 0).title).toBe('Delete brew method?');
		expect(deleteBrewMethodText('Test Method', 2).message).toBe(
			'“Test Method” leaves the method pickers. Past brews keep the name. Your 2 recipes for it stay and still run.'
		);
		expect(confirmText({ type: 'deleteRecipe', content: 'Test Recipe' }).message).toBe('“Test Recipe” will be removed. This can’t be undone.');
	});

	it('counts and values sit in the title and the action', () => {
		expect(confirmText({ type: 'deleteCaptures', content: 3 }).title).toBe('Delete 3 raw captures?');
		expect(mainsText('voltage', 230)).toMatchObject({ title: 'Set mains voltage to 230 V?', confirmLabel: 'Set 230 V' });
		expect(mainsText('hz', 60)).toMatchObject({ title: 'Set mains frequency to 60 Hz?', confirmLabel: 'Set 60 Hz' });
		expect(confirmText({ type: 'calibrateSensor', content: CalTarget.Pressure }).title).toBe('Calibrate the pressure sensor?');
	});

	it("web's own sentence follows the shared words", () => {
		expect(eraseAllText().message).toBe(`${confirmText({ type: 'eraseAll' }).message} The page will reload.`);
	});

	it('a roaster delete follows the choice for its bags', () => {
		const text = deleteRoasterText('Test Roastery', 1200, false);
		expect(choiceText(text.message, { bags: 'keep' })).toBe(
			'“Test Roastery” will be removed. Its 1,200 bags stay in your library, with no roaster.'
		);
		expect(choiceText(text.confirmLabel!, { bags: 'delete' })).toBe('Delete roaster and 1,200 bags');
	});
});
