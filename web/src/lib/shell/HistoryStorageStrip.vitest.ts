/**
 * #310 P3w, #409: the lost banner over a real store. "Restore a backup" doesn't
 * open Settings when another tab had already recovered the history (N3), and
 * Download works while the store is lost, in a dev build too.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { goto } from '$app/navigation';
import { initTestWasm } from '#lib/testing/test-init.js';
import { realSamples, realShot } from '#lib/testing/real-shots.js';
import { downloadBlob } from '#lib/utils/download.js';
import { confirmDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
import type { HistoryStore } from '#lib/history/store.svelte.js';
import { boot, freshStorage, writeOldCopy } from '#lib/history/idb-test-kit.js';
import { p3RowsOf } from '#lib/history/p3-rows.js';
import { watchRecipeChanges } from '#lib/history-db/recipe-capture.js';

vi.mock('$app/navigation', () => ({ goto: vi.fn(() => Promise.resolve()) }));
vi.mock('#lib/utils/download.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/utils/download.js')>()),
	downloadBlob: vi.fn()
}));
vi.mock('#lib/components/shared/confirm-dialog.svelte.js', () => ({
	confirmDialog: vi.fn(async () => true),
	confirmAction: vi.fn(async () => true)
}));
let current: HistoryStore | null = null;
vi.mock('#lib/history/index.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history/index.js')>()),
	getHistoryStore: () => current
}));

let recipeApp: { recipeShotNotStored: boolean } | null = null;
vi.mock('#lib/state/app-boot.svelte.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/state/app-boot.svelte.js')>()),
	bootedRecipeApp: () => recipeApp
}));

const { default: HistoryStorageStrip } = await import('./HistoryStorageStrip.svelte');

const realIdb = (globalThis as { indexedDB?: unknown }).indexedDB;
let idb: IDBFactory;
beforeAll(async () => {
	await initTestWasm();
});
afterAll(() => {
	(globalThis as { indexedDB?: unknown }).indexedDB = realIdb;
});
beforeEach(() => {
	idb = freshStorage();
	vi.mocked(goto).mockClear();
	vi.mocked(downloadBlob).mockClear();
});

let component: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	current = null;
	recipeApp = null;
	watchRecipeChanges(null);
});

function deleteHistoryDb(): Promise<void> {
	return new Promise<void>((resolve) => {
		const req = idb.deleteDatabase('crema-history');
		req.onsuccess = () => resolve();
		req.onblocked = () => resolve();
	});
}

const until = async (ok: () => boolean, ms = 2_000) => {
	const end = Date.now() + ms;
	while (!ok()) {
		if (Date.now() > end) throw new Error('timed out');
		await new Promise((r) => setTimeout(r, 2));
	}
};

function show(store: HistoryStore, restart?: (to?: string) => void): HTMLElement {
	current = store;
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(HistoryStorageStrip, { target, props: { restart } });
	flushSync();
	return target;
}

const button = (target: HTMLElement, text: string) =>
	[...target.querySelectorAll('button')].find((b) => b.textContent?.includes(text));

describe('the lost banner', () => {
	it('Restore a backup doesn’t open Settings, or clear anything, when the history is there again (N3)', async () => {
		await writeOldCopy([realShot(0, realSamples(4)), realShot(1, realSamples(4))]);
		await boot();
		await deleteHistoryDb();
		const a = await boot();
		const b = await boot();
		const target = show(b);
		expect(button(target, 'Restore a backup')).toBeDefined();
		// The store holds a history again; this page doesn't know.
		expect(await a.recoverOldCopy()).toBe(true);
		button(target, 'Restore a backup')!.click();
		await until(() => b.storageError?.includes('Reload') === true);
		await tick();
		await new Promise((r) => setTimeout(r, 10));
		expect(goto).not.toHaveBeenCalled();
		expect(p3RowsOf(await boot()).raw).toHaveLength(2);
	});

	it('asks for a download before the reload while a curve is only here', async () => {
		await writeOldCopy([realShot(0, realSamples(4))]);
		const a = await boot();
		const b = await boot();
		await deleteHistoryDb();
		const made = b.recordCaptured(realShot(9, realSamples(4)) as unknown as Record<string, unknown>)!;
		await b.flushed();
		a.setRating(realShot(0, realSamples(4)).id, 2);
		await a.flushed();
		expect([a.health, b.health]).toEqual(['lost', 'lost']);
		expect(b.unsavedShots).toContain(made.id);
		expect(await a.recoverOldCopy()).toBe(true);
		expect(await b.startEmpty()).toBe(false);
		expect(b.storageError).toMatch(/Download .* then reload Crema/);
	});

	it('Restore a backup opens Settings once the history starts empty', async () => {
		await writeOldCopy([realShot(0, realSamples(4))]);
		await boot();
		await deleteHistoryDb();
		const b = await boot();
		const target = show(b);
		button(target, 'Restore a backup')!.click();
		await until(() => vi.mocked(goto).mock.calls.length > 0);
		expect(goto).toHaveBeenCalledWith('/settings#sharing');
	});

	it('on a failed start, a history that is back starts Crema again, on Settings for a backup (#1343)', async () => {
		await writeOldCopy([realShot(0, realSamples(4))]);
		await boot();
		await deleteHistoryDb();
		const restart = vi.fn();
		const target = show(await boot(), restart);
		button(target, 'Restore a backup')!.click();
		await until(() => restart.mock.calls.length > 0);
		expect(current!.health).toBe('ok');
		expect(restart.mock.calls).toEqual([['/settings#sharing']]);
		expect(goto).not.toHaveBeenCalled();
	});

	it('on a failed start, a recovery that didn’t work starts nothing (#1343)', async () => {
		await writeOldCopy([realShot(0, realSamples(4))]);
		await boot();
		await deleteHistoryDb();
		const b = await boot();
		const restart = vi.fn();
		const target = show(b, restart);
		vi.spyOn(b, 'startEmpty').mockResolvedValue(false);
		button(target, 'Start empty')!.click();
		await until(() => vi.mocked(b.startEmpty).mock.calls.length > 0);
		await new Promise((r) => setTimeout(r, 10));
		expect(restart).not.toHaveBeenCalled();
	});

	it('on a failed start, damaged curves are said before the restart, not in a toast it takes down (#1343)', async () => {
		await writeOldCopy([realShot(0, realSamples(4))]);
		await boot();
		await deleteHistoryDb();
		const b = await boot();
		vi.spyOn(b, 'lastRecovery', 'get').mockReturnValue({ restored: 0, notRestored: 2 });
		let answer: (ok: boolean) => void = () => {};
		vi.mocked(confirmDialog).mockImplementationOnce(() => new Promise((r) => (answer = r)));
		const restart = vi.fn();
		const target = show(b, restart);
		button(target, 'Start empty')!.click();
		await until(() => vi.mocked(confirmDialog).mock.lastCall?.[0].title === 'Some curves are missing');
		expect(vi.mocked(confirmDialog).mock.lastCall![0].message).toContain('2 shots’ curves');
		expect(restart).not.toHaveBeenCalled();
		answer(false);
		await until(() => restart.mock.calls.length > 0);
	});

	it('Download works while the store is lost, with the dev load check on', async () => {
		await writeOldCopy([realShot(0, realSamples(4))]);
		const store = await boot();
		const made = store.recordCaptured(realShot(9, realSamples(4)) as unknown as Record<string, unknown>)!;
		await store.flushed();
		await deleteHistoryDb();
		store.setRating(made.id, 2);
		await store.flushed();
		expect(store.health).toBe('lost');
		expect(store.loaded).toBe(false);
		const target = show(store);
		const download = button(target, 'Download these shots') ?? button(target, 'Download this shot');
		expect(download).toBeDefined();
		const errors: unknown[] = [];
		const onError = (e: ErrorEvent) => errors.push(e.error);
		window.addEventListener('error', onError);
		try {
			download!.click();
		} finally {
			window.removeEventListener('error', onError);
		}
		expect(errors).toEqual([]);
		expect(vi.mocked(downloadBlob).mock.calls.length).toBe(store.unsavedShots.length);
		expect(vi.mocked(downloadBlob).mock.calls.length).toBeGreaterThan(0);
	});
});

describe('a finished recipe-page shot that couldn’t be stored (#1361)', () => {
	const closing = () => {
		const e = new Event('beforeunload', { cancelable: true });
		window.dispatchEvent(e);
		return e.defaultPrevented;
	};

	it('says so, and closing the page asks first', async () => {
		recipeApp = { recipeShotNotStored: true };
		watchRecipeChanges({ holdsChanges: true, waits: true });
		const target = show(await boot());
		expect(target.querySelector('[data-testid="shot-not-stored"]')?.textContent).toContain('A shot isn’t saved');
		button(target, 'Free up space')!.click();
		expect(goto).toHaveBeenCalledWith('/settings#sharing');
		expect(closing()).toBe(true);
	});

	it('says nothing once every shot is stored', async () => {
		recipeApp = { recipeShotNotStored: false };
		watchRecipeChanges({ holdsChanges: false, waits: true });
		const target = show(await boot());
		expect(target.querySelector('[data-testid="shot-not-stored"]')).toBeNull();
		expect(closing()).toBe(false);
	});
});
