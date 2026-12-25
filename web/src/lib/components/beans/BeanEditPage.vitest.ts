/**
 * The bag and roaster editors keep a draft until Save (save-boundaries review
 * F2, 2026-11-21): typing writes nothing, Save applies only the fields changed
 * onto the row as it is now (a shot's debit during the edit stands), Cancel
 * really discards, and leaving with unsaved changes asks first. Before the
 * fix an existing bag was written on every keystroke and Cancel discarded
 * nothing.
 */

import 'fake-indexeddb/auto';
import '#lib/testing/dom-stubs.js';
import { Blob as NodeBlob } from 'node:buffer';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { flushSync, mount, tick, unmount, type Component } from 'svelte';

type Nav = {
	type: string;
	willUnload: boolean;
	delta?: number;
	to: { url: URL } | null;
	cancel: () => void;
};
const nav = vi.hoisted(() => ({ hooks: [] as ((n: unknown) => void)[], goto: vi.fn(async () => {}) }));
vi.mock('$app/navigation', () => ({
	goto: nav.goto,
	afterNavigate: () => {},
	beforeNavigate: (fn: (n: unknown) => void) => nav.hooks.push(fn)
}));
vi.mock('#lib/shell/app-context.js', () => ({
	getCremaAppContext: () => () => ({ services: null, app: null })
}));
// The core merge, as it is, unless a test makes it refuse the stored row.
const merge = vi.hoisted(() => ({ fail: false }));
// Every bag pick the editor makes, run through to the real one.
const picks = vi.hoisted(() => ({ calls: [] as unknown[][] }));
vi.mock('#lib/bean/index.js', async (importOriginal) => {
	const real = await importOriginal<typeof import('#lib/bean/index.js')>();
	return {
		...real,
		mergeBeanEdit: (...args: Parameters<typeof real.mergeBeanEdit>) => {
			if (merge.fail) throw new Error('a row the core cannot read');
			return real.mergeBeanEdit(...args);
		},
		activateBean: (...args: Parameters<typeof real.activateBean>) => {
			picks.calls.push(args);
			return real.activateBean(...args);
		}
	};
});

