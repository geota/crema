/** Where the focus goes when a sheet closes. */
import '#lib/testing/dom-stubs.js';
import { expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import PhoneOverflowSheet from './PhoneOverflowSheet.svelte';

it('a sheet gives the focus back when its scrim, which took it, dismissed it', () => {
	// jsdom has none: the sheet stays while it slides away, as in a browser.
	Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn() }) as unknown as Animation);
	const opener = document.body.appendChild(document.createElement('button'));
	const other = document.body.appendChild(document.createElement('button'));
	const props = $state({ open: true, title: 'A profile', items: [], onClose: () => (props.open = false) });
	opener.focus();
	const component = mount(PhoneOverflowSheet, { target: document.body, props });
	flushSync();
	const scrim = () => document.querySelector<HTMLButtonElement>('.psheet-scrim')!;
	scrim().focus();
	scrim().click();
	flushSync();
	expect(document.activeElement).toBe(opener);

	// Where the user went by then, it stays.
	props.open = true;
	flushSync();
	other.focus();
	props.open = false;
	flushSync();
	expect(document.activeElement).toBe(other);
	unmount(component);
	document.body.innerHTML = '';
});
