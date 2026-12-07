/**
 * `#lib/bean/export.js` — the bean library's two export archives, planned by
 * the core (`de1_domain::archive_plan`, #612, #613) so Android writes the same
 * files:
 *
 *  - **Crema library** (`.crema.zip`): `crema.jsonl` (bags, roasters, grinder
 *    records) plus `images/<beanId>` per bag photo, the backup's layout.
 *    Re-importable in Crema. Shots have their own export.
 *  - **Beanconqueror** (`.zip`): `Beanconqueror.json` (bags, roasters and
 *    every shot as a brew) plus one `photo_<uuid>.jpg` per bag photo, named in
 *    that bag's `attachments`.
 *
 * The core picks the records, the entry names, the file name and the label;
 * this module only reads photo bytes from IndexedDB and zips through the
 * shell's one zip writer (`#lib/utils/zip.js`).
 */

import { strToU8 } from 'fflate';
import {
	archiveExportFormatsJson,
	bcArchivePlanJson,
	libraryArchivePlanJson
} from '#lib/wasm/de1_wasm.js';
import {
	ArchiveFormat,
	type ArchiveEntry,
	type ArchiveFormatInfo,
	type BcArchivePlan,
	type LibraryArchivePlan
} from '#lib/core/crema-core.js';
import type { Bean, Roaster } from './model';
import type { Grinder } from './grinder';
import type { StoredShot } from '#lib/history/index.js';
import { getBeanImageStore } from './image-storage';
import { downloadBlob, filenameStamp } from '#lib/utils/download.js';
import { addZipEntry, writeZip, type ZipEntries } from '#lib/utils/zip.js';

/** The two export formats, label and file name, as the core names them. */
export function archiveFormats(): ArchiveFormatInfo[] {
	return JSON.parse(archiveExportFormatsJson()) as ArchiveFormatInfo[];
}

/** One export format's label, detail and file name. */
export function archiveFormat(format: ArchiveFormat): ArchiveFormatInfo {
	const info = archiveFormats().find((f) => f.format === format);
	if (!info) throw new Error(`No export format ${format}`);
	return info;
}

/** A bag's photo bytes, or null when this device doesn't hold them. */
export type PhotoReader = (bean: Bean) => Promise<Uint8Array | null>;

/** Reads a bag's photo from IndexedDB; a miss or a read error is no photo. */
export const idbPhotoReader: PhotoReader = async (bean) => {
	if (!bean.imageRef) return null;
	try {
		const blob = await getBeanImageStore().get(bean.imageRef);
		return blob ? new Uint8Array(await blob.arrayBuffer()) : null;
	} catch {
		return null;
	}
};

/** The photo bytes this device holds for the live bags, by bag id. */
async function heldPhotos(beans: readonly Bean[], read: PhotoReader): Promise<Map<string, Uint8Array>> {
	const out = new Map<string, Uint8Array>();
	for (const bean of beans) {
		if (bean.deletedAt != null || !bean.imageRef) continue;
		const bytes = await read(bean);
		if (bytes) out.set(bean.id, bytes);
	}
	return out;
}

/** How many of a photo's first bytes the core reads for its type (`photoHeads`). */
const PHOTO_HEAD_BYTES = 16;

/** The archive: the main entry first, then each photo entry with its bytes, stored (#704). */
function archiveOf(
	main: [string, string],
	photos: readonly ArchiveEntry[],
	bytes: Map<string, Uint8Array>
): Promise<Uint8Array> {
	const entries: ZipEntries = {};
	const stored = new Set<string>();
	addZipEntry(entries, main[0], strToU8(main[1]));
	for (const p of photos) {
		const b = bytes.get(p.beanId);
		// Never over the main document or another photo (#704).
		if (b) {
			addZipEntry(entries, p.entry, b);
			stored.add(p.entry);
		}
	}
	return writeZip(entries, stored);
}

/** The Crema library archive's bytes. */
export async function buildCremaLibraryArchive(
	beans: readonly Bean[],
	roasters: readonly Roaster[],
	cremaVersion: string,
	grinders: readonly Grinder[] | undefined,
	read: PhotoReader,
	nowMs: number
): Promise<Uint8Array> {
	const photos = await heldPhotos(beans, read);
	const plan = JSON.parse(
		libraryArchivePlanJson(
			JSON.stringify({
				beans,
				roasters,
				// The grinder records (#488) the bags' saved grinds name, when given.
				...(grinders ? { grinders } : {}),
				photoBeanIds: [...photos.keys()],
				nowMs,
				cremaVersion
			})
		)
	) as LibraryArchivePlan;
	return archiveOf([plan.jsonlEntry, plan.jsonl], plan.imageEntries, photos);
}

/** The Beanconqueror archive's bytes. `shots` is every row; the core drops deleted ones. */
export async function buildBeanconquerorArchive(
	beans: readonly Bean[],
	roasters: readonly Roaster[],
	shots: readonly StoredShot[],
	read: PhotoReader,
	nowMs: number
): Promise<Uint8Array> {
	const photos = await heldPhotos(beans, read);
	const plan = JSON.parse(
		bcArchivePlanJson(
			JSON.stringify({
				beans,
				roasters,
				shots,
				photoBeanIds: [...photos.keys()],
				// Each photo's first bytes: the core names a minted photo by what it is (#704).
				photoHeads: Object.fromEntries([...photos].map(([id, bytes]) => [id, Array.from(bytes.subarray(0, PHOTO_HEAD_BYTES))])),
				nowMs
			})
		)
	) as BcArchivePlan;
	return archiveOf([plan.mainEntry, plan.mainJson], plan.photoEntries, photos);
}

function download(format: ArchiveFormat, bytes: Uint8Array): void {
	const info = archiveFormat(format);
	downloadBlob(
		`${info.fileStem}-${filenameStamp()}${info.fileExtension}`,
		new Blob([new Uint8Array(bytes)], { type: 'application/zip' })
	);
}

/** Download the bean library as a Crema library archive. */
export async function exportCrema(
	beans: readonly Bean[],
	roasters: readonly Roaster[],
	cremaVersion: string,
	grinders?: readonly Grinder[]
): Promise<void> {
	const bytes = await buildCremaLibraryArchive(beans, roasters, cremaVersion, grinders, idbPhotoReader, Date.now());
	download(ArchiveFormat.CremaLibrary, bytes);
}

/** Download the bean library and every shot as a Beanconqueror archive. */
export async function exportBeanconqueror(
	beans: readonly Bean[],
	roasters: readonly Roaster[],
	shots: readonly StoredShot[]
): Promise<void> {
	const bytes = await buildBeanconquerorArchive(beans, roasters, shots, idbPhotoReader, Date.now());
	download(ArchiveFormat.Beanconqueror, bytes);
}
