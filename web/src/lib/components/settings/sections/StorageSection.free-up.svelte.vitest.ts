/**
 * #310 P6w: Free up space in Settings. It deletes only when the user says so:
 * one dialog (X44) says how many shots and about how much, with Back up
 * first inside it (on by default), and pinned shots always stay. A backup
 * that doesn't finish, or a dismissed dialog, deletes nothing.
 */
import '#lib/testing/dom-stubs.js';
import { afterAll, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { realSamples, realShot } from '#lib/testing/real-shots.js';
import { HistoryDb, META_MIGRATION } from '#lib/history/history-db.js';
import { writeDoneMarker } from '#lib/history/store-marker.js';
import { summarize } from '#lib/history/summary.js';
import { boot, freshStorage, stored } from '#lib/history/idb-test-kit.js';
import type { HistoryStore } from '#lib/history/store.svelte.js';
import { choiceText, confirmAction, confirmActionWith, type ConfirmOptions } from '#lib/components/shared/confirm-dialog.svelte.js';
import { exportBackup, lastBackupAt } from '#lib/backup/index.js';
import { p3RowsOf } from '#lib/history/p3-rows.js';

vi.mock('#lib/components/shared/confirm-dialog.svelte.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/components/shared/confirm-dialog.svelte.js')>()),
	confirmAction: vi.fn(async () => true),
	confirmActionWith: vi.fn(async () => ({ backup: 'yes' }))
}));
vi.mock('#lib/backup/index.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/backup/index.js')>()),
	exportBackup: vi.fn(async () => ({ shots: 20 }))
}));

let current: HistoryStore | null = null;
vi.mock('#lib/history/index.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history/index.js')>()),
	getHistoryStore: () => current
}));
const { default: StorageSection } = await import('./StorageSection.svelte');

const realIdb = (globalThis as { indexedDB?: unknown }).indexedDB;
beforeAll(async () => {
	await initTestWasm();
});
afterAll(() => {
	(globalThis as { indexedDB?: unknown }).indexedDB = realIdb;
});
beforeEach(() => {
	vi.mocked(confirmAction).mockReset().mockResolvedValue(true);
	vi.mocked(confirmActionWith).mockReset().mockResolvedValue({ backup: 'yes' });
	vi.mocked(exportBackup).mockReset().mockResolvedValue({ shots: 20 } as never);
});

/** The options the Free up space dialog opened with. */
const asked = (): ConfirmOptions => vi.mocked(confirmActionWith).mock.calls[0][1];

const settle = async (ms = 20) => {
	await new Promise((r) => setTimeout(r, ms));
	flushSync();
};

const DAY = 86_400_000;
const NOW = Date.UTC(2026, 10, 15, 12);

/** 20 shots a day apart, the oldest two of the ten past the cut pinned. */
async function seed() {
	freshStorage();
	const shots = Array.from({ length: 20 }, (_, i) => ({
		...realShot(i, realSamples(4, i)),
		completedAt: NOW - i * DAY,
		visualizerId: null,
		pinned: i === 18 || i === 19
	}));
	const db = new HistoryDb({ expectExisting: () => false });
	await db.putShots(
		shots.map((shot) => ({ shot, details: true })),
		summarize
	);
	await db.setMeta(META_MIGRATION, { state: 'done', sourceHash: '0:0', sourceIds: shots.map((s) => s.id) });
	db.close();
	writeDoneMarker(1, shots.length);
	const history = await boot();
	current = history;
	return { shots, history };
}

const midnightOf = (ms: number) => {
	const d = new Date(ms);
	d.setHours(0, 0, 0, 0);
	return d.getTime();
};

async function freeUpBefore(cut: number): Promise<{ target: HTMLElement; done: () => void }> {
	const target = document.body.appendChild(document.createElement('div'));
	const app = mount(StorageSection, { target });
	await settle();
	const input = target.querySelector<HTMLInputElement>('input[type="date"]')!;
	const d = new Date(cut);
	input.value = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
	[...target.querySelectorAll('button')].find((b) => b.textContent?.includes('Free up space'))!.click();
	await settle(50);
	return { target, done: () => unmount(app) };
}

it('previews the count in one dialog with Back up first on, then backs up and deletes the unpinned shots older than the date', async () => {
	const { shots, history } = await seed();
	// Shot 9's day, from midnight: shots 10 to 19 are older.
	const { target, done } = await freeUpBefore(midnightOf(shots[9].completedAt));
	expect(vi.mocked(confirmActionWith)).toHaveBeenCalledTimes(1);
	expect(vi.mocked(confirmActionWith).mock.calls[0][0]).toEqual({ type: 'freeUpSpace' });
	const o = asked();
	expect(o.title).toBe('Free up space?');
	expect(o.choices?.[0]).toMatchObject({ id: 'backup', value: 'yes' });
	expect(o.choices?.[0].options.map((x) => x.label)).toEqual(['To a file', 'Don’t back up']);
	expect(choiceText(o.confirmLabel!, { backup: 'yes' })).toBe('Back up, then delete 8');
	expect(choiceText(o.confirmLabel!, { backup: 'no' })).toBe('Delete 8 shots');
	expect(exportBackup).toHaveBeenCalledTimes(1);
	const message = choiceText(o.message, {});
	expect(message).toMatch(/^Delete 8 shots older than .* about \d+(\.\d)? KB\? 2 pinned shots older than that stay\./);
	const { rows } = await stored();
	expect(rows.size).toBe(12);
	for (const s of shots.slice(10, 18)) expect(rows.has(s.id), s.id).toBe(false);
	expect(rows.has(shots[18].id) && rows.has(shots[19].id)).toBe(true);
	expect(p3RowsOf(history).live).toHaveLength(12);
	expect(target.textContent).toContain('Deleted 8 shots.');
	done();
});

