/** Which file is the history (#1343): the records, the higher pair, and what can't be told. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { findHistory, isNewer, NoPrivateFiles, opfsRecords, parsePublishedName, publishHistory, publishedName, readRecords } from './authority.js';
import { doneRecordText } from './marker.js';
import { MARKER_KEY } from './names.js';
import { FakeRecords, FakeStorage } from './test-kit.js';

const id = (poolGeneration: number, generation: number) => ({ poolGeneration, generation });
const at = (folder: number, file: number) => `.crema-history-at-${folder}-${file}`;

function setup(o: { marker?: [number, number] | 'pending'; names?: string[]; done?: [number, number] | string; unreadable?: boolean; badNames?: Error; badDone?: Error }) {
	const storage = new FakeStorage();
	if (o.marker === 'pending') storage.setItem(MARKER_KEY, JSON.stringify({ state: 'pending', failures: 1, nextTryAt: 0 }));
	else if (o.marker) storage.setItem(MARKER_KEY, JSON.stringify({ state: 'done', ...id(...o.marker), at: 1 }));
	const records = new FakeRecords();
	records.published = new Set(o.names);
	if (typeof o.done === 'string') records.text = o.done;
	else if (o.done) records.text = doneRecordText({ ...id(...o.done), at: 1 });
	if (o.unreadable) records.unreadable = new DOMException('broken', 'InvalidStateError');
	records.badNames = o.badNames ?? null;
	records.badDone = o.badDone ?? null;
	return { storage, records };
}

describe('published names', () => {
	it('hold the folder and the file, and nothing else reads as one', () => {
		for (const x of [id(0, 0), id(0, 3), id(12, 0), id(4_294_967_295, 999_999)]) expect(parsePublishedName(publishedName(x))).toEqual(x);
		for (const name of ['.crema-history-done.json', '.crema-history-db-2', at(0, 0) + '.crswap', '.crema-history-at-1', '.crema-history-at-01-2', '.crema-history-at--1-2', at(0, 1_000_000), at(4_294_967_296, 0)]) {
			expect(parsePublishedName(name), name).toBeNull();
		}
	});
	it('a later folder is newer whatever its file', () => {
		expect(isNewer(id(1, 0), id(0, 9))).toBe(true);
		expect(isNewer(id(0, 9), id(1, 0))).toBe(false);
		expect(isNewer(id(1, 2), id(1, 1))).toBe(true);
		expect(isNewer(id(1, 1), id(1, 1))).toBe(false);
	});
});

describe('findHistory', () => {
	const broken = new DOMException('broken', 'InvalidStateError');
	const noFiles = new NoPrivateFiles('UnknownError');
	it.each([
		['a marker alone', { marker: [0, 1] }, { kind: 'history', id: id(0, 1), by: 'marker' }],
		['a stale marker and a newer name', { marker: [0, 0], names: [at(0, 0), at(0, 1)] }, { kind: 'history', id: id(0, 1), by: 'durable' }],
		['a newer marker, from an older build whose record failed', { marker: [0, 2], names: [at(0, 1)] }, { kind: 'history', id: id(0, 2), by: 'marker' }],
		['an older build’s done-record, past the names', { marker: [0, 1], names: [at(0, 1)], done: [0, 2] }, { kind: 'history', id: id(0, 2), by: 'durable' }],
		['a repaired folder over a higher file in the old one', { marker: [0, 5], names: [at(0, 5), at(1, 0)] }, { kind: 'history', id: id(1, 0), by: 'durable' }],
		['a name with no marker', { names: [at(1, 2)] }, { kind: 'history', id: id(1, 2), by: 'durable' }],
		['a name over a marker still pending', { marker: 'pending', names: [at(0, 0)] }, { kind: 'history', id: id(0, 0), by: 'durable' }],
		['a done-record cut short, and a name', { names: [at(0, 1)], done: '{"v":1' }, { kind: 'history', id: id(0, 1), by: 'durable' }],
		['a done-record cut short alone', { done: '{"v":1' }, { kind: 'search' }],
		['nothing', {}, { kind: 'none' }],
		['folders and files nothing names', { names: ['.crema-history-db-1', '.crema-history-db-2'] }, { kind: 'none' }],
		['unreadable records and a marker', { marker: [0, 1], unreadable: true }, { kind: 'unknown', error: 'InvalidStateError', known: id(0, 1) }],
		['unreadable records alone', { unreadable: true }, { kind: 'unknown', error: 'InvalidStateError', known: null }],
		['a name, and a done-record that can’t be read', { names: [at(0, 1)], badDone: broken }, { kind: 'unknown', error: 'InvalidStateError', known: id(0, 1) }],
		['a done-record, and names that can’t be read', { done: [0, 1], badNames: broken }, { kind: 'unknown', error: 'InvalidStateError', known: id(0, 1) }],
		['a name over an older marker, and a done-record that can’t be read', { marker: [0, 0], names: [at(0, 1)], badDone: broken }, { kind: 'unknown', error: 'InvalidStateError', known: id(0, 1) }],
		['a name, and then no private file system', { names: [at(0, 1)], badDone: noFiles }, { kind: 'unknown', error: 'UnknownError', known: id(0, 1) }],
		['no private file system, and then a done-record', { done: [0, 1], badNames: noFiles }, { kind: 'unknown', error: 'UnknownError', known: id(0, 1) }],
		['no names, and then no private file system', { badDone: noFiles }, { kind: 'unknown', error: 'UnknownError', known: null }],
		['no private file system at both reads', { badNames: noFiles, badDone: noFiles }, { kind: 'noFiles', error: 'UnknownError' }]
	] as [string, Parameters<typeof setup>[0], unknown][])('%s', async (_, o, want) => {
		const { storage, records } = setup(o);
		expect(await findHistory(storage, records)).toEqual(want);
	});
});

describe('no private file system, or one that can’t be read', () => {
	afterEach(() => vi.unstubAllGlobals());
	const withRoot = (getDirectory: () => Promise<unknown>) => vi.stubGlobal('navigator', { storage: { getDirectory } });
	const fails = (name: string) => () => Promise.reject(new DOMException('no', name));

	it.each(['SecurityError', 'UnknownError'])('getDirectory refused with %s: none here, unless a marker names a history', async (name) => {
		withRoot(fails(name));
		expect(await findHistory(new FakeStorage(), opfsRecords())).toEqual({ kind: 'noFiles', error: name });
		expect(await findHistory(setup({ marker: [0, 1] }).storage, opfsRecords())).toEqual({ kind: 'unknown', error: name, known: id(0, 1) });
	});
	it('getDirectory failed another way: can’t tell', async () => {
		withRoot(fails('InvalidStateError'));
		expect(await findHistory(new FakeStorage(), opfsRecords())).toMatchObject({ kind: 'unknown', known: null });
	});
	it.each(['SecurityError', 'UnknownError'])('a read refused with %s once the file system answered: can’t tell', async (name) => {
		withRoot(async () => ({ keys: async function* () { throw new DOMException('no', name); } }));
		expect(await findHistory(new FakeStorage(), opfsRecords())).toEqual({ kind: 'unknown', error: name, known: null });
	});
});

describe('publishHistory', () => {
	it('adds a name and keeps the older ones, then the done-record for older builds', async () => {
		const { records } = setup({ names: [at(0, 0)], done: [0, 0] });
		await publishHistory(records, id(0, 1), 5);
		expect([...records.published]).toEqual([at(0, 0), at(0, 1)]);
		expect(records.text).toBe(doneRecordText({ ...id(0, 1), at: 5 }));
	});
	it('throws, and leaves the done-record, when the name can’t be saved', async () => {
		const { records } = setup({ done: [0, 0] });
		records.failNames = 1;
		await expect(publishHistory(records, id(0, 1), 5)).rejects.toThrow();
		expect(records.text).toBe(doneRecordText({ ...id(0, 0), at: 1 }));
	});
	it('stands when only the done-record can’t be saved', async () => {
		const { records } = setup({});
		records.failDone = 1;
		await publishHistory(records, id(0, 1), 5);
		expect((await readRecords(records)) as object).toMatchObject({ top: id(0, 1) });
	});
	it('writes nothing that is there already', async () => {
		const { records } = setup({ names: [at(0, 1)], done: [0, 1] });
		records.failNames = records.failDone = 1;
		await publishHistory(records, id(0, 1), 5, { known: await readRecords(records) });
		expect([records.failNames, records.failDone]).toEqual([1, 1]);
	});
});
