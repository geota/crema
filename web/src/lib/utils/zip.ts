/**
 * `#lib/utils/zip.js` — the web shell's one zip writer (#613, #604 G6): every
 * whole-file export (the bean library, Beanconqueror, history, the in-memory
 * backup) zips through {@link writeZip}, so the archives share one
 * implementation. The only other writer is the streaming backup
 * (`#lib/backup/stream.js`), which writes a history too large to hold in
 * memory one line at a time; `zip-writer.vitest.ts` holds that line.
 */

import { zip, type Zippable } from 'fflate';

/** The archive's entries, by entry name, in write order. */
export type ZipEntries = Record<string, Uint8Array>;

/** Zip `entries` (deflated, off the main thread where fflate can). */
export function writeZip(entries: ZipEntries): Promise<Uint8Array> {
	return new Promise((resolve, reject) => {
		zip(entries as Zippable, (err, data) => (err ? reject(err) : resolve(data)));
	});
}
