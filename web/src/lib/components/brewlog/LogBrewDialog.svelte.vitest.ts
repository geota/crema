/**
 * Log brew records what a shot records (REVIEW-FINAL S2, S4): the active
 * grinder's id and name, the grind on its scale (0 is a grind), and a bag
 * snapshot without the bag's legacy grind and grinder.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { blankBean, getBeanStore } from '#lib/bean/index.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import type { AnyShot } from '#lib/history/model.js';
import { dismissConfirm, getActiveDialog, resolveActive } from '#lib/components/shared/confirm-dialog.svelte.js';
import LogBrewDialog from './LogBrewDialog.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { getHistoryReads } from '#lib/history/reads.svelte.js';
import { p3RowsOf } from '#lib/history/p3-rows.js';

vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));
vi.mock('#lib/bean/bag-empty-prompt.js', () => ({ promptBagEmpty: () => {} }));
vi.mock('$app/navigation', () => ({ goto: vi.fn(async () => {}), beforeNavigate: () => {} }));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

beforeAll(async () => {
	await initTestWasm();
});

let host: ReturnType<typeof mount> | null = null;

beforeEach(() => {
	localStorage.clear();
	getBeanStore().clearAll();
	getHistoryStore().clearAllShots();
});

afterEach(() => {
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
});

/** Open the dialog with `prefill`, press Save, and return the logged row. */
function logBrew(prefill: Record<string, unknown>): AnyShot {
	const saved = vi.fn<(shot: AnyShot) => void>();
	host = mount(WithAppContext, {
		target: document.body,
		props: { app: null, component: LogBrewDialog, props: { onClose: () => {}, onSaved: saved, prefill } }
	});
	flushSync();
	const save = [...document.querySelectorAll<HTMLButtonElement>('button.bl-btn-primary')].at(-1)!;
	save.click();
	flushSync();
	expect(saved).toHaveBeenCalledOnce();
	return saved.mock.calls[0][0];
}

describe('Log brew', () => {
	it('stamps the active grinder, as a shot does (REVIEW-FINAL S4)', () => {
		const library = getBeanStore();
		const ek43 = library.addGrinder('EK43')!;
		library.setActiveGrinder(ek43.id);
		const row = logBrew({ method: 'pourover', dose: 15, grinderSetting: '22', beanId: null });
		expect(row.grinderId).toBe(ek43.id);
		expect(row.grinderModel).toBe('EK43');
		expect(row.metadata.grinderSetting).toBe('22');
	});

	it('logs a brew while the history can’t be used, with defaults that need no past one (#1343)', () => {
		const history = getHistoryStore();
		logBrew({ method: 'chemex', dose: 37, beanId: null });
		if (host) unmount(host);
		host = null;
		const loaded = vi.spyOn(history, 'loaded', 'get').mockReturnValue(false);
		const health = vi.spyOn(history, 'health', 'get').mockReturnValue('unavailable');
		const now = vi.spyOn(getHistoryReads(), 'now');
		try {
			const row = logBrew({ beanId: null });
			expect(row.brewMethod, 'the last one used is a setting').toBe('chemex');
			expect(row.metadata.dose).toBeGreaterThan(0);
			expect(row.metadata.dose, 'not the last brew’s').not.toBe(37);
			expect(now).not.toHaveBeenCalled();
		} finally { for (const spy of [loaded, health, now]) spy.mockRestore(); }
	});

	it('keeps a grind of 0', () => {
		const library = getBeanStore();
		const ek43 = library.addGrinder('EK43')!;
		library.setActiveGrinder(ek43.id);
		const row = logBrew({ method: 'pourover', dose: 15, grinderSetting: '0', beanId: null });
		expect(row.metadata.grinderSetting).toBe('0');
	});

	it('with no grinder stamps none, and an unset grind records none', () => {
		const row = logBrew({ method: 'pourover', dose: 15, beanId: null });
		expect(row.grinderId ?? null).toBeNull();
		expect(row.grinderModel ?? null).toBeNull();
		expect(row.metadata.grinderSetting ?? null).toBeNull();
	});

	it('snapshots the bag without its legacy grind and grinder (REVIEW-FINAL S2)', () => {
		const library = getBeanStore();
		library.upsertBean({ ...blankBean('bean:a'), name: 'A', grinderSetting: '14', grinder: 'Niche', notes: 'jammy' });
		const row = logBrew({ method: 'pourover', dose: 15, beanId: 'bean:a' });
		expect(row.bean?.beanId).toBe('bean:a');
		expect(row.bean?.notes).toBe('jammy');
		expect(row.bean).not.toHaveProperty('grinderSetting');
		expect(row.bean).not.toHaveProperty('grinder');
		expect(row.metadata.grinderSetting ?? null, 'the legacy field does not seed the grind').toBeNull();
	});
});

