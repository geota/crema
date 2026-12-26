import { afterEach, expect, test, vi } from 'vitest';
import { READ_MS } from './read-in-time.js';
import { recipeInbox, recipeJournal, resumeRecipeWritesForTest, stopRecipeWrites, holdOrdinaryRecipeWriter, assertOrdinaryLibraryWriter, RECIPE_CAPTURE_LOCK, type CaptureItem } from './recipe-capture.js';

import { FakeLocks } from './test-kit.js';

const originalStorage = Object.getOwnPropertyDescriptor(navigator, 'storage');
const originalLocks = Object.getOwnPropertyDescriptor(navigator, 'locks');
afterEach(() => {
	if (originalStorage) Object.defineProperty(navigator, 'storage', originalStorage);
	else Reflect.deleteProperty(navigator, 'storage');
	if (originalLocks) Object.defineProperty(navigator, 'locks', originalLocks);
	else Reflect.deleteProperty(navigator, 'locks');
});

/** File System API model: the replacement only publishes on close. */
function opfs() {
	let text: string | null = null;
	let failClose = false;
	const root = {
		async getFileHandle(_name: string, opts?: { create?: boolean }) {
			if (text === null) {
				if (!opts?.create) throw new DOMException('missing', 'NotFoundError');
				text = '';
			}
			return {
				async getFile() { return { text: async () => text }; },
				async createWritable() {
					let staged = '';
					return {
						async write(value: string) { staged = value; },
						async close() { if (failClose) throw new Error('failed close'); text = staged; },
						async abort() {}
					};
				}
			};
		},
		async removeEntry() { text = null; }
	};
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => root } });
	return { get text() { return text; }, set text(value: string | null) { text = value; }, fail(close: boolean) { failClose = close; } };
}

const item: CaptureItem = { tab: 'original', seq: 1, atMs: 1000, capture: { checkpoint: {
	stamp: { authority: { generation: 0, epoch: 'example' }, lineage: 'example', revision: 1 },
	openRun: null, sessionJson: '{}'
}, rows: [] } };

/** What an older version left: nothing writes the journal now. */
const plant = (fs: ReturnType<typeof opfs>) => { fs.text = JSON.stringify(item); };

test('an older version\'s journal reads as it was left, and is gone once removed', async () => {
	const fs = opfs();
	await expect(recipeJournal.read()).resolves.toBeNull();
	await recipeJournal.remove();
	plant(fs);
	await expect(recipeJournal.read()).resolves.toEqual(item);
	await recipeJournal.remove();
	expect(fs.text).toBeNull();
	fs.text = '{broken';
	await expect(recipeJournal.read()).rejects.toThrow();
	expect(fs.text).toBe('{broken');
});

const head = (id: string) => ({ core: JSON.stringify({ kind: 'session', id }), fallbackDoseG: null, content: null });

test('a change half written is not in the inbox, and one stored twice is there once', async () => {
	const fs = opfs();
	fs.fail(true);
	await expect(recipeInbox.append(head('handoff:a'))).rejects.toThrow('failed close');
	fs.fail(false);
	expect(await recipeInbox.entries()).toEqual([]);
	await recipeInbox.append(head('handoff:a'));
	await recipeInbox.append(head('handoff:a'));
	expect((await recipeInbox.entries()).map((e) => e.id)).toEqual(['handoff:a']);
});

test('intake and delivery rewrite the inbox one after the other: neither undoes the other', async () => {
	opfs();
	await recipeInbox.append(head('handoff:a'));
	await Promise.all([recipeInbox.append(head('handoff:b')), recipeInbox.update('handoff:a', { commit: item.capture }), recipeInbox.append(head('handoff:c')), recipeInbox.remove('handoff:b')]);
	expect((await recipeInbox.entries()).map((e) => [e.id, e.seq, !!e.progress])).toEqual([['handoff:a', 1, true], ['handoff:c', 3, false]]);
});