import {
	beanImageRefFor,
	blankBean,
	blankRoaster,
	getBeanImageStore,
	getBeanStore,
	type Bean
} from '#lib/bean/index.js';
import { dismissConfirm, getActiveDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { getHistoryStore } from '#lib/history/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { heldBags } from '#lib/testing/held-bags.js';
import { changeEveryField } from '#lib/testing/edit-every-field.js';
import BeanEditPage from './BeanEditPage.svelte';
import RoasterEditor from './RoasterEditor.svelte';

const library = getBeanStore();
let component: ReturnType<typeof mount> | null = null;

function bag(): Bean {
	const roaster = { ...blankRoaster('Onyx'), id: 'roaster:onyx' };
	library.upsertRoaster(roaster);
	const b: Bean = {
		...blankBean('bean:a'),
		name: 'Guji',
		roasterId: roaster.id,
		roastedOn: '2026-11-01',
		bagSize: 250,
		remaining: 200
	};
	library.upsertBean(b);
	return library.getBean('bean:a')!;
}

function mountEditor(c: typeof BeanEditPage | typeof RoasterEditor, props: Record<string, unknown>): HTMLElement {
	const target = document.createElement('div');
	document.body.appendChild(target);
	component = mount(c as Component<Record<string, unknown>>, { target, props });
	flushSync();
	return target;
}

function button(root: HTMLElement, text: string): HTMLButtonElement {
	const b = [...root.querySelectorAll('button')].find((el) => el.textContent?.trim() === text);
	if (!b) throw new Error(`no ${text} button`);
	return b;
}

function type(input: HTMLInputElement, value: string): void {
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
}

/** The text input showing `value` (Svelte sets `value` as a property). */
function inputWith(root: HTMLElement, value: string): HTMLInputElement {
	const el = [...root.querySelectorAll('input')].find((i) => i.value === value);
	if (!el) throw new Error(`no input showing ${value}`);
	return el;
}

/** Answer the open dialog, and close it as the dialog host would. */
function answer(value: boolean): void {
	const d = getActiveDialog();
	if (!d) throw new Error('no dialog open');
	d.resolve(value);
	dismissConfirm(d.options);
}

function navigation(over: Partial<Nav> = {}): Nav {
	return { type: 'link', willUnload: false, to: { url: new URL('http://localhost/brew') }, cancel: vi.fn(), ...over };
}

beforeEach(() => {
	localStorage.clear();
	library.clearAll();
	merge.fail = false;
	picks.calls.length = 0;
	for (const t of getToasts()) dismissToast(t.id);
	nav.hooks.length = 0;
	nav.goto.mockClear();
});

afterEach(() => {
	const open = getActiveDialog();
	if (open) dismissConfirm(open.options);
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

describe('the bag editor keeps a draft', () => {
	it('typing writes nothing; Save writes the edit onto the bag as it is now', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		const name = inputWith(root, 'Guji');
		type(name, 'Guji Natural');
		expect(library.getBean('bean:a')!.name, 'nothing written while typing').toBe('Guji');

		// A shot debits the bag while the editor is open.
		library.debitBean('bean:a', 18);
		expect(library.getBean('bean:a')!.remaining).toBe(182);

		button(root, 'Save').click();
		await tick();
		await tick();
		const saved = library.getBean('bean:a')!;
		expect(saved.name).toBe('Guji Natural');
		expect(saved.remaining, 'the debit during the edit stands').toBe(182);
		expect(saved.roasterId).toBe('roaster:onyx');
	});

	it('Cancel asks when there are changes, and discarding leaves the bag as it was', async () => {
		const before = bag();
		const root = mountEditor(BeanEditPage, { bean: before });
		type(inputWith(root, 'Guji'), 'Renamed');
		button(root, 'Cancel').click();
		await tick();
		const dialog = getActiveDialog();
		expect(dialog?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		answer(true);
		await tick();
		expect(library.getBean('bean:a')).toEqual(before);
	});

	it('Cancel with no changes leaves without asking', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		button(root, 'Cancel').click();
		await tick();
		expect(getActiveDialog()).toBeNull();
		expect(nav.goto).toHaveBeenCalled();
	});

	it('leaving with unsaved changes asks first, and Discard goes on', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		const clean = navigation();
		for (const h of nav.hooks) h(clean);
		expect(clean.cancel, 'nothing to lose: no question').not.toHaveBeenCalled();

		type(inputWith(root, 'Guji'), 'Renamed');
		const away = navigation();
		for (const h of nav.hooks) h(away);
		expect(away.cancel).toHaveBeenCalled();
		const dialog = getActiveDialog();
		expect(dialog?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		answer(true);
		await tick();
		await tick();
		expect(nav.goto).toHaveBeenCalledWith(away.to!.url);
		expect(library.getBean('bean:a')!.name).toBe('Guji');

	});

	it("closing the tab with unsaved changes gets the browser's prompt", () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		type(inputWith(root, 'Guji'), 'Renamed');
		const unload = navigation({ type: 'leave', willUnload: true, to: null });
		for (const h of nav.hooks) h(unload);
		expect(unload.cancel).toHaveBeenCalled();
		expect(getActiveDialog()).toBeNull();
	});

	it('a bigger bag size keeps the grams left of a bag in use (GEN2)', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		button(root, '340g').click();
		flushSync();
		button(root, 'Save').click();
		await tick();
		await tick();
		const saved = library.getBean('bean:a')!;
		expect(saved.bagSize).toBe(340);
		expect(saved.remaining).toBe(200);
	});

	/** The Remaining stepper's shown value ("Remaining: 0 g, edit"). */
	function shownRemaining(root: HTMLElement): string | null {
		return root.querySelector('button[aria-label^="Remaining: "]')?.textContent?.trim() ?? null;
	}

	it('resizing a bag that ran out leaves it empty: a resize is not a refill (REVIEW-CORE H6)', async () => {
		library.saveEditedBean({ ...bag(), remaining: 0 }, true);
		const root = mountEditor(BeanEditPage, { bean: library.getBean('bean:a')! });
		button(root, '340g').click();
		flushSync();
		expect(shownRemaining(root), 'shown as it will be saved').toBe('0');
		button(root, 'Save').click();
		await tick();
		await tick();
		const saved = library.getBean('bean:a')!;
		expect(saved.bagSize).toBe(340);
		expect(saved.remaining, 'still empty, as on Android').toBe(0);
	});

	it('a bag with no size before starts full at its first size', async () => {
		library.saveEditedBean({ ...bag(), bagSize: 0, remaining: 0 }, true);
		const root = mountEditor(BeanEditPage, { bean: library.getBean('bean:a')! });
		button(root, '340g').click();
		flushSync();
		expect(shownRemaining(root)).toBe('340');
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.getBean('bean:a')!.remaining).toBe(340);
	});

	it('renaming a bag with no size keeps what it has left (X70)', async () => {
		library.saveEditedBean({ ...bag(), bagSize: 0, remaining: 90 }, true);
		const root = mountEditor(BeanEditPage, { bean: library.getBean('bean:a')! });
		type(inputWith(root, 'Guji'), 'Renamed');
		expect(shownRemaining(root)).toBe('90');
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.getBean('bean:a')).toMatchObject({ name: 'Renamed', bagSize: 0, remaining: 90 });
	});

	it('Remaining set in the editor stands over a resize', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		root.querySelector<HTMLButtonElement>('button[aria-label="Increase Remaining"]')!.click();
		flushSync();
		button(root, '340g').click();
		flushSync();
		expect(shownRemaining(root)).toBe('201');
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.getBean('bean:a')!.remaining).toBe(201);
	});

	it('where history holds the weights and can\'t be used, all but the weight is saved, and the person is told (X70)', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		library.bagsAreHistorys();
		onTestFinished(() => library.bagsAreOwn());
		type(inputWith(root, 'Guji'), 'Guji Natural');
		root.querySelector<HTMLButtonElement>('button[aria-label="Increase Remaining"]')!.click();
		flushSync();
		button(root, 'Save').click();
		await vi.waitFor(() => expect(getToasts().map((t) => t.message)).toContain('History isn’t available, so the bag’s weight can’t be changed.'));
		expect(library.getBean('bean:a')).toMatchObject({ name: 'Guji Natural', remaining: 200 });
	});

	it('while a shot still waits, nothing is saved and the page stays open; then all of it is (X70)', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		const held = await heldBags(library);
		onTestFinished(() => held.release());
		const land = vi.spyOn(getHistoryStore(), 'landTakes').mockResolvedValue(false);
		onTestFinished(() => land.mockRestore());
		type(inputWith(root, 'Guji'), 'Guji Natural');
		root.querySelector<HTMLButtonElement>('button[aria-label="Increase Remaining"]')!.click();
		flushSync();
		const typed = shownRemaining(root);
		button(root, 'Save').click();
		await vi.waitFor(() => expect(getToasts().map((t) => t.message)).toContain('Still saving a shot. Try again in a moment.'));
		await tick();
		expect(library.getBean('bean:a')).toMatchObject({ name: 'Guji', remaining: 200 });
		expect(nav.goto).not.toHaveBeenCalled();
		expect(shownRemaining(root)).toBe(typed);
		land.mockResolvedValue(true);
		button(root, 'Save').click();
		await vi.waitFor(() => expect(library.getBean('bean:a')).toMatchObject({ name: 'Guji Natural', remaining: Number(typed) }));
		expect(held.of('bean:a')?.remaining).toBe(Number(typed));
	});

	it('a size corrected while a shot still lands keeps what the shot took (X70)', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		const held = await heldBags(library);
		onTestFinished(() => held.release());
		const land = vi.spyOn(getHistoryStore(), 'landTakes').mockImplementation(async () => {
			held.take('bean:a', 18);
			return true;
		});
		onTestFinished(() => land.mockRestore());
		button(root, '340g').click();
		flushSync();
		button(root, 'Save').click();
		await vi.waitFor(() => expect(library.getBean('bean:a')).toMatchObject({ bagSize: 340 }));
		expect(held.of('bean:a')).toEqual({ remaining: 182, bagSize: 340 });
		expect(library.getBean('bean:a')).toMatchObject({ remaining: 182 });
	});
});