it('Don’t back up deletes without a backup', async () => {
	const { shots } = await seed();
	vi.mocked(confirmActionWith).mockResolvedValue({ backup: 'no' });
	const { target, done } = await freeUpBefore(midnightOf(shots[9].completedAt));
	expect(exportBackup).not.toHaveBeenCalled();
	expect((await stored()).rows.size).toBe(12);
	expect(target.textContent).toContain('Deleted 8 shots.');
	done();
});

it('a backup that doesn’t finish, or a dismissed dialog, deletes nothing', async () => {
	for (const step of ['backup fails', 'dismissed'] as const) {
		const { history } = await seed();
		if (step === 'backup fails') vi.mocked(exportBackup).mockResolvedValue(null);
		if (step === 'dismissed') vi.mocked(confirmActionWith).mockResolvedValue(null);
		const { target, done } = await freeUpBefore(midnightOf(NOW - 9 * DAY));
		expect((await stored()).rows.size, step).toBe(20);
		expect(p3RowsOf(history).live, step).toHaveLength(20);
		if (step === 'backup fails') expect(target.textContent).toContain('nothing was deleted');
		done();
		vi.mocked(confirmActionWith).mockResolvedValue({ backup: 'yes' });
		vi.mocked(exportBackup).mockResolvedValue({ shots: 20 } as never);
	}
});

/** A backup that finished, written with `gaps`. */
const backupWith = (gaps: Record<string, unknown>) =>
	({ profiles: 0, beans: 0, roasters: 0, shots: 19, omitted: [], degraded: [], noCurves: 0, noCurveIds: [], missing: [], largeInMemory: false, ...gaps }) as never;

it('#437 B1: a shot the "Back up first" backup left out is kept, and said so', async () => {
	const { shots } = await seed();
	// The backup finished, but the core couldn't write shot 12, so it isn't in the file.
	vi.mocked(exportBackup).mockResolvedValue(backupWith({ omitted: [{ kind: 'shot', index: 12, id: shots[12].id }] }));
	const { target, done } = await freeUpBefore(midnightOf(shots[9].completedAt));
	expect(exportBackup).toHaveBeenCalledTimes(1);
	// Asked once, before the backup: up to 8 go, and only what the backup holds whole does.
	expect(choiceText(asked().message, {})).toMatch(/^Delete 8 shots older than/);
	const { rows } = await stored();
	expect(rows.has(shots[12].id), 'shot 12 is in no backup').toBe(true);
	for (const s of [10, 11, 13, 14, 15, 16, 17]) expect(rows.has(shots[s].id), String(s)).toBe(false);
	expect(rows.size).toBe(13);
	// The backup's own summary, and Last backup moves.
	expect(target.textContent).toContain('Backed up — ');
	expect(target.textContent).toContain('1 shot couldn’t be read and was left out.');
	expect(target.textContent).toContain('One of these shots couldn’t be backed up and was kept.');
	expect(lastBackupAt()).not.toBeNull();
	done();
});

it('#437 B1: shots the backup wrote without their curve are kept too', async () => {
	const { shots } = await seed();
	vi.mocked(exportBackup).mockResolvedValue(backupWith({ noCurves: 2, noCurveIds: [shots[11].id, shots[16].id] }));
	const { target, done } = await freeUpBefore(midnightOf(shots[9].completedAt));
	expect(target.textContent).toContain('2 of these shots couldn’t be backed up and were kept.');
	const { rows } = await stored();
	expect(rows.has(shots[11].id) && rows.has(shots[16].id)).toBe(true);
	expect(rows.size).toBe(14);
	expect(target.textContent).toContain('2 shots were backed up without their curve.');
	done();
});

it('#437 B1: a backup that can’t say which shots it holds whole deletes nothing', async () => {
	for (const gaps of [{ omitted: [{ kind: 'shot', index: 3, id: null }] }, { noCurves: 1, noCurveIds: undefined }, { missing: ['shot history'] }]) {
		const { history } = await seed();
		vi.mocked(confirmActionWith).mockClear();
		vi.mocked(exportBackup).mockResolvedValue(backupWith(gaps));
		const { target, done } = await freeUpBefore(midnightOf(NOW - 9 * DAY));
		expect(confirmActionWith, JSON.stringify(gaps)).toHaveBeenCalledTimes(1);
		expect((await stored()).rows.size).toBe(20);
		expect(p3RowsOf(history).live).toHaveLength(20);
		expect(target.textContent).toContain('nothing was deleted');
		done();
	}
});

it('X42: a portable backup omitted active-linked shots; no unverified delete is offered', async () => {
	const { shots, history } = await seed();
	vi.mocked(exportBackup).mockResolvedValue(backupWith({ omittedActive: 1 }));
	const { target, done } = await freeUpBefore(midnightOf(shots[9].completedAt));
	expect(exportBackup).toHaveBeenCalledTimes(1);
	expect(confirmActionWith).toHaveBeenCalledTimes(1);
	expect((await stored()).rows.size).toBe(20);
	expect(p3RowsOf(history).live).toHaveLength(20);
	expect(target.textContent).toContain('An in-progress recipe and its linked shot were left out.');
	expect(target.textContent).toContain('nothing was deleted.');
	done();
});
