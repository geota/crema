/**
 * The bean-library archives through the web shell (#612, #613): the export
 * goldens the core pins (`core/de1-domain/tests/fixtures/archives/`) replayed
 * through the shell's export and its zip writer, round trips back through the
 * import, the same archive imported twice, and damaged, partial and older
 * files. The rules themselves are the core's (`archive_plan.rs`, and the
 * shared conformance vectors).
 */

import { beforeAll, describe, expect, it } from 'vitest';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { strFromU8, strToU8, unzipSync, zipSync } from 'fflate';
import { initTestWasm } from '#lib/testing/test-init.js';
import { addZipEntry } from '#lib/utils/zip.js';
import { ArchiveFormat } from '#lib/core/crema-core.js';
import type { StoredShot } from '#lib/history/index.js';
import type { Bean, Roaster } from './model';
import type { Grinder } from './grinder';
import { archiveFormat, buildBeanconquerorArchive, buildCremaLibraryArchive, type PhotoReader } from './export';
import {
	ArchiveRefused,
	commitArchive,
	historyShotKeys,
	planArchiveApply,
	readArchiveFiles,
	type ArchiveTarget,
	type ReadArchive
} from './archive-import';
import type { HistoryReads, Query } from '#lib/history/reads.svelte.js';
import type { P3Rows } from '#lib/history/p3-rows.js';
import { DELETED_SHOTS_KEY, DELETED_SHOT_PREFIX, recordDeletedShots } from '#lib/history/deleted-shots.js';

/** Forget every deleted shot: the earlier single list and the entries. */
function clearDeletedShots(): void {
	localStorage.removeItem(DELETED_SHOTS_KEY);
	for (let i = localStorage.length - 1; i >= 0; i--) {
		const k = localStorage.key(i);
		if (k?.startsWith(DELETED_SHOT_PREFIX)) localStorage.removeItem(k);
	}
}

beforeAll(async () => {
	await initTestWasm();
});

const FIXTURES = resolve(process.cwd(), '../core/de1-domain/tests/fixtures');
const fixture = (path: string): string => readFileSync(resolve(FIXTURES, path), 'utf8');

interface Library {
	nowMs: number;
	cremaVersion: string;
	photoBeanIds: string[];
	beans: Bean[];
	roasters: Roaster[];
	grinders: Grinder[];
	shots: StoredShot[];
}
const lib = (): Library => JSON.parse(fixture('archives/library.json')) as Library;

/** The fixture's photos: bytes naming their bag, for the listed bags. */
const reader = (l: Library): PhotoReader => async (bean) =>
	l.photoBeanIds.includes(bean.id) ? strToU8(`photo of ${bean.id}`) : null;

function golden(file: string): { entries: string[]; main: unknown } {
	return JSON.parse(fixture(`archives/${file}`));
}

async function bcZip(l = lib()): Promise<Uint8Array> {
	return buildBeanconquerorArchive(l.beans, l.roasters, l.shots, reader(l), l.nowMs);
}

async function cremaZip(l = lib()): Promise<Uint8Array> {
	return buildCremaLibraryArchive(l.beans, l.roasters, l.cremaVersion, l.grinders, reader(l), l.nowMs);
}

const file = (bytes: Uint8Array | string, name: string): File =>
	new File([typeof bytes === 'string' ? bytes : new Uint8Array(bytes)], name);

