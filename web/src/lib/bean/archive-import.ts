/**
 * `#lib/bean/archive-import.js` — read a picked or dropped bean-library import
 * (a Crema `.crema.zip` or bare `.jsonl`, a Beanconqueror `.zip` or bare
 * `.json` with its photos) and plan what it changes. Every rule is the core's
 * (`de1_domain::archive_plan`, #612, #613), so Android imports the same file
 * the same way:
 *
 *  1. the read plan picks the entries from the zip's names (or the dropped
 *     files' names) and refuses an archive missing its main file or a chunk;
 *  2. the core reads the records whole, or refuses the file;
 *  3. after the library merge, the core drops the shots already here and says
 *     which bag each photo lands on.
 *
 * A refusal throws {@link ArchiveRefused} before anything is written;
 * {@link commitArchive} plans again against the stores as they stand.
 */

import { strFromU8 } from 'fflate';
import {
	archivePhotoBindsJson,
	archiveReadPlanJson,
	bcArchiveImportJson,
	importedShotPlanJson,
	libraryArchiveImportJson
} from '#lib/wasm/de1_wasm.js';
import {
	ArchiveFormat,
	type ArchiveEntry,
	type ArchivePhoto,
	type ArchivePhotoBinds,
	type ArchiveRead,
	type ArchiveReadPlan,
	type ArchiveRefusal,
	type BeanImportMerge,
	type ImportedShotPlan
} from '#lib/core/crema-core.js';
import {
	assertImportSize,
	ImportTooLargeError,
	listZipEntries,
	readImportBytes,
	readImportText,
	unzipImport
} from '#lib/utils/import-limits.js';
import type { Bean, Roaster } from './model';
import type { Grinder } from './grinder';
import { prepareImportedShot, type CoreImportedShot } from './imported-shot';
import type { StoredShot } from '#lib/history/index.js';
import { everyId, getHistoryReads, rowsNamed, type HistoryReads } from '#lib/history/reads.svelte.js';
import { mergeBeanImport } from './import-merge';
import { deletedShots } from '#lib/history/deleted-shots.js';

/** An import refused whole: nothing of it is applied. */
export class ArchiveRefused extends Error {
	override name = 'ArchiveRefused';
}

/** The core's `ImportPlan` (camelCase), as far as the shell reads it. */
export interface CorePlan {
	readonly beans: Bean[];
	readonly roasters: Roaster[];
	/** Grinder records (#488): a Crema export's, or the names a Beanconqueror file carries. */
	readonly grinders?: Grinder[];
	readonly shots: CoreImportedShot[];
	readonly diagnostics: {
		readonly nonEspressoBrewsSkipped: number;
		/** Non-espresso brews imported as Brew Log rows (issue #10). */
		readonly brewsImportedNonEspresso: number;
		readonly brewsDanglingPreparation: number;
		readonly brewsDanglingBean: number;
		readonly beansImported: number;
		readonly roastersCreated: number;
		readonly shotsImported: number;
		readonly droppedBeanCategories: ReadonlyArray<readonly [string, number]>;
		readonly bagPhotosReferenced: number;
		readonly bagPhotoFilenames: string[];
	};
}

/** The core's `ArchiveImport`. */
interface CoreArchiveImport {
	readonly plan: CorePlan | null;
	readonly photos: ArchivePhoto[];
	readonly unboundPhotos: number;
	readonly refusal: ArchiveRefusal | null;
}

/** A file read whole: its records, and its photos with their bytes. */
export interface ReadArchive {
	readonly format: ArchiveFormat;
	readonly filename: string;
	readonly plan: CorePlan;
	/** Each photo's incoming bag. */
	readonly photos: ArchivePhoto[];
	readonly unboundPhotos: number;
	/** Photo bytes by `ArchivePhoto.source`. */
	readonly photoBytes: ReadonlyMap<string, Blob>;
}

const IMAGE_FILE = /\.(jpe?g|png|webp|heic|gif)$/i;

function isImageFile(f: File): boolean {
	return f.type.startsWith('image/') || IMAGE_FILE.test(f.name);
}

