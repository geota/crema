import { afterEach, expect, test } from 'vitest';
import { recipeJournal, type CaptureItem } from './recipe-capture.js';

const originalStorage = Object.getOwnPropertyDescriptor(navigator, 'storage');
afterEach(() => {
	if (originalStorage) Object.defineProperty(navigator, 'storage', originalStorage);
	else Reflect.deleteProperty(navigator, 'storage');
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

test('atomic replacement and exact retirement preserve the original item', async () => {
	const fs = opfs();
	await expect(recipeJournal.read()).resolves.toBeNull();
	fs.fail(true);
	await expect(recipeJournal.save(item)).rejects.toThrow('failed close');
	await expect(recipeJournal.read()).resolves.toBeNull();
	fs.fail(false);
	await recipeJournal.save(item);
	await expect(recipeJournal.read()).resolves.toEqual(item);
	await recipeJournal.save(item);
	await expect(recipeJournal.save({ ...item, atMs: 1001 })).rejects.toThrow('Unresolved');
	await expect(recipeJournal.retire({ ...item, atMs: 1001 })).rejects.toThrow('changed');
	expect(fs.text).toEqual(JSON.stringify(item));
	await recipeJournal.retire(item);
	await expect(recipeJournal.read()).resolves.toBeNull();
});

test('unreadable journal is never replaced by a new capture', async () => {
	const fs = opfs();
	fs.text = '{broken';
	await expect(recipeJournal.read()).rejects.toThrow();
	await expect(recipeJournal.save(item)).rejects.toThrow();
	expect(fs.text).toBe('{broken');
});