describe('export goldens', () => {
	it('the Beanconqueror archive matches the core golden', async () => {
		const entries = unzipSync(await bcZip());
		const want = golden('beanconqueror.golden.json');
		expect(Object.keys(entries)).toEqual(want.entries);
		expect(JSON.parse(strFromU8(entries['Beanconqueror.json']))).toEqual(want.main);
		expect(strFromU8(entries['photo_a.jpg'])).toBe('photo of bean:a');
		expect(strFromU8(entries['photo_bc-b.jpg'])).toBe('photo of bean:b');
	});

	it('the Crema library archive matches the core golden', async () => {
		const entries = unzipSync(await cremaZip());
		const want = golden('crema-library.golden.json');
		expect(Object.keys(entries)).toEqual(want.entries);
		const lines = strFromU8(entries['crema.jsonl']).trimEnd().split('\n').map((l) => JSON.parse(l));
		expect(lines).toEqual(want.main);
		expect(strFromU8(entries['images/bean:a'])).toBe('photo of bean:a');
	});

	it('a minted photo name takes its photo’s type, and the photo is stored as it is (#704)', async () => {
		const l = lib();
		const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 1, 2, 3]);
		const zip = await buildBeanconquerorArchive(l.beans, l.roasters, l.shots, async (b) => (b.id === 'bean:a' ? png : null), l.nowMs);
		const entries = unzipSync(zip);
		expect(Object.keys(entries)).toEqual(['Beanconqueror.json', 'photo_a.png']);
		expect(Array.from(entries['photo_a.png'])).toEqual(Array.from(png));
		expect(strFromU8(entries['Beanconqueror.json'])).toContain('photo_a.png');
	});

	it('a photo this device can no longer read is left out, and not named', async () => {
		const l = lib();
		l.photoBeanIds = ['bean:b'];
		const entries = unzipSync(await bcZip(l));
		expect(Object.keys(entries)).toEqual(['Beanconqueror.json', 'photo_bc-b.jpg']);
		const main = JSON.parse(strFromU8(entries['Beanconqueror.json']));
		expect(main.BEANS[0].attachments).toEqual([]);
	});

	it('the file names and labels are the core’s', () => {
		expect(archiveFormat(ArchiveFormat.CremaLibrary)).toMatchObject({
			label: 'Crema library (.zip)',
			fileStem: 'crema-library',
			fileExtension: '.crema.zip'
		});
		expect(archiveFormat(ArchiveFormat.Beanconqueror).detail).toContain('brews and photos');
	});
});

describe('a stashed photo name is never trusted (#704)', () => {
	it('a bag stashing Beanconqueror.json, a chunk name or notes.txt gets a minted photo, and the main file stays whole', async () => {
		const l = lib();
		const stash = (name: string) => ({ beanconqueror: { photo_filenames: [name] } });
		l.beans[0] = { ...l.beans[0], metadata: stash('Beanconqueror.json') };
		l.beans[1] = { ...l.beans[1], metadata: stash('Beanconqueror_Brews_2.json') };
		l.beans[2] = { ...l.beans[2], imageRef: 'img:c', metadata: stash('notes.txt') };
		l.photoBeanIds = ['bean:a', 'bean:b', 'bean:c'];
		const entries = unzipSync(await bcZip(l));
		expect(Object.keys(entries)).toEqual(['Beanconqueror.json', 'photo_a.jpg', 'photo_b.jpg', 'photo_c.jpg']);
		const main = JSON.parse(strFromU8(entries['Beanconqueror.json']));
		expect(main.BEANS.map((b: { attachments: string[] }) => b.attachments)).toEqual([
			['photo_a.jpg'],
			['photo_b.jpg'],
			['photo_c.jpg']
		]);
	});

	it('the zip writer refuses a second entry of one name', () => {
		const entries = {};
		addZipEntry(entries, 'Beanconqueror.json', strToU8('{}'));
		expect(() => addZipEntry(entries, 'Beanconqueror.json', strToU8('photo'))).toThrow(/already holds Beanconqueror\.json/);
	});
});

describe('the web archives Android imports', () => {
	// `core/de1-domain/tests/fixtures/archives/web-*.zip`, read by Android's
	// `BeanArchiveTest` (#613: "import web's zip on Android"). Regenerate with
	// `CREMA_REGEN_ARCHIVE_FIXTURES=1 pnpm vitest run src/lib/bean/archive.vitest.ts`.
	const committed = (name: string) => unzipSync(new Uint8Array(readFileSync(resolve(FIXTURES, `archives/${name}`))));

	it('regenerates them when asked', async () => {
		if (process.env.CREMA_REGEN_ARCHIVE_FIXTURES !== '1') return;
		writeFileSync(resolve(FIXTURES, 'archives/web-library.crema.zip'), await cremaZip());
		writeFileSync(resolve(FIXTURES, 'archives/web-beanconqueror.zip'), await bcZip());
	});

	it('the committed ones hold what the web export writes now', async () => {
		for (const [name, made] of [
			['web-library.crema.zip', await cremaZip()],
			['web-beanconqueror.zip', await bcZip()]
		] as const) {
			const want = unzipSync(made);
			const got = committed(name);
			expect(Object.keys(got)).toEqual(Object.keys(want));
			for (const k of Object.keys(want)) expect(strFromU8(got[k])).toBe(strFromU8(want[k]));
		}
	});
});

