import { afterEach, describe, expect, it } from 'vitest';
import {
	confirmAction,
	confirmDialog,
	gateFor,
	getActiveDialog,
	resolveActive,
	typedMatches,
	type ConfirmOptions
} from './confirm-dialog.svelte';

/**
 * The confirm adapter (#602, #680): a gate comes only from the core's table,
 * through an action. A plain question can't be made destructive or typed.
 */
describe('the confirm adapter', () => {
	afterEach(() => resolveActive(false));

	it('a plain question drops a gate smuggled in through a variable', () => {
		const smuggled = { title: 't', message: 'm', confirmLabel: 'Go', danger: true, requireTyped: 'ERASE' };
		void confirmDialog(smuggled as ConfirmOptions);
		const shown = getActiveDialog()!.options;
		expect(shown.danger).toBeUndefined();
		expect(shown.requireTyped).toBeUndefined();
		expect(shown.message).toBe('m');
	});

	it('Erase all reaches the dialog with the core’s word and danger', () => {
		void confirmAction({ type: 'eraseAll' }, { title: 't', message: 'm', confirmLabel: 'Erase everything' });
		const shown = getActiveDialog()!.options;
		expect(shown).toMatchObject({ danger: true, requireTyped: 'ERASE', typedIgnoreCase: false, confirmLabel: 'Erase everything' });
	});

	it('a delete is a destructive yes with nothing to type', () => {
		void confirmAction({ type: 'deleteBag' }, { title: 't', message: 'm', confirmLabel: 'Delete' });
		const shown = getActiveDialog()!.options;
		expect(shown.danger).toBe(true);
		expect(shown.requireTyped).toBeUndefined();
	});

	it('a typed word matches by its gate’s case rule', () => {
		const erase = gateFor({ type: 'eraseAll' });
		expect(typedMatches(erase, ' ERASE ')).toBe(true);
		expect(typedMatches(erase, 'erase')).toBe(false);
		const update = gateFor({ type: 'firmwareUpdate' });
		expect(typedMatches(update, 'update')).toBe(true);
		expect(typedMatches(update, 'updat')).toBe(false);
		const volts = gateFor({ type: 'setMainsVoltage', content: 230 });
		expect(typedMatches(volts, '230')).toBe(true);
		expect(typedMatches(volts, '120')).toBe(false);
		expect(typedMatches(gateFor({ type: 'deleteBag' }), '')).toBe(true);
	});
});