test('an erase waits for the write in flight and refuses the ones after it', async () => {
	const fs = opfs();
	try {
		const inFlight = recipeInbox.append(head('handoff:a'));
		await new Promise((done) => setTimeout(done));
		await stopRecipeWrites();
		await inFlight;
		fs.text = null; // the erase
		await expect(recipeInbox.append(head('handoff:b'))).rejects.toThrow('being erased');
		expect(fs.text).toBeNull();
	} finally { resumeRecipeWritesForTest(); }
});

test('ordinary page admission holds no lock, and a pending capture does not keep it out (#1343)', async () => {
	const fs = opfs();
	const locks = new FakeLocks();
	Object.defineProperty(navigator, 'locks', { configurable: true, value: locks.forCtx('ordinary') });
	const release = await holdOrdinaryRecipeWriter();
	expect(() => assertOrdinaryLibraryWriter()).not.toThrow();
	const recipe = locks.forCtx('recipe');
	await expect(recipe.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive', ifAvailable: true }, (lock) => lock !== null), 'the history can write a change while the page lives').resolves.toBe(true);
	release();
	expect(() => assertOrdinaryLibraryWriter()).toThrow('admission required');
	plant(fs);
	const again = await holdOrdinaryRecipeWriter();
	expect(() => assertOrdinaryLibraryWriter()).not.toThrow();
	again();
});

test('a storage without a usable OPFS root admits an ordinary page', async () => {
	Object.defineProperty(navigator, 'storage', { configurable: true, value: {
		getDirectory: async () => { throw new DOMException('The operation failed for an unknown transient reason (e.g. out of memory).', 'UnknownError'); }
	} });
	const locks = new FakeLocks();
	Object.defineProperty(navigator, 'locks', { configurable: true, value: locks.forCtx('ordinary') });
	const release = await holdOrdinaryRecipeWriter();
	expect(() => assertOrdinaryLibraryWriter()).not.toThrow();
	release();
});

test('the private files that do not answer: a write and a removal give up on finding them, but wait for the change itself (#1343)', async () => {
	vi.useFakeTimers();
	try {
		const fs = opfs();
		plant(fs);
		const root = await navigator.storage.getDirectory();
		// How many lookups answer, before the rest hang.
		let answers = 0;
		Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: () => (answers-- > 0 ? Promise.resolve(root) : new Promise(() => {})) } });
		const givesUp = async (change: Promise<void>) => {
			const failed = expect(change).rejects.toThrow('did not answer');
			await vi.advanceTimersByTimeAsync(READ_MS);
			await failed;
		};
		await givesUp(recipeJournal.remove());
		expect(fs.text).not.toBeNull();
		fs.text = null;
		// The inbox reads, then writes.
		answers = 1;
		await givesUp(recipeInbox.appendUnowned('entry:example', { rowJson: null, debit: null, present: [] } as never));
		expect(fs.text).toBeNull();

		answers = 1;
		let finish!: () => void;
		vi.spyOn(root, 'removeEntry').mockImplementation(() => new Promise<void>((r) => { finish = r; }));
		const settled = vi.fn();
		const removal = recipeJournal.remove().then(settled, settled);
		await vi.advanceTimersByTimeAsync(3 * READ_MS);
		expect(settled, 'a removal that started has no limit').not.toHaveBeenCalled();
		finish();
		await removal;
		expect(settled).toHaveBeenCalledOnce();
	} finally { vi.useRealTimers(); }
});

test('a journal that is there but can’t be read is never taken for none (#1343)', async () => {
	const gone = async () => { throw new DOMException('gone', 'NotFoundError'); };
	for (const file of [{ getFile: gone }, { getFile: async () => ({ text: gone }) }]) {
		Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => ({ getFileHandle: async () => file }) } });
		await expect(recipeJournal.read()).rejects.toThrow('gone');
	}
});
