/**
 * The store registry (`./registry`): every store the code names is in it, every
 * name in it is still used, and the restore plan's health list is the
 * registry's, in its order.
 */
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeLocks } from '#lib/testing/fake-locks.js';
import { noteStoreHealth, resetStorageStateForTest } from '#lib/utils/storage.js';
import { buildLocalState } from '#lib/restore/engine.js';
import { getHistorySource } from '#lib/history-source/source.js';
import {
	RESTORE_HEALTH_STORES,
	STORES,
	backupSections,
	namedBy,
	restoreHealthLines,
	type BackupSection,
	type StoreEntry
} from './registry';

const SRC = resolve('src');

/**
 * Names that start like a store's and aren't one, with why. A store name
 * found in the code must be registered or here.
 */
const NOT_STORES: Record<string, string> = {
	'crema.': "the reset's and the write freeze's key prefix",
	'crema-': "the reset's database prefix, and the Drive upload's multipart boundary",
	'crema.history.p3Rows': 'a `Symbol.for` key',
	'crema.visualizer.run': 'a Web Lock',
	'crema.visualizer.token-refresh': 'a Web Lock',
	'crema-restore': 'a Web Lock and a BroadcastChannel',
	'crema-machine-busy': 'a Web Lock',
	'crema-history-db': "a Web Lock (the SQLite history's owner) and its Worker's name",
	'crema-history-stage': 'a Web Lock',
	'crema-history-tab:': 'a Web Lock prefix',
	'crema-history-migrate': 'a Web Lock',
	'crema-web': "the MQTT username a password Crema makes goes with (#828)",
	'crema-web-': "the MQTT client id's prefix (#828)",
	'crema-recipe-local-writer': 'a Web Lock',
	'crema-recipe-app-owner': 'a Web Lock',
	'crema-backup-tmp:': "a temporary backup file's Web Lock prefix",
	'crema-reset': 'a BroadcastChannel',
	'crema-history-rpc': 'a BroadcastChannel',
	'crema-history-changes': 'a BroadcastChannel',
	'crema-snapshot-profiles': "a Worker's name",
	'crema-index': "a SQLite VFS's name (its directory is .crema-history-index)",
	'crema-db': "a SQLite VFS's name (its directory is .crema-history-db)",
	'crema-app': 'a Svelte context key',
	'crema-damaged-data.json': 'a download file name',
	'crema-backup-web-': 'a backup download file name',
	'crema-backup': 'a Drive search for backup file names'
};

/** Test code, generated code and the registry itself. */
function scanned(path: string): boolean {
	const rel = relative(SRC, path);
	if (!/\.(ts|js|svelte)$/.test(rel)) return false;
	if (/\.(vitest|test)\.ts$/.test(rel) || /-kit\.ts$/.test(rel)) return false;
	if (rel.startsWith('lib/testing/') || rel.startsWith('lib/wasm/')) return false;
	return rel !== 'lib/stores/registry.ts';
}

function sourceFiles(dir: string = SRC): string[] {
	const out: string[] = [];
	for (const name of readdirSync(dir)) {
		const path = join(dir, name);
		if (statSync(path).isDirectory()) out.push(...sourceFiles(path));
		else if (scanned(path)) out.push(path);
	}
	return out;
}

/** The code without its comments, roughly: enough that a name in prose isn't read as a use. */
function withoutComments(text: string): string {
	return text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:'"`\\])\/\/.*$/gm, '$1');
}

/**
 * Every string literal that starts like a store name, and the files it's in:
 * `crema.` anywhere; `crema-` and `.crema-` in modules only, as a component's
 * are its CSS classes. A template literal counts up to its first `${`.
 */
function namesInCode(): Map<string, Set<string>> {
	const found = new Map<string, Set<string>>();
	for (const path of sourceFiles()) {
		const pattern = path.endsWith('.svelte') ? /(['"`])(crema\.[^'"`$\s]*)/g : /(['"`])(\.?crema[.-][^'"`$\s]*)/g;
		for (const m of withoutComments(readFileSync(path, 'utf8')).matchAll(pattern)) {
			const files = found.get(m[2]) ?? new Set<string>();
			files.add(relative(SRC, path));
			found.set(m[2], files);
		}
	}
	return found;
}

/** The IndexedDB databases the code opens: every `…DB_NAME = '…'` constant. */
function databaseConstants(): Map<string, string> {
	const found = new Map<string, string>();
	for (const path of sourceFiles()) {
		const text = withoutComments(readFileSync(path, 'utf8'));
		for (const m of text.matchAll(/\b(\w*DB_NAME)\s*(?::\s*[\w<>[\]| ]+)?=\s*['"]([^'"]+)['"]/g)) {
			found.set(m[2], `${relative(SRC, path)} ${m[1]}`);
		}
	}
	return found;
}

