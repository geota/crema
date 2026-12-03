/**
 * One zip writer per shell (#613, #604 G6): only `#lib/utils/zip.js` imports
 * fflate's zip writers. The streaming backup (`#lib/backup/stream.js`) is the
 * one exception, named here: it writes a history too large to hold in memory.
 */

import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';

const SRC = resolve(process.cwd(), 'src');
const ALLOWED = new Set(['lib/utils/zip.ts', 'lib/backup/stream.ts']);
const WRITERS = new Set(['zip', 'zipSync', 'Zip', 'ZipDeflate', 'AsyncZipDeflate', 'ZipPassThrough']);

function sources(dir: string): string[] {
	return readdirSync(dir).flatMap((name) => {
		const path = join(dir, name);
		if (statSync(path).isDirectory()) return name === 'wasm' ? [] : sources(path);
		return /\.(ts|svelte)$/.test(name) && !/\.(vitest|test)\.ts$/.test(name) ? [path] : [];
	});
}

/** The zip writers a file imports from fflate. */
function zipWritersIn(text: string): string[] {
	const out: string[] = [];
	for (const m of text.matchAll(/import\s*\{([^}]*)\}\s*from\s*['"]fflate['"]/g)) {
		for (const spec of m[1].split(',')) {
			const name = spec.trim().replace(/^type\s+/, '').split(/\s+as\s+/)[0];
			if (WRITERS.has(name)) out.push(name);
		}
	}
	return out;
}

describe('one zip writer', () => {
	it('finds a writer however it is imported', () => {
		expect(zipWritersIn("import { zip as z, strToU8 } from 'fflate';")).toEqual(['zip']);
		expect(zipWritersIn('import {\n\tzipSync\n} from "fflate"')).toEqual(['zipSync']);
		expect(zipWritersIn("import { unzip, strFromU8 } from 'fflate';")).toEqual([]);
	});

	it('only #lib/utils/zip.js (and the streaming backup) import fflate zip writers', () => {
		const offenders = sources(SRC)
			.map((path) => ({ file: relative(SRC, path), writers: zipWritersIn(readFileSync(path, 'utf8')) }))
			.filter((f) => f.writers.length > 0 && !ALLOWED.has(f.file));
		expect(offenders).toEqual([]);
	});
});
