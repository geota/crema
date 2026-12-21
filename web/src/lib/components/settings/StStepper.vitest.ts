import { afterEach, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import StStepper from './StStepper.svelte';

let component: ReturnType<typeof mount> | null = null;

afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

it('announces the current idle duration and labels its editable number', async () => {
	const target = document.createElement('div');
	document.body.appendChild(target);
	const onCommit = vi.fn();
	component = mount(StStepper, {
		target,
		props: { value: 137, label: 'Idle minutes', unit: ' min', min: 1, max: 2147483647, onCommit }
	});
	flushSync();
	const edit = target.querySelector<HTMLButtonElement>('button[aria-label="Edit Idle minutes: 137 min"]');
	expect(edit).not.toBeNull();
	edit!.click();
	await tick();
	const input = target.querySelector<HTMLInputElement>('input[aria-label="Idle minutes (min)"]');
	expect(input).not.toBeNull();
	expect(input!.value).toBe('137');
	input!.value = '203';
	input!.dispatchEvent(new Event('input', { bubbles: true }));
	input!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
	expect(onCommit).toHaveBeenCalledWith(203);
});

it('a stored value outside the range survives a look: opened and left, it commits nothing (#1274)', async () => {
	const target = document.createElement('div');
	document.body.appendChild(target);
	const onCommit = vi.fn();
	component = mount(StStepper, { target, props: { value: 45, label: 'Dose', unit: ' g', min: 5, max: 30, onCommit } });
	flushSync();
	const open = async () => {
		target.querySelector<HTMLButtonElement>('button[aria-label^="Edit Dose"]')!.click();
		await tick();
		return target.querySelector<HTMLInputElement>('input[aria-label^="Dose"]')!;
	};
	let input = await open();
	expect(input.value).toBe('45');
	input.dispatchEvent(new FocusEvent('blur'));
	flushSync();
	input = await open();
	input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
	flushSync();
	expect(onCommit).not.toHaveBeenCalled();
	// A real edit still lands inside the range.
	input = await open();
	input.value = '50';
	input.dispatchEvent(new Event('input', { bubbles: true }));
	input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
	expect(onCommit).toHaveBeenCalledWith(30);
});

it('a typed minus is kept: -5 commits -5 (#1274 review)', async () => {
	const target = document.createElement('div');
	document.body.appendChild(target);
	const onCommit = vi.fn();
	component = mount(StStepper, { target, props: { value: 2, label: 'Offset', unit: ' °C', min: -10, max: 10, onCommit } });
	flushSync();
	target.querySelector<HTMLButtonElement>('button[aria-label^="Edit Offset"]')!.click();
	await tick();
	const input = target.querySelector<HTMLInputElement>('input[aria-label^="Offset"]')!;
	input.value = '-5';
	input.dispatchEvent(new Event('input', { bubbles: true }));
	input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
	expect(onCommit).toHaveBeenCalledWith(-5);
});