/** A history row as the reads see it. */
type Row = { id: string; completedAt: number; bean: { name: string } | null; deletedAt: number | null };

/** A shell's stores behind the real import path: preview, then commit. */
class Shell implements ArchiveTarget {
	beans: Bean[] = [];
	roasters: Roaster[] = [];
	grinders: Grinder[] = [];
	history: Row[] = [];
	photos = new Map<string, string>();

	/** The history reads, answering from these rows as the P3 store would. */
	reads = {
		answer: async <T,>(q: Query<T>): Promise<T> =>
			q.p3({
				live: this.history.filter((r) => r.deletedAt == null),
				raw: this.history
			} as unknown as P3Rows)
	};

	rows() {
		return { beans: this.beans, roasters: this.roasters, grinders: this.grinders };
	}
	shotKeys() {
		return historyShotKeys(this.reads as unknown as HistoryReads);
	}
	writeRecords(grinders: Grinder[], beans: Bean[], roasters: Roaster[]) {
		this.grinders = [...this.grinders.filter((g) => !grinders.some((x) => x.id === g.id)), ...grinders];
		this.beans = [...this.beans.filter((b) => !beans.some((x) => x.id === b.id)), ...beans];
		this.roasters = [...this.roasters.filter((r) => !roasters.some((x) => x.id === r.id)), ...roasters];
	}
	insertShots(shots: StoredShot[]) {
		for (const s of shots) this.history.push({ id: s.id, completedAt: s.completedAt, bean: s.bean ? { name: s.bean.name } : null, deletedAt: null });
		return { kept: shots.length, dropped: 0 };
	}
	async storePhoto(beanId: string, bytes: Blob) {
		this.photos.set(beanId, strFromU8(new Uint8Array(await bytes.arrayBuffer())));
		this.beans = this.beans.map((b) => (b.id === beanId ? { ...b, imageRef: `img:${b.id}` } : b));
	}

	async read(files: File[]): Promise<ReadArchive> {
		return readArchiveFiles(files, 1_795_000_000_000);
	}
	async preview(read: ReadArchive) {
		return planArchiveApply(read, this.rows(), await this.shotKeys());
	}
	async import(files: File[]) {
		const out = await commitArchive(await this.read(files), this);
		return {
			newBeans: out.beansImported,
			updatedBeans: out.beansUpdated,
			shots: out.shotsImported,
			photos: out.photosStored
		};
	}
}

describe('archive directory limits', () => {
	it('refuses more than 20000 entries even when most are not imported', async () => {
		const entries = unzipSync(await cremaZip());
		const count = 20_001 - Object.keys(entries).length;
		for (let i = 0; i < count; i++) entries[`unused/${i}.txt`] = new Uint8Array();
		const zip = file(zipSync(entries, { level: 0 }), 'crema-library.crema.zip');
		await expect(readArchiveFiles([zip], lib().nowMs)).rejects.toThrow(
			'The archive lists more than 20000 files and folders, too many to import.'
		);
	});
});

