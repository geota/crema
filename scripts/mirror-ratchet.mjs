#!/usr/bin/env node
// #652: a ratchet on rules hand-copied between the shells. A rule both shells
// need belongs in the core (with a vector file in
// core/de1-domain/tests/fixtures/conformance/), so the number of copies may
// only go down. Two counts:
//
//   mirrorComments  per shell: lines that say one shell copies the other
//                   ("mirrors the web", "as Android does", "same as web",
//                   "ported from android"), case-insensitive, in web/src and
//                   android/app/src/main.
//   sharedConstants UPPER_SNAKE constant names defined in both shells
//                   (Kotlin `const val X` / top-level `val X =`, TypeScript
//                   `const X =` / `export const X =`), intersected.
//
// Generated files (the typeshare bindings, the wasm bundle) and tests are not
// counted. A count above the baseline fails and prints the new matches: move
// the rule into the core rather than rewording the comment. A count below the
// baseline fails too, until the baseline is lowered in the same change
// (`--write`), so it only goes down.
//
//   node scripts/mirror-ratchet.mjs            check against the baseline
//   node scripts/mirror-ratchet.mjs --write    write the current counts
//   --root DIR --baseline FILE                 another tree (the unit test)
//
// Node built-ins only; runs from anywhere (CI web job, pre-push hook).
import { readdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const MIRROR =
	/mirrors (the )?(web|android)\b|as (web|android) does|same as (web|android)\b|ported from (web|android)\b/i;
const UPPER = '[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)*';
const KOTLIN_CONST = new RegExp(
	`^(?:\\s*(?:(?:private|internal|public)\\s+)?const\\s+val\\s+(${UPPER})\\b|(?:(?:private|internal|public)\\s+)?val\\s+(${UPPER})\\s*[:=])`
);
const TS_CONST = new RegExp(`^\\s*(?:export\\s+)?const\\s+(${UPPER})\\s*[:=]`);

/** The trees counted, per shell, with what is left out. */
const SHELLS = {
	web: {
		dir: 'web/src',
		ext: ['.ts', '.svelte', '.js'],
		skip: ['web/src/lib/wasm/', 'web/src/lib/core/crema-core.ts'],
		constant: TS_CONST
	},
	android: {
		dir: 'android/app/src/main',
		ext: ['.kt'],
		skip: ['android/app/src/main/java/coffee/crema/core/CremaCoreTypes.kt'],
		constant: KOTLIN_CONST
	}
};
const TEST_FILE = /\.(vitest|test|spec)\.(ts|js)$/;

function walk(root, dir, out) {
	let entries;
	try {
		entries = readdirSync(join(root, dir), { withFileTypes: true });
	} catch {
		return out;
	}
	for (const e of entries) {
		const rel = `${dir}/${e.name}`;
		if (e.name === 'node_modules' || e.name.startsWith('.')) continue;
		if (e.isDirectory()) walk(root, rel, out);
		else if (e.isFile()) out.push(rel);
	}
	return out;
}

/** The counts for the tree at `root`, with every match. */
export function scan(root) {
	const comments = {};
	const constants = {};
	for (const [shell, spec] of Object.entries(SHELLS)) {
		comments[shell] = [];
		constants[shell] = new Map();
		const files = walk(root, spec.dir, [])
			.filter((f) => spec.ext.some((x) => f.endsWith(x)))
			.filter((f) => !TEST_FILE.test(f))
			.filter((f) => !spec.skip.some((s) => (s.endsWith('/') ? f.startsWith(s) : f === s)))
			.sort();
		for (const file of files) {
			const lines = readFileSync(join(root, file), 'utf8').split('\n');
			lines.forEach((line, i) => {
				if (MIRROR.test(line)) comments[shell].push(`${file}:${i + 1}: ${line.trim()}`);
				const m = spec.constant.exec(line);
				const name = m && (m[1] ?? m[2]);
				if (name && name.length > 1 && !constants[shell].has(name)) {
					constants[shell].set(name, `${file}:${i + 1}`);
				}
			});
		}
	}
	const shared = [...constants.web.keys()]
		.filter((n) => constants.android.has(n))
		.sort()
		.map((n) => `${n} (${constants.web.get(n)}, ${constants.android.get(n)})`);
	return { comments, shared };
}

/** The numbers the baseline holds. */
export function counts({ comments, shared }) {
	return {
		mirrorComments: Object.fromEntries(Object.entries(comments).map(([k, v]) => [k, v.length])),
		sharedConstants: shared.length
	};
}

/** Compare a scan with a baseline: the failure lines, empty when it holds. */
export function check(result, baseline) {
	const now = counts(result);
	const failures = [];
	const compare = (label, got, base, matches) => {
		if (got > base) {
			failures.push(`${label}: ${got}, above the baseline ${base}. Move the rule into the core instead:`);
			for (const m of matches) failures.push(`  ${m}`);
		} else if (got < base) {
			failures.push(`${label}: ${got}, below the baseline ${base}. Lower the baseline in this change (--write).`);
		}
	};
	for (const shell of Object.keys(SHELLS)) {
		compare(
			`mirror comments (${shell})`,
			now.mirrorComments[shell],
			baseline.mirrorComments?.[shell] ?? 0,
			result.comments[shell]
		);
	}
	compare('constants defined in both shells', now.sharedConstants, baseline.sharedConstants ?? 0, result.shared);
	return failures;
}

function main(argv) {
	const here = resolve(fileURLToPath(import.meta.url), '..');
	const arg = (name) => {
		const i = argv.indexOf(name);
		return i >= 0 ? argv[i + 1] : undefined;
	};
	const root = resolve(arg('--root') ?? join(here, '..'));
	const baselinePath = resolve(arg('--baseline') ?? join(here, 'mirror-ratchet.baseline.json'));
	const result = scan(root);
	if (argv.includes('--write')) {
		writeFileSync(baselinePath, `${JSON.stringify(counts(result), null, '\t')}\n`);
		console.log(`mirror ratchet: wrote ${relative(process.cwd(), baselinePath) || baselinePath}`);
		return 0;
	}
	if (!existsSync(baselinePath)) {
		console.error(`::error::mirror ratchet: no baseline at ${baselinePath}`);
		return 1;
	}
	const failures = check(result, JSON.parse(readFileSync(baselinePath, 'utf8')));
	if (failures.length > 0) {
		console.error(`::error::mirror ratchet (#652) failed:\n${failures.join('\n')}`);
		return 1;
	}
	console.log(`mirror ratchet: at the baseline ${JSON.stringify(counts(result))}`);
	return 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	process.exit(main(process.argv.slice(2)));
}

