import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getBeanStore, type Bean } from '#lib/bean/index.js';
import { LIBRARY_IMPORT_RULE, MERGE_RULE } from '#lib/bean/import-rules.js';
import { getHistoryStore } from '#lib/history/index.js';
import { heldBags } from '#lib/testing/held-bags.js';
import BeanImportDialog from './BeanImportDialog.svelte';

/**
 * F11b: Android's bean export (`crema-beans.crema.jsonl`, the core's Crema
 * JSONL) imports on web through the real import dialog. The fixture in
 * `core/de1-domain/tests/fixtures/beans/` was written by Android's
 * `beanLibraryJsonl` (`BeanInterchangeTest.kt`).
 */
const FIXTURE = resolve(
	process.cwd(),
	'../core/de1-domain/tests/fixtures/beans/android-beans.crema.jsonl'
);

async function settle(until: () => boolean): Promise<void> {
	for (let i = 0; i < 50 && !until(); i++) {
		await new Promise((r) => setTimeout(r, 10));
		await tick();
	}
}

describe('BeanImportDialog: an Android bean export (F11b)', () => {
	let component: ReturnType<typeof mount> | null = null;
	beforeEach(async () => {
		await initTestWasm();
		getBeanStore().clearAll();
		localStorage.clear();
	});
	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	/** Open the dialog, pick the Android file and press Import; returns the button's label. */
	async function importFixture(): Promise<string> {
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(BeanImportDialog, { target, props: { onClose: () => {} } });
		flushSync();

		const input = target.querySelector<HTMLInputElement>('input[type="file"]')!;
		const file = new File([readFileSync(FIXTURE, 'utf8')], 'crema-beans.crema.jsonl');
		Object.defineProperty(input, 'files', { value: [file], configurable: true });
		input.dispatchEvent(new Event('change', { bubbles: true }));

		const importButton = (): HTMLButtonElement | undefined =>
			[...target.querySelectorAll('button')].find((b) => /^\s*Import \d/.test(b.textContent ?? ''));
		await settle(() => importButton() !== undefined);
		const label = importButton()?.textContent?.trim() ?? '';
		importButton()!.click();
		await settle(() => !importButton());
		return label;
	}

	it('imports every bean and roaster from the Android file', async () => {
		expect(await importFixture()).toMatch(/Import 2 items/);
		await settle(() => getBeanStore().beans.length > 0);

		const library = getBeanStore();
		expect(library.beans.map((b) => b.id).sort()).toEqual(['bean:android-1', 'bean:android-2']);
		const halo = library.getBean('bean:android-1')!;
		expect(halo.name).toBe('Halo Hambela');
		expect(halo.roasterId).toBe('roaster:android-1');
		expect(halo.tags).toEqual(['comp', 'washed']);
		expect([halo.frozenOn, halo.defrostedOn]).toEqual(['2026-09-05', '2026-09-20']);
		expect(halo.visualizerId).toBe('vb-1');
		expect(halo.metadata).toEqual({ note: 'kept' });
		expect(library.getBean('bean:android-2')?.favourite).toBe(true);
		expect(library.roasters.map((r) => [r.id, r.name, r.city])).toEqual([
			['roaster:android-1', 'Onyx', 'Rogers']
		]);
	});

	// F11c: the core merge rule decides a shared id — the newer row wins.
	it('re-importing updates older library rows and keeps newer ones', async () => {
		const fixtureBeans = readFileSync(FIXTURE, 'utf8')
			.split('\n')
			.filter((l) => l.includes('"kind":"bean"'))
			.map((l) => JSON.parse(l) as Bean);
		const [halo, house] = fixtureBeans;
		getBeanStore().bulkAdd(
			[
				{ ...halo, name: 'Halo (older here)', updatedAt: halo.updatedAt - 1 },
				{ ...house, name: 'House (edited here)', updatedAt: house.updatedAt + 1 }
			],
			[]
		);
		expect(await importFixture()).toMatch(/Import 1 item\b/);
		await settle(() => getBeanStore().getBean('bean:android-1')?.name === 'Halo Hambela');
		expect(getBeanStore().getBean('bean:android-1')?.name).toBe('Halo Hambela');
		expect(getBeanStore().getBean('bean:android-2')?.name).toBe('House (edited here)');
		expect(getBeanStore().beans).toHaveLength(2);
	});

	it('a bag here whose weight can\'t be set now is left as it is and named; the new one goes in (X70)', async () => {
		const [halo] = readFileSync(FIXTURE, 'utf8').split('\n').filter((l) => l.includes('"kind":"bean"')).map((l) => JSON.parse(l) as Bean);
		getBeanStore().bulkAdd([{ ...halo, name: 'Halo (older here)', remaining: 7, updatedAt: halo.updatedAt - 1 }], []);
		getBeanStore().bagsAreHistorys();
		try {
			await importFixture();
			await settle(() => document.body.textContent!.includes('Not updated'));
			expect(document.body.textContent).toMatch(/Not updated: Halo Hambela\. History isn’t available/);
			expect(getBeanStore().getBean('bean:android-1')).toMatchObject({ name: 'Halo (older here)', remaining: 7 });
			expect(getBeanStore().getBean('bean:android-2')).toBeTruthy();
		} finally { getBeanStore().bagsAreOwn(); }
	});

	it('a shot that lands from a bag here meanwhile makes it newer than the file: it keeps its weight and is named (X70)', async () => {
		const [halo] = readFileSync(FIXTURE, 'utf8').split('\n').filter((l) => l.includes('"kind":"bean"')).map((l) => JSON.parse(l) as Bean);
		getBeanStore().bulkAdd([{ ...halo, name: 'Halo (older here)', bagSize: 100, remaining: 70, updatedAt: halo.updatedAt - 1 }], []);
		const held = await heldBags(getBeanStore());
		const land = vi.spyOn(getHistoryStore(), 'landTakes').mockImplementation(async () => {
			held.take('bean:android-1', 18);
			return true;
		});
		try {
			await importFixture();
			await settle(() => document.body.textContent!.includes('Not updated'));
			expect(document.body.textContent).toMatch(/Not updated: Halo Hambela\. Changed here since/);
			expect(held.of('bean:android-1')).toEqual({ remaining: 52, bagSize: 100 });
			expect(getBeanStore().getBean('bean:android-1')).toMatchObject({ name: 'Halo (older here)', remaining: 52 });
			expect(getBeanStore().getBean('bean:android-2')).toBeTruthy();
		} finally {
			land.mockRestore();
			held.release();
		}
	});
});

describe('the import menus say which rule applies (REVIEW-FINAL-2 N8)', () => {
	let component: ReturnType<typeof mount> | null = null;
	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('the library import says a newer copy replaces a bag; Merge says it only adds', () => {
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(BeanImportDialog, { target, props: { onClose: () => {} } });
		flushSync();
		expect(target.querySelector('.bd-rule')?.textContent).toBe(LIBRARY_IMPORT_RULE);
		expect(LIBRARY_IMPORT_RULE).toContain('replaced when the file\'s copy is newer');
		expect(MERGE_RULE).toMatch(/^Adds only what you don't have yet; .*even when the backup's copy is newer\.$/);
	});
});