/** A fresh `ArrayBuffer` copy, for a strictly typed `BlobPart`. */
function blobOf(bytes: Uint8Array): Blob {
	const ab = new ArrayBuffer(bytes.byteLength);
	new Uint8Array(ab).set(bytes);
	return new Blob([ab]);
}

function readPlan(names: readonly string[]): ArchiveReadPlan {
	const read = JSON.parse(archiveReadPlanJson(JSON.stringify({ entries: names }))) as ArchiveRead;
	if (read.refusal) throw new ArchiveRefused(read.refusal.message);
	if (!read.plan) throw new ArchiveRefused('Nothing to import in that file.');
	return read.plan;
}

function accepted(out: CoreArchiveImport): CorePlan {
	if (out.refusal) throw new ArchiveRefused(out.refusal.message);
	if (!out.plan) throw new ArchiveRefused('Nothing to import in that file.');
	return out.plan;
}

function libraryImport(entry: string, jsonl: string, imageEntries: ArchiveEntry[]): CoreArchiveImport {
	return JSON.parse(libraryArchiveImportJson(JSON.stringify({ entry, jsonl, imageEntries }))) as CoreArchiveImport;
}

function bcImport(texts: Record<string, string>, photoFiles: string[], nowMs: number): CoreArchiveImport {
	return JSON.parse(bcArchiveImportJson(JSON.stringify({ texts, photoFiles, nowMs }))) as CoreArchiveImport;
}

/** A zip: its names to the read plan, then only the planned entries inflated. */
async function readZip(zip: File, siblings: File[], nowMs: number): Promise<ReadArchive> {
	const bytes = await readImportBytes(zip);
	let names: string[];
	try {
		names = listZipEntries(bytes);
	} catch (e) {
		if (e instanceof ImportTooLargeError) throw e;
		throw new ArchiveRefused(`"${zip.name}" isn't a readable zip archive; nothing was imported.`);
	}
	const plan = readPlan(names);
	const wanted = new Set([
		plan.mainEntry,
		...plan.chunkEntries,
		...plan.imageEntries.map((e) => e.entry),
		...plan.photoEntries
	]);
	let entries: Record<string, Uint8Array>;
	try {
		entries = await unzipImport(bytes, (name) => wanted.has(name));
	} catch (e) {
		if (e instanceof ImportTooLargeError) throw e;
		throw new ArchiveRefused(`"${zip.name}" is damaged and can't be unpacked; nothing was imported.`);
	}
	for (const name of wanted) {
		if (!entries[name]) {
			throw new ArchiveRefused(`"${zip.name}" is damaged: ${name} can't be read; nothing was imported.`);
		}
	}
	const photoBytes = new Map<string, Blob>();
	if (plan.format === ArchiveFormat.CremaLibrary) {
		const out = libraryImport(plan.mainEntry, strFromU8(entries[plan.mainEntry]), plan.imageEntries);
		const core = accepted(out);
		for (const p of out.photos) photoBytes.set(p.source, blobOf(entries[p.source]));
		return { format: plan.format, filename: zip.name, plan: core, photos: out.photos, unboundPhotos: out.unboundPhotos, photoBytes };
	}
	// Beanconqueror: the photos in the zip, then any dropped beside it (its
	// own "with photos" export puts them next to the zip).
	const texts: Record<string, string> = {};
	for (const name of [plan.mainEntry, ...plan.chunkEntries]) texts[name] = strFromU8(entries[name]);
	const files = new Map<string, Blob>();
	for (const name of plan.photoEntries) files.set(name, blobOf(entries[name]));
	for (const f of siblings) if (isImageFile(f) && !files.has(f.name)) files.set(f.name, f);
	const out = bcImport(texts, [...files.keys()], nowMs);
	const core = accepted(out);
	for (const p of out.photos) {
		const b = files.get(p.source);
		if (b) photoBytes.set(p.source, b);
	}
	return { format: plan.format, filename: zip.name, plan: core, photos: out.photos, unboundPhotos: out.unboundPhotos, photoBytes };
}

