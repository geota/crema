/**
 * `#lib/backup/layout` — the `.crema.zip` member names, read from the core
 * (`archive_layout`) so the backup writers and the restore readers can't drift
 * from it, or from Android (#704, #613).
 *
 * A function, not constants: the wasm is loaded at boot, after these modules
 * are imported.
 */
import type { ArchiveLayout } from '#lib/core/crema-core.js';
import { archiveLayoutJson } from '#lib/wasm/de1_wasm.js';

let layout: ArchiveLayout | undefined;

/** The member names: `backupJsonlMember`, `libraryJsonlMember`, and `imagesDir` (`images/`). */
export function archiveLayout(): ArchiveLayout {
	layout ??= JSON.parse(archiveLayoutJson()) as ArchiveLayout;
	return layout;
}

/** A bag photo's member: `images/<bean id>`. */
export function photoMember(beanId: string): string {
	return `${archiveLayout().imagesDir}${beanId}`;
}

/** The bean id a photo member names, or null when `name` isn't one. */
export function photoBeanId(name: string): string | null {
	const dir = archiveLayout().imagesDir;
	return name.startsWith(dir) ? name.slice(dir.length) : null;
}
