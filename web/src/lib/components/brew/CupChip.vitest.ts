/**
 * The "This cup" chip and the ready card's lines (#662): they show the
 * core's words, and their buttons reach the shell's handlers.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import CupChip from './CupChip.svelte';
import CupLines from './CupLines.svelte';
import {
	CupField,
	CupLineAction,
	CupLineKind,
	type CupView
} from '#lib/core/crema-core.js';

const view: CupView = {
	chip: 'This cup · 40 g · 94 °C',
	items: [
		{ field: CupField.Yield, label: 'Yield', value: '40 g' },
		{ field: CupField.BrewTemp, label: 'Brew temp', value: '94 °C' }
	],
	grindItem: 'Grind 13.5 isn’t saved to Guji (saved 14)',
	lines: []
};

let host: HTMLElement;
let app: Record<string, unknown> | null = null;
afterEach(() => {
	if (app) unmount(app);
	app = null;
	host?.remove();
});

function render<P extends Record<string, unknown>>(component: typeof CupChip | typeof CupLines, props: P) {
	host = document.createElement('div');
	document.body.appendChild(host);
	app = mount(component as never, { target: host, props }) as Record<string, unknown>;
	flushSync();
	return host;
}

function button(root: HTMLElement, text: string): HTMLButtonElement {
	const b = [...root.querySelectorAll('button')].find(
		(x) => x.textContent?.trim() === text || x.getAttribute('aria-label') === text
	);
	if (!b) throw new Error(`no ${text} button`);
	return b;
}

describe('the This cup chip', () => {
	it('shows the core’s words, and its list reaches each handler', () => {
		const onReset = vi.fn();
		const onResetAll = vi.fn();
		const onSave = vi.fn();
		const onSaveGrind = vi.fn();
		const root = render(CupChip, { view, saveLabel: 'Save to Mine', onReset, onResetAll, onSave, onSaveGrind });
		button(root, view.chip!).click();
		flushSync();
		expect(root.textContent).toContain('Reset leaves it');
		button(root, 'Reset Yield').click();
		expect(onReset).toHaveBeenCalledWith(view.items[0]);
		button(root, 'Save').click();
		expect(onSaveGrind).toHaveBeenCalled();
		button(root, 'Save to Mine').click();
		expect(onSave).toHaveBeenCalled();
		button(root, view.chip!).click();
		flushSync();
		button(root, 'Reset all').click();
		expect(onResetAll).toHaveBeenCalled();
	});

	it('no changes: no chip', () => {
		const root = render(CupChip, {
			view: { ...view, chip: null, items: [] },
			onReset: vi.fn(),
			onResetAll: vi.fn(),
			onSave: vi.fn()
		});
		expect(root.querySelector('button')).toBeNull();
	});
});

describe('the ready card’s lines', () => {
	it('show the core’s line with its button', () => {
		const onAction = vi.fn();
		const line = { kind: CupLineKind.BackTo, text: 'Back to 36 g · 93 °C for next cup', action: CupLineAction.Save };
		const root = render(CupLines, { lines: [line], onAction });
		expect(root.textContent).toContain('Back to 36 g');
		button(root, 'Save').click();
		expect(onAction).toHaveBeenCalledWith(line);
	});
});