/** Loose Beanconqueror JSON files (the extracted export) and their photos. */
async function readLooseBc(jsons: File[], all: File[], nowMs: number): Promise<ReadArchive> {
	const images = all.filter((f) => !jsons.includes(f) && isImageFile(f));
	const plan = readPlan([...jsons, ...images].map((f) => f.name));
	if (plan.format !== ArchiveFormat.Beanconqueror) throw new ArchiveRefused('Nothing to import in those files.');
	const byName = new Map(all.map((f) => [f.name, f]));
	const texts: Record<string, string> = {};
	let total = 0;
	for (const name of [plan.mainEntry, ...plan.chunkEntries]) {
		const f = byName.get(name);
		if (!f) continue;
		total += f.size;
		assertImportSize(total, 'The selected files together');
		texts[name] = await readImportText(f);
	}
	const out = bcImport(texts, plan.photoEntries, nowMs);
	const core = accepted(out);
	const photoBytes = new Map<string, Blob>();
	for (const p of out.photos) {
		const f = byName.get(p.source);
		if (f) photoBytes.set(p.source, f);
	}
	return { format: plan.format, filename: plan.mainEntry, plan: core, photos: out.photos, unboundPhotos: out.unboundPhotos, photoBytes };
}

/**
 * Read a pick or a drop. A bare Crema `.jsonl` (an older Android export) wins
 * over the rest, then a `.zip`, then loose Beanconqueror `.json` files.
 */
export async function readArchiveFiles(files: readonly File[], nowMs: number): Promise<ReadArchive> {
	const all = [...files];
	const jsonl = all.find((f) => f.name.toLowerCase().endsWith('.jsonl'));
	if (jsonl) {
		const core = accepted(libraryImport(jsonl.name, await readImportText(jsonl), []));
		return { format: ArchiveFormat.CremaLibrary, filename: jsonl.name, plan: core, photos: [], unboundPhotos: 0, photoBytes: new Map() };
	}
	const zip = all.find((f) => f.name.toLowerCase().endsWith('.zip'));
	if (zip) return readZip(zip, all.filter((f) => f !== zip), nowMs);
	const jsons = all.filter((f) => f.name.toLowerCase().endsWith('.json'));
	if (jsons.length > 0) return readLooseBc(jsons, all, nowMs);
	throw new ArchiveRefused(
		'Pick a Crema .crema.zip / .jsonl export or a Beanconqueror .zip / .json. ' +
			'Drop the whole export folder for Beanconqueror with photos.'
	);
}

/** The library as the merge reads it: every row, tombstones included. */
export interface LibraryRows {
	readonly beans: readonly Bean[];
	readonly roasters: readonly Roaster[];
	readonly grinders: readonly Grinder[];
}

/** A shot already here, as the dedupe sees it. */
export interface ShotKeyRow {
	readonly completedAt: number;
	readonly beanName: string | null;
}

/** What applying a read archive changes. */
export interface ArchiveApplyPlan {
	readonly merge: BeanImportMerge;
	/** The import's shots that aren't here yet, in file order. */
	readonly shots: CoreImportedShot[];
	readonly shotDuplicates: number;
	/** `beanId` is the bag the photo lands on; `source` keys `photoBytes`. */
	readonly photoBinds: ArchivePhoto[];
}

/** Merge the records, drop the shots already here, bind the photos: the core's rules. */
export function planArchiveApply(
	read: ReadArchive,
	library: LibraryRows,
	existingShots: readonly ShotKeyRow[]
): ArchiveApplyPlan {
	const merge = mergeBeanImport(
		read.plan.beans,
		read.plan.roasters,
		library.beans,
		library.roasters,
		read.plan.grinders ?? [],
		library.grinders
	);
	const shotPlan = JSON.parse(
		importedShotPlanJson(
			JSON.stringify({
				incoming: read.plan.shots.map((s) => ({ completedAt: s.storedShot.completedAt, beanName: s.beanName })),
				existing: existingShots
			})
		)
	) as ImportedShotPlan;
	const binds = JSON.parse(
		archivePhotoBindsJson(
			JSON.stringify({
				photos: read.photos,
				beanIdRemap: merge.beanIdRemap,
				importedBeanIds: [...merge.newBeans, ...merge.updatedBeans].map((b) => b.id),
				libraryBeansWithoutPhoto: library.beans
					.filter((b) => b.deletedAt == null && !b.imageRef)
					.map((b) => b.id)
			})
		)
	) as ArchivePhotoBinds;
	return {
		merge,
		shots: shotPlan.keep.map((i) => read.plan.shots[i]),
		shotDuplicates: shotPlan.duplicates,
		photoBinds: binds.binds
	};
}

