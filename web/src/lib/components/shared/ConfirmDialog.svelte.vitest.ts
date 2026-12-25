/**
 * X44: one confirm anatomy. The host draws every confirm the same way: a
 * question title, the body, any choice inside the one dialog, a typed word
 * once (in the field), then dismiss and the action, red only on the core's
 * danger.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import ConfirmDialog from './ConfirmDialog.svelte';
import { confirmAction, confirmActionWith, getActiveDialog, resolveActive } from './confirm-dialog.svelte';
import { confirmText, deleteRoasterText, eraseAllText } from './confirm-copy';
import { confirmDiscardChanges } from '#lib/beans/unsaved-guard.js';

let app: ReturnType<typeof mount> | null = null;
let target: HTMLElement;

beforeAll(async () => {
	await initTestWasm();
});

async function host(): Promise<void> {
	target = document.body.appendChild(document.createElement('div'));
	app = mount(ConfirmDialog, { target });
	await tick();
	flushSync();
}

async function settle(): Promise<void> {
	await tick();
	flushSync();
}

const buttons = () => [...target.querySelectorAll<HTMLButtonElement>('.cd-actions button')];
const text = (sel: string) => target.querySelector(sel)?.textContent?.trim();

afterEach(() => {
	if (getActiveDialog()) resolveActive(false);
	if (app) unmount(app);
	app = null;
	target?.remove();
});

describe('the confirm anatomy (X44)', () => {
	it('draws a question title, the body, then dismiss and the action, with no icon', async () => {
		await host();
		void confirmAction({ type: 'resetPreferences' }, confirmText({ type: 'resetPreferences' }));
		await settle();
		expect(text('.cd-title')).toBe('Reset preferences?');
		expect(text('.cd-message')).toBe(confirmText({ type: 'resetPreferences' }).message);
		expect(buttons().map((b) => b.textContent?.trim())).toEqual(['Cancel', 'Reset']);
		expect(target.querySelector('.cd-panel svg, .cd-panel i')).toBeNull();
	});

	it('the action is red only when the core marks it dangerous', async () => {
		await host();
		void confirmAction({ type: 'resetPreferences' }, confirmText({ type: 'resetPreferences' }));
		await settle();
		expect(buttons()[1].classList.contains('st-btn-danger')).toBe(false);
		resolveActive(false);
		void confirmAction({ type: 'deleteBag' }, { title: 'Delete bag?', message: 'm', confirmLabel: 'Delete' });
		await settle();
		expect(buttons()[1].classList.contains('st-btn-danger')).toBe(true);
	});

	it('a typed word appears once, in the field, and the wrong case says to use capitals', async () => {
		await host();
		void confirmAction({ type: 'eraseAll' }, eraseAllText());
		await settle();
		const input = target.querySelector<HTMLInputElement>('.cd-input')!;
		expect(input.placeholder).toBe('Type ERASE to confirm');
		expect(text('.cd-message')).not.toContain('ERASE');
		expect(buttons()[1].disabled).toBe(true);
		input.value = 'erase';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await settle();
		expect(buttons()[1].disabled).toBe(true);
		expect(text('.cd-helper')).toBe('Use capitals: ERASE');
		input.value = 'ERASE';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await settle();
		expect(buttons()[1].disabled).toBe(false);
		expect(target.querySelector('.cd-helper')).toBeNull();
	});

	it('a word that matches in any case says so in the field', async () => {
		await host();
		void confirmAction({ type: 'firmwareUpdate' }, { title: 't', message: 'm', confirmLabel: 'Start update' });
		await settle();
		expect(target.querySelector<HTMLInputElement>('.cd-input')!.placeholder).toBe('Type UPDATE to confirm (any case)');
	});

	it('a choice sits inside the one dialog, its words follow it, and it resolves with the dialog', async () => {
		await host();
		const answer = confirmActionWith({ type: 'deleteRoaster' }, deleteRoasterText('Placeholder Roasters', 3, false));
		await settle();
		const radios = [...target.querySelectorAll<HTMLInputElement>('input[type="radio"]')];
		expect(radios).toHaveLength(2);
		expect(radios[0].checked).toBe(true);
		expect(buttons().map((b) => b.textContent?.trim())).toEqual(['Cancel', 'Delete']);
		expect(text('.cd-message')).toContain('stay in your library, with no roaster');
		radios[1].click();
		await settle();
		expect(text('.cd-message')).toContain('and its 3 bags will be removed from this device');
		expect(buttons()[1].textContent?.trim()).toBe('Delete roaster and 3 bags');
		buttons()[1].click();
		expect(await answer).toEqual({ bags: 'delete' });
	});

	it('Cancel is always there and resolves nothing', async () => {
		await host();
		const answer = confirmActionWith({ type: 'deleteRoaster' }, deleteRoasterText('Placeholder Roasters', 1, false));
		await settle();
		buttons()[0].click();
		expect(await answer).toBeNull();
	});

	it('over an editor, the dismiss reads Keep editing', async () => {
		await host();
		const answer = confirmDiscardChanges();
		await settle();
		expect(text('.cd-title')).toBe('Discard unsaved changes?');
		expect(buttons().map((b) => b.textContent?.trim())).toEqual(['Keep editing', 'Discard']);
		expect(buttons()[1].classList.contains('st-btn-danger')).toBe(false);
		buttons()[0].click();
		expect(await answer).toBe(false);
	});
});
