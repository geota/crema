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
	/** Beanconqueror barista-mode brews were beside the file: not imported (#704). */
	readonly baristaModeSkipped: boolean;
}

/** A fresh `ArrayBuffer` copy, for a strictly typed `BlobPart`. */
function blobOf(bytes: Uint8Array): Blob {
	const ab = new ArrayBuffer(bytes.byteLength);
	new Uint8Array(ab).set(bytes);
	return new Blob([ab]);
}

/** The core's read plan over a pick's names, or over a zip's (with the files picked beside it). */
function askPlan(entries: readonly string[], zip?: { siblings: string[] }): ArchiveRead {
	const read = JSON.parse(archiveReadPlanJson(JSON.stringify(zip ? { entries, zip } : { entries }))) as ArchiveRead;
	if (read.refusal) throw new ArchiveRefused(read.refusal.message);
	if (!read.plan && !read.openZip) throw new ArchiveRefused('Nothing to import in that file.');
	return read;
}

function accepted(out: CoreArchiveImport): CorePlan {
	if (out.refusal) throw new ArchiveRefused(out.refusal.message);
	if (!out.plan) throw new ArchiveRefused('Nothing to import in that file.');
	return out.plan;
}

/** Where a plan's entries are read from: a zip's members, or the picked files. */
interface Source {
	text(name: string): Promise<string>;
	blob(name: string): Blob | undefined;
}

/** The planned entries read through `source`, then the core's records and photos. */
async function readPlanned(
	plan: ArchiveReadPlan,
	source: Source,
	filename: string,
	nowMs: number
): Promise<ReadArchive> {
	let out: CoreArchiveImport;
	if (plan.format === ArchiveFormat.CremaLibrary) {
		const jsonl = await source.text(plan.mainEntry);
		out = JSON.parse(
			libraryArchiveImportJson(JSON.stringify({ entry: plan.mainEntry, jsonl, imageEntries: plan.imageEntries }))
		) as CoreArchiveImport;
	} else {
		const texts: Record<string, string> = {};
		for (const name of [plan.mainEntry, ...plan.chunkEntries]) texts[name] = await source.text(name);
		out = JSON.parse(
			bcArchiveImportJson(JSON.stringify({ texts, photoFiles: plan.photoEntries, nowMs }))
		) as CoreArchiveImport;
	}
	const core = accepted(out);
	const photoBytes = new Map<string, Blob>();
	for (const p of out.photos) {
		const b = source.blob(p.source);
		if (b) photoBytes.set(p.source, b);
	}
	return {
		format: plan.format,
		filename,
		plan: core,
		photos: out.photos,
		unboundPhotos: out.unboundPhotos,
		photoBytes,
		baristaModeSkipped: plan.baristaModeSkipped ?? false
	};
}

/** The picked files, by name: a size cap across the texts read. */
function filesSource(byName: ReadonlyMap<string, File>): Source {
	let total = 0;
	return {
		async text(name) {
			const f = byName.get(name);
			if (!f) throw new ArchiveRefused(`${name} can't be read; nothing was imported.`);
			total += f.size;
			assertImportSize(total, 'The selected files together');
			return readImportText(f);
		},
		blob: (name) => byName.get(name)
	};
}

/** A picked zip: its names to the core's plan, then only the planned entries inflated. */
async function readZip(zip: File, siblings: string[], byName: ReadonlyMap<string, File>, nowMs: number): Promise<ReadArchive> {
	const bytes = await readImportBytes(zip);
	let names: string[];
	try {
		names = listZipEntries(bytes);
	} catch (e) {
		if (e instanceof ImportTooLargeError) throw e;
		throw new ArchiveRefused(`"${zip.name}" isn't a readable zip archive; nothing was imported.`);
	}
	const plan = askPlan(names, { siblings }).plan;
	if (!plan) throw new ArchiveRefused(`Nothing to import in "${zip.name}".`);
	const inZip = new Set(names);
	// The planned members; a photo the plan names that isn't one is a picked sibling.
	const wanted = new Set(
		[plan.mainEntry, ...plan.chunkEntries, ...plan.imageEntries.map((e) => e.entry), ...plan.photoEntries].filter((n) =>
			inZip.has(n)
		)
	);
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
	const source: Source = {
		text: async (name) => strFromU8(entries[name]),
		blob: (name) => (entries[name] ? blobOf(entries[name]) : byName.get(name))
	};
	return readPlanned(plan, source, zip.name, nowMs);
}

/**
 * Read a pick or a drop. Which file wins (a Crema `.jsonl`, then a `.zip`,
 * then loose Beanconqueror files) and which are photos is the core's
 * (`archive_read_plan`, #704).
 */
