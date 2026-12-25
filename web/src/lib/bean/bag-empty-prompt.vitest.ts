/**
 * The empty-bag prompt (#620): pending until answered, hidden while the
 * machine runs (the core's `bag_prompt_shows`, whose vectors run in
 * `conformance.vitest.ts`) and shown again once it's free; a new dialog
 * ignores taps for the core's arm time.
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import {
	confirmDialog,
	getActiveDialog,
	resolveActive
} from '#lib/components/shared/confirm-dialog.svelte.js';
import ConfirmDialog from '#lib/components/shared/ConfirmDialog.svelte';
import { MachineState } from '#lib/core/crema-core.js';
import { coerceBean } from './model';
import { getBeanStore } from './store.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (p: string) => p }));

const { promptBagEmpty, setBagPromptMachine } = await import('./bag-empty-prompt');

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => {
	setBagPromptMachine(false, MachineState.Idle);
	getBeanStore().clearAll();
	getBeanStore().upsertBean({ ...coerceBean({ id: 'a', name: 'Gesha' })!, bagSize: 250, rating: 4 });
});

/** Answer the dialog on screen (as its host would, past the arm time). */
const answer = (yes: boolean) => resolveActive(yes);
const title = () => getActiveDialog()?.options.title ?? null;
const settle = () => new Promise((r) => setTimeout(r, 0));

describe('promptBagEmpty', () => {
	it('asks at once on a free machine, and archives on Archive', async () => {
		const done = promptBagEmpty('a');
		expect(title()).toBe('Archive this bag?');
		answer(true);
		await done;
		expect(getBeanStore().getBean('a')?.archivedAt).not.toBeNull();
		expect(getActiveDialog()).toBeNull();
	});

	it('waits out a shot that starts under it, then asks again', async () => {
		const done = promptBagEmpty('a');
		setBagPromptMachine(true, MachineState.Espresso);
		await settle();
		expect(getActiveDialog()).toBeNull();
		setBagPromptMachine(false, MachineState.Idle);
		expect(title()).toBe('Archive this bag?');
		answer(false);
		await done;
		expect(getBeanStore().getBean('a')?.archivedAt).toBeNull();
	});

	it('is held while steam or hot water runs, and shows when it ends', async () => {
		setBagPromptMachine(false, MachineState.Steam);
		const done = promptBagEmpty('a');
		expect(getActiveDialog()).toBeNull();
		setBagPromptMachine(false, MachineState.HotWater);
		expect(getActiveDialog()).toBeNull();
		setBagPromptMachine(false, MachineState.Idle);
		expect(title()).toBe('Archive this bag?');
		answer(false);
		await done;
	});

	it('asks for a rating after, for an unrated bag, and that waits too', async () => {
		getBeanStore().updateBean('a', { rating: 0 });
		const done = promptBagEmpty('a');
		answer(false);
		await settle();
		expect(title()).toBe('Rate this bag?');
		setBagPromptMachine(true, MachineState.Espresso);
		await settle();
		expect(getActiveDialog()).toBeNull();
		setBagPromptMachine(false, MachineState.Idle);
		expect(title()).toBe('Rate this bag?');
		answer(false);
		await done;
		expect(getActiveDialog()).toBeNull();
	});

	it('a dialog opened over it closes it as Keep and stays up', async () => {
		const done = promptBagEmpty('a');
		const other = confirmDialog({ title: 'Other', message: 'x' });
		await done;
		expect(getBeanStore().getBean('a')?.archivedAt).toBeNull();
		expect(title()).toBe('Other');
		answer(false);
		await other;
	});
});

describe('the arm time', () => {
	let host: ReturnType<typeof mount> | null = null;
	afterEach(() => {
		if (host) unmount(host);
		host = null;
		vi.useRealTimers();
	});

	it('ignores a tap in the first moments, and takes one after', async () => {
		vi.useFakeTimers();
		host = mount(ConfirmDialog, { target: document.body });
		const done = promptBagEmpty('a');
		flushSync();
		const archive = () =>
			[...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Archive');
		vi.advanceTimersByTime(100);
		archive()?.click();
		flushSync();
		expect(title()).toBe('Archive this bag?');
		expect(getBeanStore().getBean('a')?.archivedAt).toBeNull();
		vi.advanceTimersByTime(600);
		flushSync();
		archive()?.click();
		flushSync();
		await vi.runAllTimersAsync();
		await done;
		expect(getBeanStore().getBean('a')?.archivedAt).not.toBeNull();
	});
});