/**
 * Every shot row's dedupe key, tombstones included, and every deleted shot's
 * (#723): a shot removed outright, or whose tombstone has gone, is on the
 * deleted-shots ledger, and a re-import must not bring it back. Every id (the
 * sync projection, tombstones included), then those rows, from one state (W3).
 */
export async function historyShotKeys(reads: Pick<HistoryReads, 'answer'> = getHistoryReads()): Promise<ShotKeyRow[]> {
	const rows = await reads.answer(rowsNamed(await reads.answer(everyId())));
	return [
		...rows.map((s) => ({ completedAt: s.completedAt, beanName: s.bean?.name ?? null })),
		...deletedShots().map((d) => ({ completedAt: d.completedAt, beanName: d.beanName }))
	];
}

/** Where an import lands: the shell's stores, read and written at commit time. */
export interface ArchiveTarget {
	/** The library as it stands now, tombstones too. */
	rows(): LibraryRows;
	/** Every shot row as it stands now, deleted ones too ({@link historyShotKeys}). */
	shotKeys(): Promise<ShotKeyRow[]>;
	/** Grinder records first (the bags' saved grinds name them), then bags and roasters, upserted by id. */
	writeRecords(grinders: Grinder[], beans: Bean[], roasters: Roaster[]): void;
	insertShots(shots: StoredShot[]): { kept: number; dropped: number };
	/** Store a bag's photo and point the bag at it. */
	storePhoto(beanId: string, bytes: Blob): Promise<void>;
}

/** What a commit wrote. */
export interface ArchiveCommitted {
	readonly beansImported: number;
	readonly beansUpdated: number;
	readonly shotsImported: number;
	readonly shotsDropped: number;
	readonly duplicatesSkipped: number;
	readonly photosStored: number;
}

/**
 * Write a read archive. The plan is made again here, against the stores as
 * they stand (as Android re-merges inside its edit), so a bag edited or a
 * shot logged between the preview and the confirm isn't overwritten or
 * doubled. The records land in one pass, then the photos; a photo that fails
 * leaves its bag without one, and importing the file again finishes it.
 */
export async function commitArchive(
	read: ReadArchive,
	target: ArchiveTarget,
	onPhoto: (done: number, total: number) => void = () => {}
): Promise<ArchiveCommitted> {
	const shotKeys = await target.shotKeys();
	// No await between this read and the record write below.
	const plan = planArchiveApply(read, target.rows(), shotKeys);
	const { merge } = plan;
	const beanIdRemap = new Map(Object.entries(merge.beanIdRemap));
	target.writeRecords(
		[...(merge.newGrinders ?? []), ...(merge.updatedGrinders ?? [])] as Grinder[],
		[...merge.newBeans, ...merge.updatedBeans] as Bean[],
		[...merge.newRoasters, ...merge.updatedRoasters] as Roaster[]
	);
	// Through the remap: a skipped bag's shots link to the library's row.
	const shots = target.insertShots(plan.shots.map((imp) => prepareImportedShot(imp, beanIdRemap)));
	let photosStored = 0;
	onPhoto(0, plan.photoBinds.length);
	for (const [i, bind] of plan.photoBinds.entries()) {
		const bytes = read.photoBytes.get(bind.source);
		try {
			if (bytes) {
				await target.storePhoto(bind.beanId, bytes);
				photosStored += 1;
			}
		} catch {
			// IndexedDB failed (private mode, quota, …): keep going.
		}
		onPhoto(i + 1, plan.photoBinds.length);
	}
	return {
		beansImported: merge.newBeans.length,
		beansUpdated: merge.updatedBeans.length,
		shotsImported: shots.kept,
		shotsDropped: shots.dropped,
		duplicatesSkipped: merge.skipped,
		photosStored
	};
}