describe('round trips and re-imports', () => {
	it('a Beanconqueror archive imports back with its brews and photos, and only once', async () => {
		const shell = new Shell();
		const zip = file(await bcZip(), 'crema-to-beanconqueror.zip');
		expect(await shell.import([zip])).toEqual({ newBeans: 3, updatedBeans: 0, shots: 2, photos: 2 });
		expect(shell.photos.get('bean:a')).toBe('photo of bean:a');
		expect(shell.photos.get('bean:b')).toBe('photo of bean:b');
		expect(await shell.import([zip])).toEqual({ newBeans: 0, updatedBeans: 0, shots: 0, photos: 0 });
		expect(shell.beans).toHaveLength(3);
		expect(shell.history).toHaveLength(2);
	});

	it('a Crema library archive imports back whole, and only once', async () => {
		const shell = new Shell();
		const zip = file(await cremaZip(), 'crema-library.crema.zip');
		expect(await shell.import([zip])).toEqual({ newBeans: 3, updatedBeans: 0, shots: 0, photos: 2 });
		const l = lib();
		expect(shell.beans.find((b) => b.id === 'bean:a')?.tags).toEqual(l.beans[0].tags);
		expect(shell.grinders.map((g) => g.id)).toEqual(['grinder:niche']);
		expect(shell.photos.get('bean:b')).toBe('photo of bean:b');
		expect(await shell.import([zip])).toEqual({ newBeans: 0, updatedBeans: 0, shots: 0, photos: 0 });
	});
});

describe('what is already here', () => {
	it('a Beanconqueror export imported back where its shots are adds no shots', async () => {
		const l = lib();
		const shell = new Shell();
		// The exporting device's shots, with their milliseconds.
		shell.history = l.shots.map((s) => ({ id: s.id, completedAt: s.completedAt, bean: s.bean ? { name: s.bean.name } : null, deletedAt: s.deletedAt ?? null }));
		expect(shell.history.every((r) => r.completedAt % 1000 !== 0)).toBe(true);
		const out = await shell.import([file(await bcZip(l), 'crema-to-beanconqueror.zip')]);
		expect(out.shots).toBe(0);
	});

	it('a shot deleted here stays deleted when the same file is imported again', async () => {
		const shell = new Shell();
		const zip = file(await bcZip(), 'crema-to-beanconqueror.zip');
		await shell.import([zip]);
		const gone = shell.history[0];
		gone.deletedAt = 1_796_000_000_000; // deleting keeps the row as a tombstone
		// Counted as deleted, not as already imported (#729).
		expect(await shell.preview(await shell.read([zip]))).toMatchObject({ shotDuplicates: 1, shotsDeleted: 1 });
		expect(await shell.import([zip])).toMatchObject({ shots: 0 });
		expect(shell.history.filter((r) => r.deletedAt == null)).toHaveLength(1);
	});

	it('a shot removed outright stays deleted: the ledger keeps its key (#723)', async () => {
		clearDeletedShots();
		const shell = new Shell();
		const zip = file(await bcZip(), 'crema-to-beanconqueror.zip');
		await shell.import([zip]);
		const gone = shell.history.shift()!; // never uploaded: no row is left
		recordDeletedShots([{ completedAt: gone.completedAt, beanName: gone.bean?.name ?? undefined }]);
		expect(await shell.preview(await shell.read([zip]))).toMatchObject({ shotDuplicates: 1, shotsDeleted: 1 });
		expect(await shell.import([zip])).toMatchObject({ shots: 0 });
		expect(shell.history).toHaveLength(1);
		// Without the ledger it would come back.
		clearDeletedShots();
		expect(await shell.import([zip])).toMatchObject({ shots: 1 });
	});

	it('says when Beanconqueror barista-mode brews are left out (#704)', async () => {
		const shell = new Shell();
		const zip = await bcZip();
		expect((await shell.read([file(zip, 'bc.zip')])).baristaModeSkipped).toBe(false);
		const entries = unzipSync(zip);
		entries['Beanconqueror_Baristamode_1.json'] = strToU8('[]');
		expect((await shell.read([file(zipSync(entries), 'bc.zip')])).baristaModeSkipped).toBe(true);
	});

	it('a bag edited between the preview and the confirm keeps the edit', async () => {
		const shell = new Shell();
		await shell.import([file(await cremaZip(), 'v1.crema.zip')]);
		// A newer copy of bag a in the file…
		const l = lib();
		l.beans[0] = { ...l.beans[0], name: 'Halo (from file)', updatedAt: l.beans[0].updatedAt + 10 };
		const read = await shell.read([file(await cremaZip(l), 'v2.crema.zip')]);
		expect((await shell.preview(read)).merge.updatedBeans.map((b) => b.id)).toEqual(['bean:a']);
		// …but bag a is edited here before Import is pressed.
		shell.beans = shell.beans.map((b) =>
			b.id === 'bean:a' ? { ...b, remaining: 42, updatedAt: l.beans[0].updatedAt + 20 } : b
		);
		const out = await commitArchive(read, shell);
		expect(out.beansUpdated).toBe(0);
		const a = shell.beans.find((b) => b.id === 'bean:a');
		expect(a?.remaining).toBe(42);
		expect(a?.name).toBe('Halo Hambela');
	});
});

