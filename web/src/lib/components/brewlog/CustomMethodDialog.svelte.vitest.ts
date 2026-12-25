/**
 * The Custom method dialog asks before it drops what was typed (#602), as
 * Android's does: a style alone counts, a value put back doesn't.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { dismissConfirm, getActiveDialog, resolveActive } from '#lib/components/shared/confirm-dialog.svelte.js';
import CustomMethodDialog from './CustomMethodDialog.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn(async () => {}), beforeNavigate: () => {} }));

beforeAll(async () => {
	await initTestWasm();
});

const onClose = vi.fn<() => void>();
const onSave = vi.fn();
let host: ReturnType<typeof mount> | null = null;
const at = (selector: string) => document.querySelector<HTMLElement>(selector)!;

beforeEach(() => {
	localStorage.clear();
	onClose.mockReset();
	onSave.mockReset();
	host = mount(CustomMethodDialog, { target: document.body, props: { initialLabel: 'Example', onSave, onClose } });
	flushSync();
});

afterEach(() => {
	const d = getActiveDialog();
	if (d) dismissConfirm(d.options);
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
});

function name(value: string): void {
	const input = at('.cm-input') as HTMLInputElement;
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
}
async function settled(): Promise<void> {
	for (let i = 0; i < 4; i++) await tick();
}

const ways: Record<string, () => void> = {
	Cancel: () => at('.cm-btn-ghost').click(),
	'the X': () => at('.cm-x').click(),
	'the scrim': () => at('.cm-scrim').click(),
	Escape: () => void at('.cm-dialog').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
};

describe('closing the Custom method dialog', () => {
	it.each(Object.keys(ways))('%s closes it as it opened, and asks first once it changed', async (way) => {
		name('Other');
		name('Example');
		ways[way]();
		await settled();
		expect(getActiveDialog()).toBeNull();
		expect(onClose).toHaveBeenCalledOnce();

		onClose.mockReset();
		name('Other');
		ways[way]();
		await settled();
		dismissConfirm(getActiveDialog()!.options);
		await settled();
		expect(onClose, 'kept').not.toHaveBeenCalled();
		ways[way]();
		await settled();
		resolveActive(true);
		await settled();
		expect(onClose, 'discarded').toHaveBeenCalledOnce();
	});

	it('a style alone asks, and saving never does', async () => {
		document.querySelectorAll<HTMLElement>('.cm-style')[1].click();
		flushSync();
		ways.Cancel();
		await settled();
		dismissConfirm(getActiveDialog()!.options);
		await settled();
		at('.cm-btn-primary').click();
		await settled();
		expect(getActiveDialog()).toBeNull();
		expect(onSave).toHaveBeenCalledOnce();
	});
});