describe('closing Log brew (#602)', () => {
	const onClose = vi.fn<() => void>();
	const at = (selector: string) => document.querySelector<HTMLElement>(selector)!;
	const ways: Record<string, () => void> = {
		Cancel: () => at('.bl-foot .bl-btn-ghost').click(),
		'the X': () => at('.bl-x').click(),
		'the scrim': () => at('.bl-scrim').click(),
		Escape: () => void at('.bl-dialog').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
	};

	function open(prefill: Record<string, unknown> = { method: 'pourover', dose: 15, notes: 'jammy', beanId: null }): void {
		onClose.mockReset();
		host = mount(WithAppContext, { target: document.body, props: { app: null, component: LogBrewDialog, props: { onClose, prefill } } });
		flushSync();
	}
	function type(selector: string, value: string): void {
		const input = at(selector) as HTMLInputElement;
		input.value = value;
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
	}
	async function settled(): Promise<void> {
		for (let i = 0; i < 4; i++) await tick();
	}

	afterEach(() => {
		const d = getActiveDialog();
		if (d) dismissConfirm(d.options);
	});

	it.each(Object.keys(ways))('%s closes an unchanged form, and asks first once it changed', async (way) => {
		open();
		ways[way]();
		await settled();
		expect(getActiveDialog()).toBeNull();
		expect(onClose).toHaveBeenCalledOnce();

		onClose.mockReset();
		type('.bl-area', 'sour');
		ways[way]();
		await settled();
		expect(onClose).not.toHaveBeenCalled();
		dismissConfirm(getActiveDialog()!.options);
		await settled();
		expect(onClose, 'kept').not.toHaveBeenCalled();
		ways[way]();
		await settled();
		resolveActive(true);
		await settled();
		expect(onClose, 'discarded').toHaveBeenCalledOnce();
	});

	it('a value put back is no change, and neither is the clock moving on', async () => {
		vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] });
		try {
			open();
			type('.bl-input-mono', '3:00');
			type('.bl-input-mono', '');
			vi.advanceTimersByTime(120_000);
			flushSync();
		} finally {
			vi.useRealTimers();
		}
		ways.Cancel();
		await settled();
		expect(getActiveDialog()).toBeNull();
		expect(onClose).toHaveBeenCalledOnce();
	});

	it('seeds that come late are no change, but what was typed before them is', async () => {
		const row = logBrew({ method: 'aeropress', dose: 14, waterG: 200, beanId: null });
		unmount(host!);
		const reads = getHistoryReads();
		const now = vi.spyOn(reads, 'now').mockReturnValue(undefined);
		try {
			for (const typed of [false, true]) {
				let land!: (rows: unknown) => void;
				const answer = vi.spyOn(reads, 'answer').mockReturnValue(new Promise((r) => (land = r)) as never);
				open({});
				if (typed) type('.bl-input-mono', '3:00');
				land([row]);
				await settled();
				flushSync();
				expect(at('.bl-chip[aria-checked="true"]').textContent).toContain('AeroPress');
				ways.Cancel();
				await settled();
				expect(getActiveDialog() !== null, `typed: ${typed}`).toBe(typed);
				answer.mockRestore();
				if (!typed) unmount(host!);
			}
		} finally {
			now.mockRestore();
		}
	});

	it('another method asks, and a logged brew never does', async () => {
		open();
		at('.bl-chip[aria-checked="false"]').click();
		flushSync();
		ways.Cancel();
		await settled();
		expect(getActiveDialog()).not.toBeNull();
		dismissConfirm(getActiveDialog()!.options);
		await settled();

		at('.bl-foot .bl-btn-primary').click();
		flushSync();
		await settled();
		expect(getActiveDialog()).toBeNull();
		expect(onClose).toHaveBeenCalledOnce();
	});
});
