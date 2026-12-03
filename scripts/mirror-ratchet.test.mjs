// Unit check for scripts/mirror-ratchet.mjs (#652), on a sample tree:
// `node --test scripts/mirror-ratchet.test.mjs`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { check, counts, scan } from './mirror-ratchet.mjs';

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

test('counts mirror comments per shell and constants defined in both', () => {
	const root = tree(base);
	try {
		const result = scan(root);
		assert.deepEqual(counts(result), { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 });
		assert.match(result.shared[0], /^SHARED_MS /);
		assert.deepEqual(check(result, counts(result)), []);
	} finally {
		rmSync(root, { recursive: true });
	}
});

test('one added "Mirrors the web" comment fails and prints it', () => {
	const root = tree({ ...base, [KT]: `${base[KT]}/** Mirrors the web's rule. */\n` });
	try {
		const failures = check(scan(root), { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 });
		assert.equal(failures.length, 3);
		assert.match(failures[0], /mirror comments \(android\): 2, above the baseline 1/);
		assert.ok(failures.some((f) => f.includes("Thing.kt:4: /** Mirrors the web's rule. */")));
	} finally {
		rmSync(root, { recursive: true });
	}
});

test('a constant newly defined in both shells fails', () => {
	const root = tree({ ...base, [TS]: `${base[TS]}export const ONLY_HERE = 1;\n` });
	try {
		const failures = check(scan(root), { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 });
		assert.match(failures[0], /constants defined in both shells: 2, above the baseline 1/);
		assert.ok(failures.some((f) => f.includes('ONLY_HERE')));
	} finally {
		rmSync(root, { recursive: true });
	}
});

test('one removed comment demands a baseline update', () => {
	const root = tree({ ...base, [TS]: base[TS].replace('/** As Android does. */\n', '') });
	try {
		const failures = check(scan(root), { mirrorComments: { web: 1, android: 1 }, sharedConstants: 1 });
		assert.deepEqual(failures, [
			'mirror comments (web): 0, below the baseline 1. Lower the baseline in this change (--write).'
		]);
	} finally {
		rmSync(root, { recursive: true });
	}
});