describe('the bag editor over changes made elsewhere (REVIEW-497 probes)', () => {
	it('P1: a debit during the edit, then Cancel: the debit stands and the name stays', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		type(inputWith(root, 'Guji'), 'Renamed');
		library.debitBean('bean:a', 18);
		button(root, 'Cancel').click();
		await tick();
		answer(true);
		await tick();
		const now = library.getBean('bean:a')!;
		expect(now.remaining).toBe(182);
		expect(now.name).toBe('Guji');
	});

	it('P2: a pull rewrites notes, roast date and tags and a debit lands during the edit; Save keeps them and applies the rename', async () => {
		library.upsertRoaster({ ...blankRoaster('Sey'), id: 'roaster:sey' });
		const root = mountEditor(BeanEditPage, { bean: bag() });
		type(inputWith(root, 'Guji'), 'Guji Natural');
		// A Visualizer-style pull, the roaster included, and a shot's debit.
		library.updateBean('bean:a', { notes: 'from Visualizer', roastedOn: '2026-11-05', tags: ['washed'], roasterId: 'roaster:sey' });
		library.debitBean('bean:a', 18);
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.getBean('bean:a')).toMatchObject({
			name: 'Guji Natural',
			notes: 'from Visualizer',
			roastedOn: '2026-11-05',
			tags: ['washed'],
			remaining: 182,
			roasterId: 'roaster:sey'
		});
	});

	it('P3: a new bag size on a half-used bag with a debit mid-edit keeps the debit (GEN2)', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		button(root, '340g').click();
		flushSync();
		library.debitBean('bean:a', 18);
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.getBean('bean:a')).toMatchObject({ bagSize: 340, remaining: 182 });
	});

	it('a bag deleted elsewhere while it is open: the editor says so, and Save writes nothing and stays (follow-up 10)', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		type(inputWith(root, 'Guji'), 'Renamed');
		expect(root.querySelector('[role=alert].be-gone')).toBeNull();
		library.deleteBean('bean:a');
		flushSync();
		const note = root.querySelector('[role=alert].be-gone');
		expect(note?.textContent).toContain('deleted on another tab or device');
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.getBean('bean:a'), 'not written back').toBeNull();
		expect(nav.goto, 'the editor stays, with the draft').not.toHaveBeenCalled();
		expect(getToasts().map((t) => t.message)).toContain(
			'This bag was deleted on another tab or device, so these changes can’t be saved.'
		);
		expect(inputWith(root, 'Renamed')).toBeTruthy();
	});

	it('deleting the bag from its own editor shows no "deleted elsewhere" note', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		button(root, 'Delete bean').click();
		await tick();
		answer(true);
		await tick();
		flushSync();
		expect(library.getBean('bean:a')).toBeNull();
		expect(root.querySelector('.be-gone')).toBeNull();
	});

	it('a typed roaster is created only once the bag merge succeeds (follow-up 11)', async () => {
		const root = mountEditor(BeanEditPage, { bean: bag() });
		type(inputWith(root, 'Onyx'), 'Brand New Roasters');
		merge.fail = true;
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.findRoasterByName('Brand New Roasters'), 'no roaster for a Save that failed').toBeNull();
		expect(library.getBean('bean:a')!.roasterId).toBe('roaster:onyx');

		merge.fail = false;
		button(root, 'Save').click();
		await tick();
		await tick();
		const made = library.findRoasterByName('Brand New Roasters');
		expect(made).not.toBeNull();
		expect(library.getBean('bean:a')!.roasterId).toBe(made!.id);
	});
});

