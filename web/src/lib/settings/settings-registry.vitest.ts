/**
 * `settings-registry.vitest` — the web settings store against the core's
 * settings registry (#663, the guardrail of #606): one table for both
 * shells. Every store key is a registry row (a shared `CommonSettings` field
 * or a web platform key), every row the web shows is stored, and every
 * "Soon" row names a row marked a placeholder for the web.
 */

import fs from 'node:fs';
import path from 'node:path';
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { settingsRegistryJson } from '#lib/wasm/de1_wasm.js';
import {
	DEFAULT_SETTINGS,
	settingsPlatformExtras,
	settingsToCommon,
	type Settings
} from './store.svelte';

interface Row {
	key: string;
	commonField: string | null;
	webKey: string | null;
	web: { kind: 'real' | 'placeholder' | 'absent' | 'platformForced'; reason?: string };
}

let rows: Row[] = [];

beforeAll(async () => {
	await initTestWasm();
	rows = JSON.parse(settingsRegistryJson()) as Row[];
});

/** `v` changed, whatever its type. */
function perturbed(v: unknown): unknown {
	if (typeof v === 'boolean') return !v;
	if (typeof v === 'number') return v + 1;
	if (typeof v === 'string') return `${v}x`;
	if (Array.isArray(v)) return [...v, { probe: 1 }];
	if (v && typeof v === 'object') return { ...v, probe: 1 };
	return 1;
}

describe('the settings registry', () => {
	it('lists every key the web stores', () => {
		const defaults = { ...DEFAULT_SETTINGS } as Settings;
		const platform = Object.keys(settingsPlatformExtras(defaults));
		const common = JSON.stringify(settingsToCommon(defaults));
		for (const key of Object.keys(defaults)) {
			if (platform.includes(key)) continue;
			// Any other key is stored as a shared CommonSettings field.
			const changed = { ...defaults, [key]: perturbed(defaults[key as keyof Settings]) };
			expect(JSON.stringify(settingsToCommon(changed)), `${key} reaches no CommonSettings field`).not.toBe(common);
		}
		const webKeys = rows.filter((r) => r.webKey !== null);
		expect(new Set(webKeys.map((r) => r.webKey))).toEqual(new Set(platform));
		for (const r of webKeys) expect(r.web.kind, r.key).not.toBe('absent');
	});

	it('names every CommonSettings field the web writes', () => {
		const fields = Object.keys(settingsToCommon({ ...DEFAULT_SETTINGS } as Settings));
		const listed = rows.filter((r) => r.commonField !== null);
		expect(new Set(listed.map((r) => r.commonField))).toEqual(new Set(fields));
		for (const r of listed) expect(r.web.kind, r.key).toBe('real');
	});

	it('marks every Soon row a web placeholder', () => {
		const named = new Set<string>();
		const walk = (dir: string): void => {
			for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
				const p = path.join(dir, e.name);
				if (e.isDirectory()) walk(p);
				else if (e.name.endsWith('.svelte')) {
					for (const m of fs.readFileSync(p, 'utf-8').matchAll(/\bsoon="([A-Z_]+)"/g)) named.add(m[1]);
				}
			}
		};
		walk(path.resolve('./src'));
		expect(named.size).toBeGreaterThan(0);
		const placeholders = rows.filter((r) => r.web.kind === 'placeholder').map((r) => r.key);
		expect(named).toEqual(new Set(placeholders));
	});
});
