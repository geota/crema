/**
 * Bag photos across devices. Each device names a bag's photo its own way
 * (Android's `file:bean-image:<id>`, a web bag editor's `…#<draft>`), so a
 * restore points the bag at the photo it stored here, never at what the file
 * says. The photo then shows, goes into the next backup, and is deleted with
 * its bag.
 */
import 'fake-indexeddb/auto';
import { Blob as NodeBlob } from 'node:buffer';
import { readFileSync } from 'node:fs';
import { strFromU8, unzipSync, zipSync } from 'fflate';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { beanImageDraftRefFor, beanImageRefFor, blankBean, getBeanImageStore, getBeanStore } from '#lib/bean/index.js';
import { repairRestoredPhotos } from '#lib/restore/boot.js';
import { planNow, prepareBackup } from '#lib/restore/engine.js';
import { buildBackupZip, restoreBackupData } from './index';

// jsdom's Blob doesn't survive fake-indexeddb's structured clone; Node's does.
vi.stubGlobal('Blob', NodeBlob);

const ID = 'bean:android-1';
const PHOTO = new Uint8Array([0xff, 0xd8, 1, 2, 3]);
const library = getBeanStore();
const images = getBeanImageStore();

/** A backup whose bag {@link ID} names its photo as `imageRef`, with `photo` in it, or without. */
function backupZip(imageRef: string, photo: Uint8Array | null = PHOTO): Uint8Array {
	const lines = readFileSync('../core/de1-domain/tests/fixtures/backup/android-backup.crema.jsonl', 'utf8')
		.trimEnd()
		.split('\n')
		.map((l) => JSON.parse(l) as Record<string, unknown>)
		.map((row) => JSON.stringify(row.id === ID ? { ...row, imageRef } : row));
	return zipSync({
		'backup.jsonl': new TextEncoder().encode(lines.join('\n')),
		...(photo ? { [`images/${ID}`]: photo } : {})
	});
}

const bytesOf = async (blob: Blob | null) => (blob ? new Uint8Array(await blob.arrayBuffer()) : null);
const shown = async () => {
	const ref = library.getBean(ID)!.imageRef;
	return ref ? bytesOf(await images.get(ref)) : null;
};
const settled = async () => {
	for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 5));
};
/** Restore as the person does: see the plan, and say yes. */
async function restore(zip: Uint8Array, mode: 'merge' | 'wipe'): Promise<void> {
	const confirmed = await planNow(prepareBackup(zip, 'a backup'), mode);
	expect((await restoreBackupData(zip, mode, { confirmed })).outcome.kind).toBe('done');
}
const OLD = new Uint8Array([0xff, 0xd8, 9]);
const own = beanImageRefFor(ID);
const ANDROID = `file:bean-image:${ID}`;

/** A bag here, pointing at `imageRef`, and the photos stored under these keys. */
async function bagHere(imageRef: string | null, stored: Record<string, Uint8Array>, id = ID): Promise<void> {
	for (const [key, bytes] of Object.entries(stored)) await images.put(key, new Blob([bytes as BlobPart]));
	library.upsertBean({ ...blankBean(id), name: id, imageRef });
}

beforeEach(async () => {
	localStorage.clear();
	library.clearAll();
	for (const k of await images.keys()) await images.delete(k);
});

describe.each([
	['Android', ANDROID],
	['another browser, picked in the bag editor', beanImageDraftRefFor(ID)],
	['a file naming another bag’s photo', beanImageRefFor('bean:other')]
])('a bag photo from %s', (_, ref) => {
	beforeEach(() => bagHere(beanImageRefFor('bean:other'), { [beanImageRefFor('bean:other')]: OLD }, 'bean:other'));

	it.each(['merge', 'wipe'] as const)('%s: shows, and the next backup holds it and names it as every web version does', async (mode) => {
		await restore(backupZip(ref), mode);
		expect(await shown()).toEqual(PHOTO);

		const built = unzipSync((await buildBackupZip())!.zip);
		expect(built[`images/${ID}`]).toEqual(PHOTO);
		const row = strFromU8(built['backup.jsonl'])
			.split('\n')
			.filter(Boolean)
			.map((l) => JSON.parse(l) as Record<string, unknown>)
			.find((r) => r.id === ID);
		expect(row?.imageRef).toBe(own);
	});

	it('goes with its bag when deleted', async () => {
		await restore(backupZip(ref), 'merge');
		library.deleteBean(ID);
		await settled();
		expect(await images.keys()).toEqual([beanImageRefFor('bean:other')]);
	});
});

describe('a backup that names a photo it doesn’t contain', () => {
	const draft = beanImageDraftRefFor(ID);

	it.each([ANDROID, draft, own])('Replace doesn’t show the older one here (%s)', async (ref) => {
		await bagHere(own, { [own]: OLD });
		await restore(backupZip(ref, null), 'wipe');
		expect(library.getBean(ID)).not.toBeNull();
		expect(await shown()).toBeNull();
		await repairRestoredPhotos();
		expect(await shown(), 'nor after the next start').toBeNull();
		expect(unzipSync((await buildBackupZip())!.zip)[`images/${ID}`]).toBeUndefined();
	});

	it('Merge keeps the photo here', async () => {
		await bagHere(draft, { [draft]: OLD });
		await restore(backupZip(ANDROID, null), 'merge');
		expect(await shown()).toEqual(OLD);
	});

	it('a bag it adds never shows another bag’s, and a later Merge brings its photo', async () => {
		const other = beanImageRefFor('bean:other');
		await bagHere(other, { [other]: OLD }, 'bean:other');
		await restore(backupZip(other, null), 'merge');
		expect(await shown()).toBeNull();
		await restore(backupZip(ANDROID), 'merge');
		expect(await shown()).toEqual(PHOTO);
	});
});

it('Merge keeps a photo picked here over the backup’s', async () => {
	const draft = beanImageDraftRefFor(ID);
	await bagHere(draft, { [draft]: OLD });
	await restore(backupZip(ANDROID), 'merge');
	expect(await shown()).toEqual(OLD);
});

describe('a bag restored by an earlier version', () => {
	it('gets its photo back at the next start, without counting as edited', async () => {
		await bagHere(ANDROID, { [own]: PHOTO });
		const before = library.getBean(ID)!;
		expect(await repairRestoredPhotos()).toBe(1);
		expect(library.getBean(ID)).toEqual({ ...before, imageRef: own });
		expect(await shown()).toEqual(PHOTO);
		expect(await repairRestoredPhotos(), 'once').toBe(0);
	});

	it.each([
		['its photo was removed', null, { [own]: OLD }],
		['its reference could be this browser’s', beanImageDraftRefFor(ID), { [own]: OLD }],
		['its own reference finds a photo', ANDROID, { [ANDROID]: PHOTO, [own]: OLD }],
		['there is no photo here', ANDROID, {}]
	])('is left as it is when %s', async (_, ref, stored) => {
		await bagHere(ref, stored);
		const before = library.getBean(ID);
		expect(await repairRestoredPhotos()).toBe(0);
		expect(library.getBean(ID)).toEqual(before);
	});

	it('waits for the next start when the photos can’t be read', async () => {
		await bagHere(ANDROID, { [own]: PHOTO });
		const keys = vi.spyOn(images, 'keys').mockRejectedValueOnce(new Error('no storage'));
		expect(await repairRestoredPhotos()).toBe(0);
		expect(library.getBean(ID)!.imageRef).toBe(ANDROID);
		keys.mockRestore();
		expect(await repairRestoredPhotos()).toBe(1);
	});
});
