/**
 * The saver's headlines in a backup (#1368): the feeds with their links and
 * the switches, in one shape on both shells, and nothing else of the saver.
 */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { getSettingsStore } from '#lib/settings/index.js';
import { getSaverFeeds, resetSaverFeedsForTest, SAVER_HEADLINES_KEY } from '#lib/saver/feeds.svelte.js';
import { getSaverPrefs, resetSaverPrefsForTest, type SaverPrefs } from '#lib/saver/prefs.svelte.js';
import { buildBackupJsonl, restoreBackup } from './index';

const SECRET = 'synthetic-secret-token';
const URL_A = `https://feeds.example.org/a.xml?key=${SECRET}`;
const MINE: Partial<SaverPrefs> = {
	headlinesOn: true,
	wikipediaOn: false,
	headlinesAtOnce: 2,
	feeds: [{ key: 'key-1', url: URL_A, host: 'feeds.example.org', name: 'Coffee notes' }]
};
const BLOCK = { on: true, wikipedia: false, atOnce: 2, feeds: [{ url: URL_A, name: 'Coffee notes' }] };
const OTHER = { on: false, wikipedia: true, atOnce: 1, feeds: [] };

function fresh(): void {
	localStorage.clear();
	getSettingsStore().reset();
	resetSaverPrefsForTest();
	resetSaverFeedsForTest();
}

const bundle = (headlines: unknown, shell = 'web') =>
	[
		JSON.stringify({ kind: 'crema-backup/v1', createdAt: 1, beanCount: 0 }),
		JSON.stringify({ kind: 'settings', _shell: shell, common: { maxShotDurationS: 45 }, headlines })
	].join('\n');

const logs = (['log', 'info', 'warn', 'error', 'debug'] as const).map((level) => vi.spyOn(console, level));

beforeEach(fresh);
afterEach(() => {
	for (const log of logs) expect(JSON.stringify(log.mock.calls)).not.toContain(SECRET);
});

it('has the feeds and switches, alone makes a backup, and nothing else of the saver is in it', async () => {
	getSaverPrefs().update({ background: 'black', weatherOn: true, weatherPlace: { name: 'Lisbon', label: 'Lisbon, Portugal', latitude: 38.72, longitude: -9.14 } });
	expect(await buildBackupJsonl()).toBeNull();
	getSaverPrefs().update(MINE);
	const text = (await buildBackupJsonl())!.jsonl;
	const line = text.split('\n').find((l) => l.includes('"kind":"settings"'))!;
	expect(JSON.parse(line).headlines).toEqual(BLOCK);
	expect(text).not.toMatch(/Lisbon|key-1/);
});

it.each(['web', 'android'])('comes back from a backup of %s, and the saver here keeps the rest', async (shell) => {
	getSaverPrefs().update({ background: 'photos', brightness: 40 });
	const result = await restoreBackup(bundle(BLOCK, shell), 'wipe');
	expect(getSaverPrefs().current).toMatchObject({
		background: 'photos',
		brightness: 40,
		...MINE,
		feeds: [{ key: expect.any(String), url: URL_A, host: 'feeds.example.org', name: 'Coffee notes' }]
	});
	expect(JSON.stringify(result)).not.toContain(SECRET);
});

it('over its own feed it keeps the key and the last titles, and forgets the others', async () => {
	const reading = (key: string) => ({ key, source: `${key} · your feed`, items: [{ title: 'A title' }], atUnixMs: 1 });
	getSaverPrefs().update({ feeds: [...MINE.feeds!, { key: 'key-2', url: 'https://b.example.org/', host: 'b.example.org', name: 'B' }] });
	localStorage.setItem(SAVER_HEADLINES_KEY, JSON.stringify([reading('key-1'), reading('key-2')]));
	await restoreBackup(bundle(BLOCK), 'wipe');
	expect(getSaverPrefs().current).toMatchObject(MINE);
	expect(Object.keys(getSaverFeeds().readings)).toEqual(['key-1']);
	expect(JSON.parse(localStorage.getItem(SAVER_HEADLINES_KEY)!)).toEqual([reading('key-1')]);
});

it('a merge keeps the ones set up here, and a backup without any changes nothing', async () => {
	getSaverPrefs().update(MINE);
	await restoreBackup(bundle(OTHER), 'merge');
	for (const none of [undefined, null, 'x', []]) await restoreBackup(bundle(none), 'wipe');
	expect(getSettingsStore().current.maxShotDurationS).toBe(45);
	expect(getSaverPrefs().current).toMatchObject(MINE);
	fresh();
	await restoreBackup(bundle(BLOCK), 'merge');
	expect(getSaverPrefs().current.headlinesOn).toBe(true);
});

it('each link is checked as a pasted one, and a bad field is its default', async () => {
	const rows = [
		{ url: 'file:///data/x' },
		{ url: 'https://a:b@example.org/' },
		{ url: 7 },
		'x',
		null,
		{ name: 'none' },
		{ url: 'http://plain.example.org/', name: '\u202eevil\n' },
		{ url: 'https://plain.example.org/' },
		{ url: 'https://bare.example.org/', name: 3 },
		...[1, 2, 3, 4].map((i) => ({ url: `https://f${i}.example.org/`, name: `F${i}` }))
	];
	await restoreBackup(bundle({ on: 'maybe', wikipedia: false, atOnce: 99, feeds: rows }), 'wipe');
	const now = getSaverPrefs().current;
	expect(now).toMatchObject({ headlinesOn: false, wikipediaOn: false, headlinesAtOnce: 3 });
	expect(now.feeds.map((f) => [f.url, f.name])).toEqual([
		['https://plain.example.org/', 'evil'],
		['https://bare.example.org/', 'bare.example.org'],
		['https://f1.example.org/', 'F1'],
		['https://f2.example.org/', 'F2'],
		['https://f3.example.org/', 'F3']
	]);
});
