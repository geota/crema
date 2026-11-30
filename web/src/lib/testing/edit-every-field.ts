/**
 * `#lib/testing/edit-every-field.js` — the editor conformance helper (#649,
 * #624): change every field an editor shows, so a test can then Cancel and
 * check that nothing reached a store before Save.
 *
 * "Every field" is found from the DOM, not listed by hand, so a field added
 * later is covered without touching the test: each text, number, date and
 * URL input, each textarea and select, each checkbox, and each on/off
 * toggle (a button with `aria-pressed`). A select's sentinel options (values
 * starting `__`, such as "+ Add method…") are not picked.
 */

import { flushSync } from 'svelte';

/** Options for {@link changeEveryField}. */
export interface ChangeEveryFieldOptions {
	/** Leave out elements this returns true for (say, a control that leaves the editor). */
	skip?: (el: Element) => boolean;
}

function fire(el: Element, type: string): void {
	el.dispatchEvent(new Event(type, { bubbles: true }));
}

function changeInput(el: HTMLInputElement): boolean {
	switch (el.type) {
		case 'file':
		case 'hidden':
		case 'radio':
		case 'button':
		case 'submit':
		case 'reset':
			return false;
		case 'checkbox':
			el.click();
			return true;
		case 'number': {
			const now = Number(el.value);
			el.value = String((Number.isFinite(now) ? now : 0) + 1);
			break;
		}
		case 'date':
			el.value = el.value === '2025-01-02' ? '2025-01-03' : '2025-01-02';
			break;
		case 'url':
			el.value = 'https://example.com/changed';
			break;
		default:
			el.value = `${el.value} changed`;
	}
	fire(el, 'input');
	fire(el, 'change');
	return true;
}

function changeSelect(el: HTMLSelectElement): boolean {
	const other = [...el.options].find((o) => !o.disabled && o.value !== el.value && !o.value.startsWith('__'));
	if (!other) return false;
	el.value = other.value;
	fire(el, 'input');
	fire(el, 'change');
	return true;
}

/**
 * Change every field under `root`; returns how many changed. Fields are
 * collected once, up front; one that a previous change removed is skipped.
 */
export function changeEveryField(root: HTMLElement, opts: ChangeEveryFieldOptions = {}): number {
	const fields = [...root.querySelectorAll('input, textarea, select, button[aria-pressed]')];
	let changed = 0;
	for (const el of fields) {
		if (!el.isConnected || opts.skip?.(el)) continue;
		if ((el as HTMLInputElement).disabled || (el as HTMLInputElement).readOnly) continue;
		let did = false;
		if (el instanceof HTMLInputElement) did = changeInput(el);
		else if (el instanceof HTMLTextAreaElement) {
			el.value = `${el.value} changed`;
			fire(el, 'input');
			fire(el, 'change');
			did = true;
		} else if (el instanceof HTMLSelectElement) did = changeSelect(el);
		else if (el instanceof HTMLButtonElement) {
			el.click();
			did = true;
		}
		if (did) {
			changed++;
			flushSync();
		}
	}
	return changed;
}