describe('the bag photo follows Save', () => {
	const images = getBeanImageStore();
	const settled = async (): Promise<void> => {
		for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 5));
	};

	async function withPhoto(): Promise<{ bean: Bean; ref: string }> {
		const ref = beanImageRefFor('bean:a');
		// jsdom's Blob doesn't survive fake-indexeddb's structured clone; Node's does.
		await images.put(ref, new NodeBlob(['jpeg']) as Blob);
		bag();
		library.updateBean('bean:a', { imageRef: ref });
		return { bean: library.getBean('bean:a')!, ref };
	}

	it('Remove photo then Cancel keeps the photo', async () => {
		const { bean, ref } = await withPhoto();
		const root = mountEditor(BeanEditPage, { bean });
		button(root, 'Remove photo').click();
		flushSync();
		button(root, 'Cancel').click();
		await tick();
		answer(true);
		await settled();
		expect(library.getBean('bean:a')!.imageRef).toBe(ref);
		expect(await images.get(ref)).not.toBeNull();
	});

	it('Save is off while a picked photo is still being stored (REVIEW-497 follow-up 3)', async () => {
		let release: () => void = () => {};
		const put = vi.spyOn(images, 'put').mockImplementation(
			(ref: string) => new Promise<string>((resolve) => (release = () => resolve(ref)))
		);
		onTestFinished(() => put.mockRestore());
		const root = mountEditor(BeanEditPage, { bean: bag() });
		const input = root.querySelector<HTMLInputElement>('input[type=file]')!;
		Object.defineProperty(input, 'files', { value: [new File(['jpeg'], 'bag.jpg')] });
		input.dispatchEvent(new Event('change', { bubbles: true }));
		flushSync();
		const saves = [...root.querySelectorAll('button')].filter((b) => b.textContent?.trim() === 'Save');
		expect(saves.length).toBeGreaterThan(0);
		expect(saves.every((b) => b.disabled), 'Save waits for the photo').toBe(true);

		release();
		await settled();
		flushSync();
		expect(button(root, 'Save').disabled).toBe(false);
		button(root, 'Save').click();
		await settled();
		expect(library.getBean('bean:a')!.imageRef, 'the picked photo is saved').toMatch(/^idb:bean-image:bean:a#/);
	});

	it('another photo then Save deletes the one a restore left', async () => {
		const { bean, ref } = await withPhoto();
		const root = mountEditor(BeanEditPage, { bean });
		const input = root.querySelector<HTMLInputElement>('input[type=file]')!;
		Object.defineProperty(input, 'files', { value: [new NodeBlob(['new'])] });
		input.dispatchEvent(new Event('change', { bubbles: true }));
		await settled();
		flushSync();
		button(root, 'Save').click();
		await settled();
		const now = library.getBean('bean:a')!.imageRef!;
		expect(now).toMatch(/^idb:bean-image:bean:a#/);
		expect(await images.keys()).toEqual([now]);
		expect(await images.get(ref)).toBeNull();
	});

	it('Remove photo then Save deletes it', async () => {
		const { bean, ref } = await withPhoto();
		const root = mountEditor(BeanEditPage, { bean });
		button(root, 'Remove photo').click();
		flushSync();
		button(root, 'Save').click();
		await settled();
		expect(library.getBean('bean:a')!.imageRef).toBeNull();
		expect(await images.get(ref)).toBeNull();
	});
});