describe('damaged, partial and older files', () => {
	const refused = async (files: File[], message: RegExp) => {
		const p = readArchiveFiles(files, 1);
		await expect(p).rejects.toBeInstanceOf(ArchiveRefused);
		await expect(p).rejects.toThrow(message);
	};

	it('refuses a file that is not a zip', async () => {
		await refused([file(new Uint8Array([1, 2, 3, 4, 5]), 'x.zip')], /isn't a readable zip/);
	});

	it('refuses a zip with no main file, or a full backup', async () => {
		await refused([file(zipSync({ 'images/bean:a': strToU8('x') }), 'x.zip')], /no crema\.jsonl or Beanconqueror\.json/);
		await refused([file(zipSync({ 'backup.jsonl': strToU8('{}') }), 'b.crema.zip')], /full Crema backup/);
	});

	it('refuses a library cut short, whole', async () => {
		const entries = unzipSync(await cremaZip());
		const lines = strFromU8(entries['crema.jsonl']).trimEnd().split('\n');
		const cut = zipSync({ ...entries, 'crema.jsonl': strToU8(lines.slice(0, -1).join('\n')) });
		await refused([file(cut, 'cut.crema.zip')], /lists 3 bags but holds 2/);
	});

	it('refuses a Beanconqueror archive missing a chunk', async () => {
		const zip = zipSync({
			'Beanconqueror.json': strToU8('{"BEANS":[]}'),
			'Beanconqueror_Beans_1.json': strToU8('[]'),
			'Beanconqueror_Beans_3.json': strToU8('[]')
		});
		await refused([file(zip, 'bc.zip')], /Beanconqueror_Beans_2\.json is missing/);
	});

	it('a dropped .jsonl wins over a zip, and two zips are refused (the core picks)', async () => {
		const shell = new Shell();
		const text = fixture('beans/android-beans.crema.jsonl');
		const out = await shell.import([file(await bcZip(), 'bc.zip'), file(text, 'crema-beans.crema.jsonl')]);
		expect(out).toMatchObject({ newBeans: 2, shots: 0 });
		await refused([file(await bcZip(), 'a.zip'), file(await cremaZip(), 'b.zip')], /Pick one archive/);
	});

	it('a photo dropped beside a Beanconqueror zip binds when the zip lacks it', async () => {
		const l = lib();
		l.photoBeanIds = ['bean:b']; // the zip carries only b's photo
		const shell = new Shell();
		const out = await shell.import([
			file(await bcZip(l), 'bc.zip'),
			file(strToU8('beside the zip'), 'photo_bc-b.jpg'),
			file(strToU8('a, beside'), 'photo_a.jpg')
		]);
		expect(out.photos).toBe(1); // bag a's attachments are empty (its photo wasn't held), so only b binds
		expect(shell.photos.get('bean:b')).toBe('photo of bean:b'); // the zip's own wins over the sibling
	});

	it('reads an older Android .crema.jsonl', async () => {
		const shell = new Shell();
		const text = fixture('beans/android-beans.crema.jsonl');
		expect(await shell.import([file(text, 'crema-beans.crema.jsonl')])).toMatchObject({ newBeans: 2 });
	});

	it('reads extracted Beanconqueror files with the photos dropped beside them', async () => {
		const main = JSON.parse(strFromU8(unzipSync(await bcZip())['Beanconqueror.json']));
		const shell = new Shell();
		const out = await shell.import([
			file(JSON.stringify(main), 'Beanconqueror.json'),
			file(strToU8('dropped photo'), 'photo_a.jpg')
		]);
		expect(out).toMatchObject({ newBeans: 3, shots: 2, photos: 1 });
		expect(shell.photos.get('bean:a')).toBe('dropped photo');
	});
});
