/**
 * `#lib/utils/zip.js` — the web shell's one zip writer (#613, #604 G6): every
 * whole-file export (the bean library, Beanconqueror, history, the in-memory
 * backup) zips through {@link writeZip}, so the archives share one
 * implementation. The only other writer is the streaming backup
 * (`#lib/backup/stream.js`), which writes a history too large to hold in
 * memory one line at a time; `zip-writer.vitest.ts` holds that line.
 */

import { zip, type Zippable } from 'fflate';

/** The archive's entries, by entry name, in its directory's order. */
export type ZipEntries = Record<string, Uint8Array>;

/**
 * Zip `entries` (off the main thread where fflate can): deflated, except the
 * names in `stored`, which are written as they are. Photos go there (#704):
 * their bytes are compressed already, and deflating them again costs time for
 * nothing. This writer knows each entry's size before its header, so a stored
 * entry needs no data descriptor and Android's `ZipInputStream` reads it.
 */
export function writeZip(entries: ZipEntries, stored: ReadonlySet<string> = new Set()): Promise<Uint8Array> {
	const files: Zippable = {};
	for (const [name, bytes] of Object.entries(entries)) files[name] = stored.has(name) ? [bytes, { level: 0 }] : bytes;
	return new Promise((resolve, reject) => {
		zip(files, (err, data) => (err ? reject(err) : resolve(data)));
	});
}

/**
 * Add an entry, refusing one whose name the archive already holds (#704): a
 * photo named after the main document, or another photo, would silently
 * replace it.
 */
export function addZipEntry(entries: ZipEntries, name: string, bytes: Uint8Array): void {
	if (Object.hasOwn(entries, name)) throw new Error(`The archive already holds ${name}; it can't be written twice.`);
	entries[name] = bytes;
}