describe('the roaster editor keeps a draft', () => {
	it('typing writes nothing; Save merges onto the row as it is now; Cancel discards', async () => {
		library.upsertRoaster({ ...blankRoaster('Onyx'), id: 'roaster:onyx' });
		const root = mountEditor(RoasterEditor, { roaster: library.getRoaster('roaster:onyx')! });
		type(inputWith(root, 'Onyx'), 'Onyx Coffee Lab');
		expect(library.getRoaster('roaster:onyx')!.name).toBe('Onyx');

		// A sync sets the country meanwhile.
		library.updateRoaster('roaster:onyx', { country: 'USA' });
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.getRoaster('roaster:onyx')).toMatchObject({ name: 'Onyx Coffee Lab', country: 'USA' });
	});

	it('Cancel really discards', async () => {
		library.upsertRoaster({ ...blankRoaster('Onyx'), id: 'roaster:onyx' });
		const before = library.getRoaster('roaster:onyx')!;
		const root = mountEditor(RoasterEditor, { roaster: before });
		type(inputWith(root, 'Onyx'), 'Typo');
		button(root, 'Cancel').click();
		await tick();
		answer(true);
		await tick();
		expect(library.getRoaster('roaster:onyx')).toEqual(before);
	});
});

describe('the Active toggle is part of the draft (#624)', () => {
	const profiles = getProfileStore();
	/** Everything an editor could write to: the stored rows and Brew's picks. */
	function stores(): string {
		return JSON.stringify({
			storage: Object.fromEntries(Object.keys(localStorage).sort().map((k) => [k, localStorage.getItem(k)])),
			beans: library.allBeans,
			roasters: library.allRoasters,
			grinders: library.allGrinders,
			activeBeanId: library.activeBeanId,
			activeGrinderId: library.activeGrinderId,
			activeProfileId: profiles.activeId
		});
	}

	/** A bag linked to a profile other than Brew's. */
	async function linkedBag(): Promise<Bean> {
		await profiles.ensureLoaded();
		const [first, second] = profiles.all;
		profiles.setActive(first.id);
		library.upsertBean({ ...bag(), linkedProfileId: second.id });
		return library.getBean('bean:a')!;
	}

	function activeToggle(root: HTMLElement): HTMLButtonElement {
		return root.querySelector<HTMLButtonElement>('button[aria-label="Active"]')!;
	}

	it('switching Active on writes nothing; Cancel asks and leaves the bag and its profile unpicked', async () => {
		const b = await linkedBag();
		const before = stores();
		const root = mountEditor(BeanEditPage, { bean: b });
		activeToggle(root).click();
		flushSync();
		expect(activeToggle(root).getAttribute('aria-pressed'), 'shown on').toBe('true');
		expect(library.activeBeanId, 'not picked yet').toBeNull();
		expect(picks.calls).toEqual([]);

		button(root, 'Cancel').click();
		await tick();
		expect(getActiveDialog()?.options, 'the toggle counts as a change').toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		answer(true);
		await tick();
		expect(stores()).toBe(before);
		expect(getToasts()).toEqual([]);
	});

	it('switching Active on, then Save, picks the bag once, with its Undo', async () => {
		const b = await linkedBag();
		const root = mountEditor(BeanEditPage, { bean: b });
		activeToggle(root).click();
		flushSync();
		button(root, 'Save').click();
		await vi.waitFor(() => expect(getToasts().some((t) => t.action?.label === 'Undo')).toBe(true));
		expect(picks.calls.length).toBe(1);
		expect(picks.calls[0][0]).toBe('bean:a');
		expect(
			picks.calls[0],
			'the pick reads what runs itself (#650): only the id and who asks (§3.4) are passed'
		).toEqual(['bean:a', { kind: 'beansSetActive' }]);
		expect(library.activeBeanId).toBe('bean:a');
		expect(profiles.activeId, 'the linked profile came with it').toBe(b.linkedProfileId);
	});

	it('switching Active on mid-shot picks the bag and holds its linked profile back (#650)', async () => {
		const { getCremaUiState } = await import('#lib/state/ui-state.svelte.js');
		const b = await linkedBag();
		const before = profiles.activeId;
		getCremaUiState().patch({ shotInProgress: true });
		try {
			const root = mountEditor(BeanEditPage, { bean: b });
			activeToggle(root).click();
			flushSync();
			button(root, 'Save').click();
			await vi.waitFor(() => expect(library.activeBeanId).toBe('bean:a'));
			await vi.waitFor(() =>
				expect(getToasts().some((t) => t.message.startsWith('Shot in progress'))).toBe(true)
			);
			expect(profiles.activeId, 'the running shot keeps its profile').toBe(before);
		} finally {
			getCremaUiState().patch({ shotInProgress: false });
		}
	});

	it('switching Active off for the active bag clears it only on Save', async () => {
		bag();
		library.setActiveBean('bean:a');
		const root = mountEditor(BeanEditPage, { bean: library.getBean('bean:a')! });
		activeToggle(root).click();
		flushSync();
		expect(library.activeBeanId, 'still active while editing').toBe('bean:a');
		button(root, 'Save').click();
		await tick();
		await tick();
		expect(library.activeBeanId).toBeNull();
		expect(picks.calls).toEqual([]);
	});

	it('every field changed, then Cancel and Discard: the stores are unchanged', async () => {
		const b = await linkedBag();
		const before = stores();
		const root = mountEditor(BeanEditPage, { bean: b });
		const changed = changeEveryField(root);
		expect(changed, 'the bag fields, flags and Active').toBeGreaterThanOrEqual(15);
		expect(stores(), 'nothing written while editing').toBe(before);
		button(root, 'Cancel').click();
		await tick();
		expect(getActiveDialog()?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		answer(true);
		await tick();
		await tick();
		expect(stores()).toBe(before);
	});
});

describe('the roaster editor writes nothing before Save', () => {
	it('every field changed, then Cancel and Discard: the stores are unchanged', async () => {
		library.upsertRoaster({ ...blankRoaster('Onyx'), id: 'roaster:onyx' });
		const before = JSON.stringify({ roasters: library.allRoasters, storage: { ...localStorage } });
		const root = mountEditor(RoasterEditor, { roaster: library.getRoaster('roaster:onyx')! });
		expect(changeEveryField(root)).toBeGreaterThanOrEqual(3);
		button(root, 'Cancel').click();
		await tick();
		expect(getActiveDialog()?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		answer(true);
		await tick();
		expect(JSON.stringify({ roasters: library.allRoasters, storage: { ...localStorage } })).toBe(before);
	});
});
