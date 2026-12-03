/**
 * The bean-library archives through the web shell (#612, #613): the export
 * goldens the core pins (`core/de1-domain/tests/fixtures/archives/`) replayed
 * through the shell's export and its zip writer, round trips back through the
 * import, the same archive imported twice, and damaged, partial and older
 * files. The rules themselves are the core's (`archive_plan.rs`, and the
 * shared conformance vectors).
 */

import { beforeAll, describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { strFromU8, strToU8, unzipSync, zipSync } from 'fflate';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ArchiveFormat } from '#lib/core/crema-core.js';
import type { StoredShot } from '#lib/history/index.js';
import type { Bean, Roaster } from './model';
import type { Grinder } from './grinder';
import { archiveFormat, buildBeanconquerorArchive, buildCremaLibraryArchive, type PhotoReader } from './export';
import { ArchiveRefused, planArchiveApply, readArchiveFiles, type ShotKeyRow } from './archive-import';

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

/** A shell library the import plans run against, applied as the dialog applies them. */
class Shell {
	beans: Bean[] = [];
	roasters: Roaster[] = [];
	grinders: Grinder[] = [];
	shots: ShotKeyRow[] = [];
	photos = new Map<string, string>();

	async import(files: File[]) {
		const read = await readArchiveFiles(files, 1_795_000_000_000);
		const plan = planArchiveApply(
			read,
			{ beans: this.beans, roasters: this.roasters, grinders: this.grinders },
			this.shots
		);
		for (const b of [...plan.merge.updatedBeans, ...plan.merge.newBeans] as Bean[]) {
			this.beans = [...this.beans.filter((x) => x.id !== b.id), b];
		}
		for (const r of [...plan.merge.updatedRoasters, ...plan.merge.newRoasters] as Roaster[]) {
			this.roasters = [...this.roasters.filter((x) => x.id !== r.id), r];
		}
		this.grinders.push(...((plan.merge.newGrinders ?? []) as Grinder[]));
		for (const s of plan.shots) this.shots.push({ completedAt: s.storedShot.completedAt, beanName: s.beanName });
		for (const bind of plan.photoBinds) {
			const blob = read.photoBytes.get(bind.source);
			if (!blob) throw new Error(`no bytes for ${bind.source}`);
			this.photos.set(bind.beanId, strFromU8(new Uint8Array(await blob.arrayBuffer())));
			this.beans = this.beans.map((b) => (b.id === bind.beanId ? { ...b, imageRef: `img:${b.id}` } : b));
		}
		return {
			newBeans: plan.merge.newBeans.length,
			updatedBeans: plan.merge.updatedBeans.length,
			shots: plan.shots.length,
			shotDuplicates: plan.shotDuplicates,
			photos: plan.photoBinds.length
		};
	}
}

describe('round trips and re-imports', () => {
	it('a Beanconqueror archive imports back with its brews and photos, and only once', async () => {
		const shell = new Shell();
		const zip = file(await bcZip(), 'crema-to-beanconqueror.zip');
		expect(await shell.import([zip])).toEqual({ newBeans: 3, updatedBeans: 0, shots: 2, shotDuplicates: 0, photos: 2 });
		expect(shell.photos.get('bean:a')).toBe('photo of bean:a');
		expect(shell.photos.get('bean:b')).toBe('photo of bean:b');
		expect(await shell.import([zip])).toEqual({ newBeans: 0, updatedBeans: 0, shots: 0, shotDuplicates: 2, photos: 0 });
		expect(shell.beans).toHaveLength(3);
		expect(shell.shots).toHaveLength(2);
	});

	it('a Crema library archive imports back whole, and only once', async () => {
		const shell = new Shell();
		const zip = file(await cremaZip(), 'crema-library.crema.zip');
		expect(await shell.import([zip])).toEqual({ newBeans: 3, updatedBeans: 0, shots: 0, shotDuplicates: 0, photos: 2 });
		const l = lib();
		expect(shell.beans.find((b) => b.id === 'bean:a')?.tags).toEqual(l.beans[0].tags);
		expect(shell.grinders.map((g) => g.id)).toEqual(['grinder:niche']);
		expect(shell.photos.get('bean:b')).toBe('photo of bean:b');
		expect(await shell.import([zip])).toEqual({ newBeans: 0, updatedBeans: 0, shots: 0, shotDuplicates: 0, photos: 0 });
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