export async function readArchiveFiles(files: readonly File[], nowMs: number): Promise<ReadArchive> {
	const byName = new Map(files.map((f) => [f.name, f]));
	const read = askPlan([...byName.keys()]);
	if (read.openZip) {
		const zip = byName.get(read.openZip.entry);
		if (!zip) throw new ArchiveRefused('Nothing to import in that file.');
		return readZip(zip, read.openZip.siblings, byName, nowMs);
	}
	const plan = read.plan as ArchiveReadPlan;
	return readPlanned(plan, filesSource(byName), plan.mainEntry, nowMs);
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
	/** The import's shots deleted here (on the deleted-shots ledger), left out. */
	readonly shotsDeleted: number;
	/** `beanId` is the bag the photo lands on; `source` keys `photoBytes`. */
	readonly photoBinds: ArchivePhoto[];
}

/** Merge the records, drop the shots already here, bind the photos: the core's rules. */
export function planArchiveApply(
	read: ReadArchive,
	library: LibraryRows,
	shotKeys: ShotKeys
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
				existing: shotKeys.existing,
				deleted: shotKeys.deleted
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
		shotsDeleted: shotPlan.deleted ?? 0,
		photoBinds: binds.binds
	};
}

/** The shots here, as the core's `imported_shot_plan` takes them. */
export interface ShotKeys {
	/** The live rows: an import's copy of one is a duplicate. */
	readonly existing: ShotKeyRow[];
	/** The tombstones and the deleted-shots ledger: an import's copy of one is
	 *  left out as deleted, and the summary says so. */
	readonly deleted: ShotKeyRow[];
}

/**
 * Every shot row's dedupe key, and every deleted shot's (#723): a shot
 * removed outright, or whose tombstone has gone, is on the deleted-shots
 * ledger, and a re-import must not bring it back. Every id (the sync
 * projection, tombstones included), then those rows, from one state (W3).
 */
export async function historyShotKeys(reads: Pick<HistoryReads, 'answer'> = getHistoryReads()): Promise<ShotKeys> {
	const rows = await reads.answer(rowsNamed(await reads.answer(everyId())));
	const key = (s: (typeof rows)[number]): ShotKeyRow => ({ completedAt: s.completedAt, beanName: s.bean?.name ?? null });
	return {
		existing: rows.filter((s) => s.deletedAt == null).map(key),
		deleted: [
			...rows.filter((s) => s.deletedAt != null).map(key),
			...deletedShots().map((d) => ({ completedAt: d.completedAt, beanName: d.beanName }))
		]
	};
}

/** Where an import lands: the shell's stores, read and written at commit time. */
export interface ArchiveTarget {
	/** The library as it stands now, tombstones too. */
	rows(): LibraryRows;
	/** Every shot row as it stands now, deleted ones too ({@link historyShotKeys}). */
	shotKeys(): Promise<ShotKeys>;
	/**
	 * Grinder records first (the bags' saved grinds name them), then bags and
	 * roasters, upserted by id. A bag here already whose weight can't be set now
	 * is left as it is, and named in the answer (X70).
	 */
	writeRecords(grinders: Grinder[], beans: Bean[], roasters: Roaster[]): void | Promise<BagsLeft | null>;
	insertShots(shots: StoredShot[]): { kept: number; dropped: number };
	/** Store a bag's photo and point the bag at it. */
	storePhoto(beanId: string, bytes: Blob): Promise<void>;
}

/** Bags an import left as they were, and why, for the person. */
export interface BagsLeft {
	readonly beans: readonly Bean[];
	readonly why: string;
}

/** What a commit wrote. */
export interface ArchiveCommitted {
	readonly beansImported: number;
	readonly beansUpdated: number;
	readonly shotsImported: number;
	readonly shotsDropped: number;
	readonly duplicatesSkipped: number;
	readonly photosStored: number;
	readonly left: BagsLeft | null;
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
	const left = (await target.writeRecords(
		[...(merge.newGrinders ?? []), ...(merge.updatedGrinders ?? [])] as Grinder[],
		[...merge.newBeans, ...merge.updatedBeans] as Bean[],
		[...merge.newRoasters, ...merge.updatedRoasters] as Roaster[]
	)) ?? null;
	// Through the remap: a skipped bag's shots link to the library's row.
	const shots = target.insertShots(plan.shots.map((imp) => prepareImportedShot(imp, beanIdRemap)));
	let photosStored = 0;
	const leftIds = new Set(left?.beans.map((b) => b.id));
	const binds = plan.photoBinds.filter((b) => !leftIds.has(b.beanId));
	onPhoto(0, binds.length);
	for (const [i, bind] of binds.entries()) {
		const bytes = read.photoBytes.get(bind.source);
		try {
			if (bytes) {
				await target.storePhoto(bind.beanId, bytes);
				photosStored += 1;
			}
		} catch {
			// IndexedDB failed (private mode, quota, …): keep going.
		}
		onPhoto(i + 1, binds.length);
	}
	return {
		beansImported: merge.newBeans.length,
		beansUpdated: merge.updatedBeans.length - leftIds.size,
		shotsImported: shots.kept,
		shotsDropped: shots.dropped,
		duplicatesSkipped: merge.skipped,
		photosStored,
		left
	};
}
