/**
 * Bag photos across devices: a bag keeps the `imageRef` its own device gave it
 * (Android's `file:bean-image:<id>`, or a web bag editor's `…#<draft>`), while
 * a restore puts every photo under the bag's id. The photo must still show, go
 * into the next backup, and be deleted with its bag.
 */
import 'fake-indexeddb/auto';
import { Blob as NodeBlob } from 'node:buffer';
import { readFileSync } from 'node:fs';
import { strFromU8, unzipSync, zipSync } from 'fflate';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { beanImageDraftRefFor, beanImageRefFor, getBeanImageStore, getBeanStore } from '#lib/bean/index.js';
import { buildBackupZip, restoreBackupData } from './index';

// jsdom's Blob doesn't survive fake-indexeddb's structured clone; Node's does.
vi.stubGlobal('Blob', NodeBlob);

const ID = 'bean:android-1';
const PHOTO = new Uint8Array([0xff, 0xd8, 1, 2, 3]);
const library = getBeanStore();
const images = getBeanImageStore();

/** Android's backup of one bag, whose row names its photo as `imageRef`. */
function backupZip(imageRef: string): Uint8Array {
	const lines = readFileSync('../core/de1-domain/tests/fixtures/backup/android-backup.crema.jsonl', 'utf8')
		.trimEnd()
		.split('\n')
		.map((l) => JSON.parse(l) as Record<string, unknown>)
		.map((row) => JSON.stringify(row.id === ID ? { ...row, imageRef } : row));
	return zipSync({ 'backup.jsonl': new TextEncoder().encode(lines.join('\n')), [`images/${ID}`]: PHOTO });
}

const bytesOf = async (blob: Blob | null) => (blob ? new Uint8Array(await blob.arrayBuffer()) : null);
const shown = () => images.get(library.getBean(ID)!.imageRef!).then(bytesOf);

beforeEach(async () => {
	localStorage.clear();
	library.clearAll();
	for (const k of await images.keys()) await images.delete(k);
});

describe.each([
	['Android', `file:bean-image:${ID}`],
	['another browser, picked in the bag editor', beanImageDraftRefFor(ID)]
])('a bag photo from %s', (_, ref) => {
	it('shows, and goes into the next backup under the bag’s id', async () => {
		const { outcome } = await restoreBackupData(backupZip(ref), 'merge');
		expect(outcome.kind).toBe('done');
		expect(await shown()).toEqual(PHOTO);

		const built = unzipSync((await buildBackupZip())!.zip);
		expect(strFromU8(built['backup.jsonl'])).toContain(ID);
		expect(built[`images/${ID}`]).toEqual(PHOTO);
	});
});

describe('a bag already restored from Android', () => {
	const settled = async () => {
		for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 5));
	};

	beforeEach(async () => {
		await restoreBackupData(backupZip(`file:bean-image:${ID}`), 'merge');
		expect(library.getBean(ID)!.imageRef, 'stored as Android wrote it').toBe(`file:bean-image:${ID}`);
	});

	it('takes its photo with it when deleted', async () => {
		library.deleteBean(ID);
		await settled();
		expect(await images.keys()).toEqual([]);
	});

	it('dropping a picked photo never touches the photo it has', async () => {
		const draft = beanImageDraftRefFor(ID);
		await images.put(draft, new Blob(['new']));
		await images.delete(draft);
		await images.delete(draft);
		expect(await images.keys()).toEqual([beanImageRefFor(ID)]);
		expect(await shown()).toEqual(PHOTO);
	});
});
