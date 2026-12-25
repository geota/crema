/**
 * The profile editor's Brew temp field (F6 validation P2): moving it shifts
 * every step through the core AND marks the draft edited, so Discard and the
 * unsaved-changes prompt see it.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';

const nav = vi.hoisted(() => ({ hooks: [] as ((n: unknown) => void)[], goto: vi.fn(async () => {}) }));
vi.mock('$app/navigation', () => ({
	goto: nav.goto,
	afterNavigate: () => {},
	beforeNavigate: (fn: (n: unknown) => void) => nav.hooks.push(fn)
}));
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import ProfileEditor from './ProfileEditor.svelte';
import { getProfileStore } from '#lib/profiles/index.js';
import { dismissConfirm, getActiveDialog, resolveActive } from '#lib/components/shared/confirm-dialog.svelte.js';
import { changeEveryField } from '#lib/testing/edit-every-field.js';

describe('ProfileEditor Brew temp', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('a Brew temp change marks the draft edited', async () => {
		await getProfileStore().ensureLoaded();
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, {
			target,
			props: { app: null, component: ProfileEditor, props: { mode: 'new' } }
		});
		flushSync();
		await tick();
		const discard = [...target.querySelectorAll('button')].find(
			(b) => b.textContent?.trim() === 'Discard changes'
		) as HTMLButtonElement | undefined;
		expect(discard, 'the Discard button').toBeDefined();
		expect(discard!.disabled, 'nothing edited yet').toBe(true);

		const plus = target.querySelector('button[aria-label="Increase Brew temp"]') as HTMLButtonElement;
		expect(plus, 'the Brew temp stepper').not.toBeNull();
		plus.click();
		flushSync();
		await tick();
		expect(discard!.disabled, 'the Brew temp change is an edit').toBe(false);
	});
});

describe('ProfileEditor leave guard (FINAL S6)', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeEach(() => {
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

	async function mountEditor(): Promise<HTMLElement> {
		await getProfileStore().ensureLoaded();
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, {
			target,
			props: { app: null, component: ProfileEditor, props: { mode: 'new' } }
		});
		flushSync();
		await tick();
		return target;
	}

	function edit(target: HTMLElement): void {
		(target.querySelector('button[aria-label="Increase Brew temp"]') as HTMLButtonElement).click();
		flushSync();
	}

	function leave(over: Record<string, unknown> = {}) {
		const n = { type: 'link', willUnload: false, to: { url: new URL('http://localhost/brew') }, cancel: vi.fn(), ...over };
		for (const h of nav.hooks) h(n);
		return n;
	}

	it('leaving through the app with unsaved changes asks first, and Discard goes on', async () => {
		const target = await mountEditor();
		expect(leave().cancel, 'nothing to lose: no question').not.toHaveBeenCalled();

		edit(target);
		const away = leave();
		expect(away.cancel).toHaveBeenCalled();
		const d = getActiveDialog();
		expect(d?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		d!.resolve(true);
		dismissConfirm(d!.options);
		await tick();
		await tick();
		expect(nav.goto).toHaveBeenCalledWith(away.to.url);
	});

	it('an edit put back is nothing to lose, as in every other editor (#602)', async () => {
		const target = await mountEditor();
		edit(target);
		expect(leave().cancel).toHaveBeenCalled();
		const d = getActiveDialog()!;
		d.resolve(false);
		dismissConfirm(d.options);
		(target.querySelector('button[aria-label="Decrease Brew temp"]') as HTMLButtonElement).click();
		flushSync();
		expect(leave().cancel, 'back to what was opened').not.toHaveBeenCalled();
	});

	it("closing the tab with unsaved changes gets the browser's prompt", async () => {
		const target = await mountEditor();
		edit(target);
		const unload = leave({ willUnload: true, to: null });
		expect(unload.cancel).toHaveBeenCalled();
		expect(getActiveDialog()).toBeNull();
	});

	it('Discard changes asks first; Cancel keeps the draft, Discard restores it in place', async () => {
		const target = await mountEditor();
		const name = target.querySelector<HTMLInputElement>('input.pe-name')!;
		const discard = [...target.querySelectorAll('button')].find(
			(b) => b.textContent?.trim() === 'Discard changes'
		)!;
		const original = name.value;
		name.value = 'Edited profile';
		name.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(discard.disabled).toBe(false);

		discard.click();
		await tick();
		expect(getActiveDialog()?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		resolveActive(false);
		await tick();
		expect(name.value).toBe('Edited profile');
		expect(discard.disabled).toBe(false);
		expect(nav.goto).not.toHaveBeenCalled();

		discard.click();
		await tick();
		expect(getActiveDialog()).not.toBeNull();
		resolveActive(true);
		await tick();
		await tick();
		expect(name.value).toBe(original);
		expect(discard.disabled).toBe(true);
		expect(nav.goto).not.toHaveBeenCalled();
		expect(leave().cancel, 'nothing to lose after discard').not.toHaveBeenCalled();
	});

	it("the editor's own Back asks once, not twice", async () => {
		const target = await mountEditor();
		edit(target);
		(target.querySelector('button.pe-back') as HTMLButtonElement).click();
		await tick();
		const d = getActiveDialog();
		expect(d?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		d!.resolve(true);
		dismissConfirm(d!.options);
		await tick();
		await tick();
		expect(nav.goto).toHaveBeenCalled();
		expect(leave().cancel, 'Back already asked').not.toHaveBeenCalled();
	});
});

describe('ProfileEditor Save merges field by field (REVIEW-FINAL-2 N2)', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('a pin made elsewhere while editing survives the Save, and so does the edit', async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		const { blankProfile } = await import('#lib/profiles/index.js');
		const mine = { ...blankProfile(), name: 'Mine', pinned: false };
		store.save(mine);
		const before = store.get(mine.id)!;
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, {
			target,
			props: { app: null, component: ProfileEditor, props: { mode: 'edit', sourceId: mine.id } }
		});
		flushSync();
		await tick();
		(target.querySelector('button[aria-label="Increase Brew temp"]') as HTMLButtonElement).click();
		flushSync();
		// Another tab (or Profiles) pins it meanwhile.
		store.togglePin(mine.id);
		flushSync();
		await tick();
		expect(store.get(mine.id)?.pinned).toBe(true);

		const save = [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Save profile') as HTMLButtonElement;
		save.click();
		flushSync();
		await tick();

		const after = store.get(mine.id)!;
		expect(after.pinned, 'the pin made meanwhile').toBe(true);
		expect(after.brewTemp, 'the edit').toBeGreaterThan(before.brewTemp);
		expect(after.name).toBe('Mine');
	});
});

describe('ProfileEditor Save of a profile deleted elsewhere', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('refuses with a message and does not add it back', async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		const { blankProfile } = await import('#lib/profiles/index.js');
		const { getToasts } = await import('#lib/components/shared/toast.svelte.js');
		const mine = { ...blankProfile(), name: 'Doomed' };
		store.save(mine);
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, {
			target,
			props: { app: null, component: ProfileEditor, props: { mode: 'edit', sourceId: mine.id } }
		});
		flushSync();
		await tick();
		(target.querySelector('button[aria-label="Increase Brew temp"]') as HTMLButtonElement).click();
		flushSync();
		// Deleted on another tab meanwhile.
		store.delete(mine.id);
		flushSync();
		await tick();

		const save = [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Save profile') as HTMLButtonElement;
		save.click();
		flushSync();
		await tick();

		expect(store.get(mine.id), 'not added back').toBeUndefined();
		expect(store.all.some((p) => p.name === 'Doomed')).toBe(false);
		expect(getToasts().map((t) => t.message)).toContain(
			'This profile was deleted on another tab or device, so these changes can’t be saved.'
		);
	});
});

describe('ProfileEditor writes nothing before Save (#649)', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeEach(() => {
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

	it('every field changed, then Back and Discard: the stores are unchanged', async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		const { blankProfile } = await import('#lib/profiles/index.js');
		const mine = { ...blankProfile(), name: 'Mine', pinned: false };
		store.save(mine);
		const snapshot = () =>
			JSON.stringify({
				profiles: store.all,
				activeId: store.activeId,
				storage: Object.fromEntries(Object.keys(localStorage).sort().map((k) => [k, localStorage.getItem(k)]))
			});
		const before = snapshot();
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, {
			target,
			props: { app: null, component: ProfileEditor, props: { mode: 'edit', sourceId: mine.id } }
		});
		flushSync();
		await tick();
		const changed = changeEveryField(target);
		expect(changed, 'the profile fields').toBeGreaterThanOrEqual(5);
		expect(snapshot(), 'nothing written while editing').toBe(before);

		(target.querySelector('button.pe-back') as HTMLButtonElement).click();
		await tick();
		const d = getActiveDialog();
		expect(d?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		d!.resolve(true);
		dismissConfirm(d!.options);
		await tick();
		await tick();
		expect(nav.goto).toHaveBeenCalled();
		expect(snapshot()).toBe(before);
	});
});

describe('ProfileEditor Save loads by where it was opened (#646, #611)', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(async () => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		const { page } = await import('$app/state');
		page.url = new URL('http://localhost/');
		const { getCremaUiState } = await import('#lib/state/ui-state.svelte.js');
		getCremaUiState().patch({ shotInProgress: false });
		const { getToasts, dismissToast } = await import('#lib/components/shared/toast.svelte.js');
		for (const t of getToasts()) dismissToast(t.id);
	});

	/** Open a new profile from `url`, name it, and Save. The saved profile. */
	async function saveNewFrom(url: string, name: string) {
		const { page } = await import('$app/state');
		page.url = new URL(url);
		const store = getProfileStore();
		await store.ensureLoaded();
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, {
			target,
			props: { app: null, component: ProfileEditor, props: { mode: 'new' } }
		});
		flushSync();
		await tick();
		const nameInput = target.querySelector('input.pe-name') as HTMLInputElement | null;
		expect(nameInput, 'the name field').not.toBeNull();
		nameInput!.value = name;
		nameInput!.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		const save = [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Save profile') as HTMLButtonElement;
		save.click();
		flushSync();
		await tick();
		const saved = store.all.find((p) => p.name === name);
		expect(saved, 'saved').toBeDefined();
		return saved!;
	}

	async function loadNowToast(text: string) {
		const { getToasts } = await import('#lib/components/shared/toast.svelte.js');
		return getToasts().find((t) => t.message === text && t.action?.label === 'Load now');
	}

	it('from the library: saved, the active profile unchanged, and Load now loads it', async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		const before = store.all.find((p) => p.source === 'builtin')!.id;
		store.setActive(before);
		const saved = await saveNewFrom('http://localhost/profiles/new', 'Library one');
		expect(store.activeId, 'a library save never loads').toBe(before);
		const offer = await loadNowToast('Saved “Library one”');
		expect(offer, 'the message offers Load now').toBeDefined();
		offer!.action!.run();
		expect(store.activeId).toBe(saved.id);
	});

	it('from Brew: the saved profile is loaded, with no Load now', async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		store.setActive(store.all.find((p) => p.source === 'builtin')!.id);
		const saved = await saveNewFrom('http://localhost/profiles/new?from=brew', 'Brew one');
		expect(store.activeId).toBe(saved.id);
		const { getToasts } = await import('#lib/components/shared/toast.svelte.js');
		expect(getToasts().some((t) => t.action?.label === 'Load now')).toBe(false);
	});

	it('from Brew during a shot: saved, not loaded, and Load now waits for the shot to end', async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		const before = store.all.find((p) => p.source === 'builtin')!.id;
		store.setActive(before);
		const { getCremaUiState } = await import('#lib/state/ui-state.svelte.js');
		getCremaUiState().patch({ shotInProgress: true });
		const saved = await saveNewFrom('http://localhost/profiles/new?from=brew', 'Mid shot');
		expect(store.activeId, 'the running shot keeps its profile').toBe(before);
		const offer = await loadNowToast('Saved “Mid shot” · Finish the current shot first');
		expect(offer, 'the message names the lock and offers Load now').toBeDefined();
		offer!.action!.run();
		expect(store.activeId, 'Load now is refused while the shot runs').toBe(before);
		const { getToasts } = await import('#lib/components/shared/toast.svelte.js');
		expect(getToasts().map((t) => t.message)).toContain('Finish the current shot first');
		getCremaUiState().patch({ shotInProgress: false });
		offer!.action!.run();
		expect(store.activeId).toBe(saved.id);
	});

	it('from Brew on the recipe boot: the core refuses the load, and the message says what to finish', async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		const before = store.all.find((p) => p.source === 'builtin')!.id;
		store.setActive(before);
		const { createBootedApp, resetAppBootForTest } = await import('#lib/state/app-boot.svelte.js');
		const verdict = { kind: 'refused', content: { reason: 'steam', message: 'Finish steaming first' } };
		await createBootedApp(null, {
			enabled: true,
			history: async () => ({ client: {}, choice: { stage: 2 } }),
			recipes: async () => ({ localRecipeView: null, commitPick: () => verdict }) as never,
			facade: async () => {
				throw new Error('not the facade');
			}
		});
		try {
			await saveNewFrom('http://localhost/profiles/new?from=brew', 'While steaming');
			expect(store.activeId).toBe(before);
			expect(await loadNowToast('Saved “While steaming” · Finish steaming first')).toBeDefined();
		} finally {
			resetAppBootForTest();
		}
	});
});