describe('the store registry', () => {
	const code = namesInCode();
	const registered = new Set(STORES.map((s) => s.name));

	it('registers every store name the code uses', () => {
		const missing = [...code]
			.filter(([name]) => !registered.has(name) && !(name in NOT_STORES))
			.map(([name, files]) => `${name} (${[...files].join(', ')})`);
		expect(missing, 'register these in src/lib/stores/registry.ts, or list them as not stores').toEqual([]);
	});

	it('registers every IndexedDB database the code opens, as one', () => {
		const dbs = databaseConstants();
		expect(dbs.size).toBeGreaterThan(0);
		for (const [name, where] of dbs) {
			expect(STORES.find((s) => s.name === name)?.kind, `${where}`).toBe('indexedDB');
		}
	});

	it('names nothing the code no longer uses', () => {
		expect(STORES.map((s) => s.name).filter((name) => !code.has(name))).toEqual([]);
		expect(Object.keys(NOT_STORES).filter((name) => !code.has(name))).toEqual([]);
		expect(Object.keys(NOT_STORES).filter((name) => registered.has(name))).toEqual([]);
	});

	it('names each store once', () => {
		const seen = new Set<string>();
		for (const s of STORES) {
			const id = `${s.kind}:${s.name}`;
			expect(seen.has(id), id).toBe(false);
			seen.add(id);
		}
	});

	it('gives every backup section a store', () => {
		const every: Record<BackupSection, true> = {
			runs: true,
			profiles: true,
			beans: true,
			roasters: true,
			grinders: true,
			containers: true,
			recipes: true,
			customMethods: true,
			settings: true,
			profileMeta: true,
			recipeMeta: true,
			maintenance: true,
			visualizerPrefs: true,
			flowCalibration: true,
			deletedShots: true,
			shots: true,
			photos: true
		};
		expect([...backupSections()].sort()).toEqual(Object.keys(every).sort());
	});

	it('records the health of every key the restore plan reads it from', () => {
		const fromKey = STORES.filter((s) => s.restore?.from === 'key');
		expect(fromKey.filter((s) => !s.health).map((s) => s.name)).toEqual([]);
		for (const store of RESTORE_HEALTH_STORES) {
			expect(STORES.some((s) => s.restore?.health === store), store).toBe(true);
		}
	});

	it('reads a prefix entry for every key under it', () => {
		const prefixed = STORES.find((s) => s.prefix && s.name === 'crema.history.deletedShot:') as StoreEntry;
		expect(namedBy(prefixed, 'crema.history.deletedShot:placeholder-shot')).toBe(true);
		expect(namedBy(prefixed, 'crema.history.deletedShots.v1')).toBe(false);
	});
});

describe('the restore plan', () => {
	beforeEach(() => {
		localStorage.clear();
		resetStorageStateForTest();
	});

	it("reads the registry's health list, in the order it had before the registry", () => {
		expect(restoreHealthLines().map((l) => [l.store, l.name])).toEqual([
			['shots', 'crema-history'],
			['beans', 'crema.beans.v1'],
			['profiles', 'crema.profiles.custom.v1'],
			['recipes', 'crema.recipes.v1'],
			['customMethods', 'crema.brewMethods.custom.v1'],
			['settings', 'crema.settings.v1'],
			['maintenance', 'crema.maintenance.v2'],
			['profileMeta', 'crema.profiles.builtinOverrides.v1'],
			['profileMeta', 'crema.profiles.hiddenBuiltins.v1'],
			['recipeMeta', 'crema.recipes.builtinLastUsed.v1'],
			['recipeMeta', 'crema.brewRecipes.hiddenBuiltins.v1'],
			['flowCalibration', 'crema.flow-calibration.v1']
		]);
	});

	it("gives the plan every registered store's health, each from its own key", async () => {
		await getHistorySource().whenReady();
		const lines = restoreHealthLines();
		const base = (await buildLocalState(new FakeLocks() as never)).health as { store: string; health: string }[];
		expect(base.map((h) => h.store)).toEqual(lines.map((l) => l.store));
		// Each key's own health lands on its own line, and only there.
		for (const [i, line] of lines.entries()) {
			if (line.from !== 'key') continue;
			resetStorageStateForTest();
			// As a load that couldn't read it left it, and the one the plan
			// makes itself (the flow-calibration ledger's) finds it.
			noteStoreHealth(line.name, 'unavailable');
			const read = localStorage.getItem.bind(localStorage);
			const unreadable = vi.spyOn(localStorage, 'getItem').mockImplementation((key: string) => {
				if (key === line.name) throw new DOMException('denied', 'SecurityError');
				return read(key);
			});
			let health: { store: string; health: string }[];
			try {
				health = (await buildLocalState(new FakeLocks() as never)).health as typeof health;
			} finally {
				unreadable.mockRestore();
			}
			expect(
				health.map((h, j) => j === i || h.health !== 'unavailable'),
				line.name
			).toEqual(health.map(() => true));
			expect(health[i].health, line.name).toBe('unavailable');
		}
	});
});
