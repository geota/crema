// Unit check for scripts/mirror-ratchet.mjs (#652), on a sample tree:
// `node --test scripts/mirror-ratchet.test.mjs`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { check, checkAgainst, counts, entries, scan } from './mirror-ratchet.mjs';

function tree(files) {
	const root = mkdtempSync(join(tmpdir(), 'mirror-ratchet-'));
	for (const [path, text] of Object.entries(files)) {
		mkdirSync(dirname(join(root, path)), { recursive: true });
		writeFileSync(join(root, path), text);
	}
	return root;
}

const KT = 'android/app/src/main/java/coffee/crema/ui/Thing.kt';
const TS = 'web/src/lib/thing.ts';
const base = {
	[KT]: '// Mirrors the web `thing`.\nconst val SHARED_MS = 5\nprivate val ONLY_HERE = 1\n',
	[TS]: '/** As Android does. */\nexport const SHARED_MS = 5;\nconst WEB_ONLY = 2;\n',
	// Not counted: generated bindings, the wasm bundle, tests.
	'web/src/lib/core/crema-core.ts': '// mirrors the android\nexport const ONLY_HERE = 1;\n',
	'web/src/lib/wasm/de1_wasm.js': '// same as android\n',
	'web/src/lib/thing.vitest.ts': '// same as android\nconst ONLY_HERE = 1;\n',
	'android/app/src/main/java/coffee/crema/core/CremaCoreTypes.kt': '// ported from web\n'
};

/** The sample tree's baseline. */
const BASE = {
	mirrorComments: {
		web: ['web/src/lib/thing.ts: /** As Android does. */'],
		android: ['android/app/src/main/java/coffee/crema/ui/Thing.kt: // Mirrors the web `thing`.']
	},
	sharedConstants: ['SHARED_MS']
};

function scanOf(files) {
	const root = tree(files);
	try {
		return scan(root);
	} finally {
		rmSync(root, { recursive: true });
	}
}

test('counts mirror comments per shell and constants defined in both, and lists each', () => {
	const result = scanOf(base);
	assert.deepEqual(counts(result), { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 });
	assert.match(result.shared[0], /^SHARED_MS /);
	assert.deepEqual(entries(result), BASE);
	assert.deepEqual(check(result, BASE), []);
});

test('a line moved within its file keeps its entry', () => {
	assert.deepEqual(check(scanOf({ ...base, [TS]: `\n\n${base[TS]}` }), BASE), []);
});

test('one added "Mirrors the web" comment fails and prints it', () => {
	const failures = check(scanOf({ ...base, [KT]: `${base[KT]}/** Mirrors the web's rule. */\n` }), BASE);
	assert.equal(failures.length, 2);
	assert.match(failures[0], /mirror comments \(android\): 1 not in the baseline/);
	assert.ok(failures.some((f) => f.includes("Thing.kt:4: /** Mirrors the web's rule. */")));
});

test('a constant newly defined in both shells fails', () => {
	const failures = check(scanOf({ ...base, [TS]: `${base[TS]}export const ONLY_HERE = 1;\n` }), BASE);
	assert.match(failures[0], /constants defined in both shells: 1 not in the baseline/);
	assert.ok(failures.some((f) => f.includes('ONLY_HERE')));
});

test('one removed comment demands a baseline rewrite', () => {
	const failures = check(scanOf({ ...base, [TS]: base[TS].replace('/** As Android does. */\n', '') }), BASE);
	assert.deepEqual(failures, [
		'mirror comments (web): 1 in the baseline and gone. Rewrite the baseline in this change (--write):',
		'  - web/src/lib/thing.ts: /** As Android does. */'
	]);
});

test('a swap fails: one comment reworded and another added keeps the total (#692)', () => {
	const KT2 = 'android/app/src/main/java/coffee/crema/ui/Other.kt';
	const swapped = scanOf({
		...base,
		[KT]: base[KT].replace('// Mirrors the web `thing`.', '// Keeps to the web `thing`.'),
		[KT2]: '// Same as web.\n'
	});
	assert.deepEqual(counts(swapped), counts(scanOf(base)), 'the totals hide it');
	const failures = check(swapped, BASE);
	assert.ok(failures.some((f) => f.includes('  + android/app/src/main/java/coffee/crema/ui/Other.kt:1: // Same as web.')), failures.join('\n'));
	assert.ok(failures.some((f) => f.includes('  - android/app/src/main/java/coffee/crema/ui/Thing.kt: // Mirrors the web `thing`.')), failures.join('\n'));
});

test('a constant swapped for another fails the same way', () => {
	const swapped = scanOf({
		[KT]: base[KT].replace('SHARED_MS', 'OTHER_MS'),
		[TS]: base[TS].replace('SHARED_MS', 'OTHER_MS')
	});
	const failures = check(swapped, BASE);
	assert.ok(failures.some((f) => f.startsWith('  + OTHER_MS ')), failures.join('\n'));
	assert.ok(failures.includes('  - SHARED_MS'), failures.join('\n'));
});

test('a count-only baseline asks to be rewritten', () => {
	const failures = check(scanOf(base), { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 });
	assert.equal(failures.length, 3);
	assert.ok(failures.every((f) => f.includes('holds a count, not the matches')));
});

test('against the base branch: a baseline that grew fails, an equal or lower one passes (#692)', () => {
	const grown = { ...BASE, mirrorComments: { ...BASE.mirrorComments, web: [...BASE.mirrorComments.web, 'web/src/x.ts: // same as android'] } };
	assert.deepEqual(checkAgainst(grown, BASE), [
		"mirror comments (web): the baseline holds 2, above the base branch's 1. The ratchet only goes down."
	]);
	assert.deepEqual(checkAgainst(BASE, BASE), []);
	assert.deepEqual(checkAgainst({ ...BASE, sharedConstants: [] }, BASE), []);
	// A base still in the count-only form compares by its counts.
	assert.deepEqual(checkAgainst(BASE, { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 }), []);
	assert.equal(checkAgainst(grown, { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 }).length, 1);
});
