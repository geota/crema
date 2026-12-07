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
// counted. The baseline lists every match, not only totals (#692): each
// comment as `file: text` (no line number, so an edit above it doesn't move
// it) and each shared constant by name. A match not in the baseline fails and
// prints it: move the rule into the core rather than rewording the comment. A
// baseline entry that's gone fails too, until the baseline is rewritten in
// the same change (`--write`). So rewording one comment and adding another
// elsewhere shows as one removed and one added, never as an unchanged total.
//
// `--against REF` (CI) also fails when the baseline holds more of any kind
// than REF's baseline does: a change can't raise the ratchet by rewriting it.
//
//   node scripts/mirror-ratchet.mjs                    check against the baseline
//   node scripts/mirror-ratchet.mjs --against REF      and the baseline no higher than REF's
//   node scripts/mirror-ratchet.mjs --write            write the current matches
//   --root DIR --baseline FILE                         another tree (the unit test)
//
// Node built-ins only; runs from anywhere (CI web job, pre-push hook).
import { execFileSync } from 'node:child_process';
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

/** A comment match (`file:line: text`) as the baseline keeps it: `file: text`. */
function commentKey(match) {
	const m = /^(.*?):\d+: (.*)$/.exec(match);
	return m ? `${m[1]}: ${m[2]}` : match;
}

/** A shared-constant match (`NAME (web at, android at)`) as the baseline keeps it: `NAME`. */
function constantKey(match) {
	return match.split(' ')[0];
}

/** What the baseline holds for a scan: every match, sorted. */
export function entries({ comments, shared }) {
	return {
		mirrorComments: Object.fromEntries(
			Object.entries(comments).map(([k, v]) => [k, v.map(commentKey).sort()])
		),
		sharedConstants: shared.map(constantKey).sort()
	};
}

/** The totals, for the summary line. */
export function counts({ comments, shared }) {
	return {
		mirrorComments: Object.fromEntries(Object.entries(comments).map(([k, v]) => [k, v.length])),
		sharedConstants: shared.length
	};
}

/** `a` minus `b`, as multisets (a comment can appear twice in a file). */
function minus(a, b) {
	const left = new Map();
	for (const x of b) left.set(x, (left.get(x) ?? 0) + 1);
	const out = [];
	for (const x of a) {
		const n = left.get(x) ?? 0;
		if (n > 0) left.set(x, n - 1);
		else out.push(x);
	}
	return out;
}

/** A baseline list, or `null` for one in the old count-only form. */
function listOf(value) {
	if (Array.isArray(value)) return value;
	return value === undefined ? [] : null;
}

/** Compare a scan with a baseline: the failure lines, empty when it holds. */
export function check(result, baseline) {
	const now = entries(result);
	const failures = [];
	const compare = (label, got, base, matches, keyOf) => {
		if (base === null) {
			failures.push(`${label}: the baseline holds a count, not the matches. Rewrite it in this change (--write).`);
			return;
		}
		const added = minus(got, base);
		const removed = minus(base, got);
		if (added.length > 0) {
			failures.push(`${label}: ${added.length} not in the baseline. Move the rule into the core instead:`);
			const shown = new Set();
			for (const m of matches) {
				const key = keyOf(m);
				if (added.includes(key) && !shown.has(m)) {
					shown.add(m);
					failures.push(`  + ${m}`);
				}
			}
		}
		if (removed.length > 0) {
			failures.push(`${label}: ${removed.length} in the baseline and gone. Rewrite the baseline in this change (--write):`);
			for (const r of removed) failures.push(`  - ${r}`);
		}
	};
	for (const shell of Object.keys(SHELLS)) {
		compare(
			`mirror comments (${shell})`,
			now.mirrorComments[shell],
			listOf(baseline.mirrorComments?.[shell]),
			result.comments[shell],
			commentKey
		);
	}
	compare(
		'constants defined in both shells',
		now.sharedConstants,
		listOf(baseline.sharedConstants),
		result.shared,
		constantKey
	);
	return failures;
}

/** How many of each kind a baseline holds, either form. */
function totals(baseline) {
	const n = (v) => (Array.isArray(v) ? v.length : typeof v === 'number' ? v : 0);
	return {
		...Object.fromEntries(Object.keys(SHELLS).map((s) => [`mirror comments (${s})`, n(baseline.mirrorComments?.[s])])),
		'constants defined in both shells': n(baseline.sharedConstants)
	};
}

/**
 * The baseline against the one at the base ref: the failure lines when it
 * holds more of any kind (#692). A base in the old count-only form compares
 * by its counts.
 */
export function checkAgainst(baseline, base) {
	const now = totals(baseline);
	const was = totals(base);
	const failures = [];
	for (const [label, n] of Object.entries(now)) {
		if (n > was[label]) {
			failures.push(`${label}: the baseline holds ${n}, above the base branch's ${was[label]}. The ratchet only goes down.`);
		}
	}
	return failures;
}

/** The baseline file at git `ref`, read in `root`'s repository. */
function baselineAt(root, ref, path) {
	const rel = relative(root, path).split('\\').join('/');
	return JSON.parse(execFileSync('git', ['-C', root, 'show', `${ref}:${rel}`], { encoding: 'utf8' }));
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
		writeFileSync(baselinePath, `${JSON.stringify(entries(result), null, '\t')}\n`);
		console.log(`mirror ratchet: wrote ${relative(process.cwd(), baselinePath) || baselinePath}`);
		return 0;
	}
	if (!existsSync(baselinePath)) {
		console.error(`::error::mirror ratchet: no baseline at ${baselinePath}`);
		return 1;
	}
	const baseline = JSON.parse(readFileSync(baselinePath, 'utf8'));
	const failures = check(result, baseline);
	const against = arg('--against');
	if (against) {
		let base;
		try {
			base = baselineAt(root, against, baselinePath);
		} catch (e) {
			console.error(`::error::mirror ratchet: couldn't read the baseline at ${against}: ${e.message}`);
			return 1;
		}
		failures.push(...checkAgainst(baseline, base));
	}
	if (failures.length > 0) {
		console.error(`::error::mirror ratchet (#652) failed:\n${failures.join('\n')}`);
		return 1;
	}
	console.log(`mirror ratchet: at the baseline ${JSON.stringify(counts(result))}${against ? `, none above ${against}` : ''}`);
	return 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	process.exit(main(process.argv.slice(2)));
}
