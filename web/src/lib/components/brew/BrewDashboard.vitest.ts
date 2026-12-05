/**
 * The Brew dashboard's wiring to this cup (F7 validation P2, #662): the dial
 * shows the core's resolved cup and sends each edit, one value at a time, to
 * the core's cup setter. A dashboard that keeps its own dial, or sends all the
 * values, fails here.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { brewTempRange, getProfileStore, type CremaProfile } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import { getBrewGrind } from '#lib/brew/grind-session.svelte.js';
import { blankBean, getBeanStore } from '#lib/bean/index.js';
import { dismissConfirm, getActiveDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { getSettingsStore } from '#lib/settings/index.js';
import type { AnyShot } from '#lib/history/index.js';
import { requestDialIn } from './dial-in.svelte';
import { fakeCupApp } from '#lib/testing/fake-cup.js';
import { CupField, CupLineAction, CupLineKind } from '#lib/core/crema-core.js';

describe('BrewDashboard and the app-level dial', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('shows the core\'s cup and sends one value per edit to its setter', async () => {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const profile = profiles.all.find((p) => p.source === 'builtin' && p.dose !== 20)!;
		profiles.setActive(profile.id);
		const app = fakeCupApp({ state: getCremaUiState() });

		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, {
			target,
			props: {
				app: app as unknown as CremaApp,
				component: BrewDashboard,
				props: { ui: getCremaUiState().current }
			}
		});
		flushSync();
		await tick();
		const sheet = target.querySelector<HTMLElement>('.qsheet')!;
		sheet.querySelector<HTMLButtonElement>('.qchip[aria-label^="20"]')!.click();
		flushSync();
		await tick();
		expect(app.setCupValue, 'one value: the dose').toHaveBeenCalledTimes(1);
		expect(app.setCupValue).toHaveBeenCalledWith(CupField.Dose, 20);
		expect(app.resolvedCup.dose.value).toBe(20);
	});
});

/**
 * Quick Controls' Save on the dashboard (save-boundaries review F1): shown
 * with no profile, off when nothing changed, and nothing written before the
 * name prompt is answered. Before, Save was hidden without a profile and the
 * grind reached the bag before the prompt.
 */
describe('Quick Controls Save on the dashboard', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		const open = getActiveDialog();
		if (open) dismissConfirm(open.options);
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	let fake: ReturnType<typeof fakeCupApp> | null = null;
	async function render(extra: object = {}): Promise<HTMLElement> {
		fake = fakeCupApp({ state: getCremaUiState(), ...extra });
		const app = fake as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { ui: getCremaUiState().current } }
		});
		flushSync();
		await tick();
		return target;
	}

	const sheet = (root: HTMLElement): HTMLElement => root.querySelector<HTMLElement>('.qsheet')!;
	function buttonIn(root: HTMLElement, text: string): HTMLButtonElement | undefined {
		// Save's dot reads ", includes the grind" to assistive tech (#488).
		return [...root.querySelectorAll('button')].find((b) => {
			const t = b.textContent?.trim() ?? '';
			return t === text || t === `${text}, includes the grind`;
		});
	}
	function click(root: HTMLElement, text: string): void {
		const b = buttonIn(root, text);
		if (!b) throw new Error(`no ${text} button`);
		b.click();
		flushSync();
	}

	/** The active bag with `grind` saved for no grinder (#488), and Brew's grind at it. */
	function activeBag(grind: string): void {
		const beans = getBeanStore();
		beans.clearAll();
		beans.upsertBean({
			...blankBean('bean:a'),
			name: 'Guji',
			grinds: [{ grinderId: '', grinderName: '', grind, starred: false }],
			bagSize: 250,
			remaining: 200
		});
		beans.setActiveBean('bean:a');
		getBrewGrind().set(grind);
	}
	/** The bag's saved grind for no grinder. */
	const savedGrind = () => getBeanStore().getBean('bean:a')!.grinds?.find((g) => g.grinderId === '')?.grind;

	it('with no profile, Save is shown, off until the grind moves, then saves just the grind', async () => {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		profiles.setActive(null);
		activeBag('4.2');
		const root = sheet(await render());
		const save = buttonIn(root, 'Save');
		expect(save, 'Save is shown with no profile').toBeDefined();
		expect(save!.disabled, 'nothing changed').toBe(true);

		click(root, 'Grind');
		click(root, '4.4');
		expect(buttonIn(root, 'Save')!.disabled).toBe(false);
		expect(buttonIn(root, 'Save')!.querySelector('.qsave-dot'), 'the dot: Save includes the grind').not.toBeNull();
		click(root, 'Save');
		await tick();
		expect(getActiveDialog(), 'no name prompt for a grind').toBeNull();
		expect(savedGrind()).toBe('4.4');
		expect(getBeanStore().getBean('bean:a')!.grinderSetting, 'the old field is never written').toBe('');
		// The grind alone saved no cup: the core isn't told (#751 review).
		expect(fake!.cupSaved).not.toHaveBeenCalled();
	});

	it('an in-place Save tells the core what it wrote, and its Undo passes the profile it put back', async () => {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const base = profiles.all.find((p) => p.source === 'builtin' && p.dose !== 20)!;
		const mine: CremaProfile = { ...base, id: 'mine-undo', name: 'Mine', source: 'custom', pinned: false };
		profiles.save(mine);
		profiles.setActive(mine.id);
		activeBag('4.2');
		const root = sheet(await render());
		root.querySelector<HTMLButtonElement>('.qchip[aria-label^="20"]')!.click();
		flushSync();
		await tick();
		click(root, 'Save to Mine');
		for (let i = 0; i < 20 && fake!.cupSaved.mock.calls.length === 0; i++) await tick();
		expect(fake!.cupSaved).toHaveBeenCalledTimes(1);
		const written = (fake!.cupSaved.mock.calls[0] as unknown[])[0] as CremaProfile;
		expect(written.id).toBe(mine.id);
		expect(written.dose).toBe(20);
		for (let i = 0; i < 20 && !getToasts().some((t) => t.action?.label === 'Undo'); i++) await tick();
		const toast = getToasts().find((t) => t.action?.label === 'Undo');
		expect(toast, JSON.stringify(getToasts().map((t) => [t.message, t.action?.label]))).toBeDefined();
		toast!.action!.run();
		for (let i = 0; i < 20 && fake!.undoCupEnd.mock.calls.length === 0; i++) await tick();
		const restored = (fake!.undoCupEnd.mock.calls[0] as unknown[])[0] as CremaProfile;
		expect(restored.id, 'the profile put back').toBe(mine.id);
		expect(restored.dose).toBe(mine.dose);
		profiles.delete(mine.id);
	});

	it('a ready-card Save saves nothing when Undo brought nothing back (#806 review)', async () => {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const base = profiles.all.find((p) => p.source === 'builtin')!;
		const mine: CremaProfile = { ...base, id: 'mine-line', name: 'Mine', source: 'custom', pinned: false };
		profiles.save(mine);
		profiles.setActive(mine.id);
		const line = { kind: CupLineKind.BackTo, text: 'Back to 36 g for next cup', action: CupLineAction.Save };
		for (const restored of [false, true]) {
			document.body.innerHTML = '';
			const root = await render({ cupView: { chip: null, items: [], lines: [line] } });
			// The cup's values come back (or don't) as the core would say.
			fake!.undoCupEnd = vi.fn(async () => {
				if (restored) await fake!.setCupValue(CupField.Yield, 40);
				return restored;
			});
			// A newer one-off change: with nothing restored, it must not be
			// saved on the line's tap.
			if (!restored) await fake!.setCupValue(CupField.Dose, 20);
			flushSync();
			await tick();
			const btn = root.querySelector<HTMLButtonElement>('.cup-line-btn');
			expect(btn, 'the line is on the ready card').not.toBeNull();
			btn!.click();
			for (let i = 0; i < 20 && fake!.cupSaved.mock.calls.length === 0; i++) await tick();
			expect(fake!.undoCupEnd).toHaveBeenCalledTimes(1);
			expect(fake!.cupSaved.mock.calls.length, `restored ${restored}`).toBe(restored ? 1 : 0);
			component && unmount(component);
			component = null;
		}
		profiles.delete(mine.id);
	});

	it('an unsaved dial survives a shot debit (REVIEW-497 M1)', async () => {
		await getProfileStore().ensureLoaded();
		getProfileStore().setActive(null);
		activeBag('4.2');
		const root = sheet(await render());
		click(root, 'Grind');
		click(root, '4.4');
		getBeanStore().debitBean('bean:a', 18);
		flushSync();
		await tick();
		expect(buttonIn(root, 'Save')!.disabled, 'the unsaved dial is still there').toBe(false);
		// The bag's saved grind catching up with the dial (another tab's
		// Save) leaves nothing to save; the dial itself never moves (#488 F9).
		getBeanStore().saveBagGrind('bean:a', null, '4.4');
		flushSync();
		await tick();
		expect(buttonIn(root, 'Save')!.disabled, 'saved: nothing left to save').toBe(true);
	});

	it('a built-in with a changed recipe asks for a name before writing anything', async () => {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const builtin = profiles.all.find((p) => p.source === 'builtin' && p.dose !== 20)!;
		profiles.setActive(builtin.id);
		activeBag('4.2');
		const count = profiles.all.length;
		const root = sheet(await render());
		root.querySelector<HTMLButtonElement>('.qchip[aria-label^="20"]')!.click();
		flushSync();
		click(root, 'Grind');
		click(root, '4.4');
		// The label names where Save writes (#662): a built-in makes a copy.
		expect(buttonIn(root, 'Save')).toBeUndefined();
		click(root, 'Save copy\u2026');
		await tick();
		const prompt = getActiveDialog();
		expect(prompt?.kind).toBe('prompt');
		expect(savedGrind(), 'the grind waits for the name').toBe('4.2');
		prompt!.resolve(null);
		dismissConfirm(prompt!.options);
		await tick();
		await tick();
		expect(savedGrind(), 'Cancel writes nothing').toBe('4.2');
		expect(profiles.all.length).toBe(count);
	});
});

/**
 * The Brew header's Grinder block and the unsaved-grind marker (#488, boards
 * WideBrew2, WideGrindUnsavedRest, WideGrindUnsavedQC).
 */
describe('the Grinder block and the unsaved-grind marker', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	async function render(): Promise<HTMLElement> {
		const app = fakeCupApp({ state: getCremaUiState() }) as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { ui: getCremaUiState().current } }
		});
		flushSync();
		await tick();
		return target;
	}

	function setup(brew: string | null, catalogueId = '') {
		const beans = getBeanStore();
		beans.clearAll();
		const g = beans.addGrinder(catalogueId ? '' : 'Mignon Specialita', catalogueId)!;
		beans.setActiveGrinder(g.id);
		beans.upsertBean({
			...blankBean('bean:a'),
			name: 'Ethiopia Guji',
			grinds: [{ grinderId: g.id, grinderName: g.name, grind: '4.2', starred: true }]
		});
		beans.setActiveBean('bean:a');
		getBrewGrind().set(brew);
		return g;
	}

	it('shows the grinder, the grind and "Bag 4.2" while the grind differs', async () => {
		setup('4.3');
		const root = await render();
		const block = root.querySelector<HTMLElement>('.bh-block-grinder')!;
		expect(block.textContent).toContain('Mignon Specialita');
		expect(block.textContent).toContain('Grind 4.3');
		const marker = block.querySelector<HTMLElement>('.gmark')!;
		expect(marker.textContent).toContain('Bag 4.2');
		expect(marker.title).toContain('Ethiopia Guji has 4.2 saved for Mignon Specialita');
		expect(block.querySelector('.bh-grinder-star'), 'the bag\'s starred grinder').not.toBeNull();
		// Quick Controls: the marker in the Grind card's label row and the ringed chip.
		const qc = root.querySelector<HTMLElement>('.qsheet')!;
		[...qc.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Grind')!.click();
		flushSync();
		expect(qc.querySelector('.qdg-marker')?.textContent).toContain('Bag 4.2');
		expect(qc.querySelector('.qchip.is-saved')?.textContent?.trim()).toBe('4.2');
	});

	it('no marker when the grind matches the bag', async () => {
		setup('4.2');
		const root = await render();
		expect(root.querySelector('.bh-block-grinder .gmark')).toBeNull();
	});

	it('no grind set is blank: "Grind —", an empty stepper, no marker, no chips, nothing to save (DESIGN)', async () => {
		setup(null, 'bookoo-motto-80');
		const root = await render();
		const block = root.querySelector<HTMLElement>('.bh-block-grinder')!;
		expect(block.textContent).toContain('Grind —');
		expect(block.querySelector('.gmark'), 'no marker without a grind').toBeNull();
		const qc = root.querySelector<HTMLElement>('.qsheet')!;
		[...qc.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Grind')!.click();
		flushSync();
		const value = qc.querySelector<HTMLButtonElement>('[aria-label="Grind: not set, edit"]');
		expect(value, 'the stepper value is blank').not.toBeNull();
		expect(value!.textContent?.trim()).toBe('');
		expect(qc.textContent, 'no 500 placeholder').not.toContain('500');
		expect(qc.querySelectorAll('[aria-label="Grind presets"] .qchip')).toHaveLength(0);
		expect(qc.querySelector('.qdg-marker')).toBeNull();
		expect(getBrewGrind().value).toBeNull();
	});

	it('the first + from blank goes to the middle of the scale on its step (500 on the Motto 80)', async () => {
		setup(null, 'bookoo-motto-80');
		const root = await render();
		const qc = root.querySelector<HTMLElement>('.qsheet')!;
		[...qc.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Grind')!.click();
		flushSync();
		qc.querySelector<HTMLButtonElement>('[aria-label="Increase Grind"]')!.click();
		flushSync();
		expect(getBrewGrind().value, 'the start, not a step from it').toBe('500');
		expect(root.querySelector('.bh-block-grinder')!.textContent).toContain('Grind 500 μm');
		qc.querySelector<HTMLButtonElement>('[aria-label="Increase Grind"]')!.click();
		flushSync();
		expect(getBrewGrind().value).toBe('501');
	});

	it('a grind that isn\'t a plain number shows as typed, in the header and the stepper (review N2)', async () => {
		setup('2.1.3');
		const root = await render();
		expect(root.querySelector('.bh-block-grinder')!.textContent).toContain('Grind 2.1.3');
		const qc = root.querySelector<HTMLElement>('.qsheet')!;
		[...qc.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Grind')!.click();
		flushSync();
		expect(qc.querySelector('[aria-label="Grind: 2.1.3, edit"]')).not.toBeNull();
		expect(qc.querySelectorAll('[aria-label="Grind presets"] .qchip'), 'no chips around a text grind').toHaveLength(0);
	});

	it('the picker lists the grinders with what the bag saved, and picks one', async () => {
		const g = setup('4.2');
		const other = getBeanStore().addGrinder('DF64')!;
		const root = await render();
		root.querySelector<HTMLElement>('.bh-block-grinder .bh-block-tap')!.click();
		flushSync();
		const panel = root.querySelector<HTMLElement>('[aria-label="Choose grinder"]')!;
		expect(panel.textContent).toContain("This bag's grinder · Saved 4.2");
		expect(panel.textContent).toContain('Nothing saved');
		[...panel.querySelectorAll<HTMLButtonElement>('.hpick-item')].find((b) => b.textContent?.includes('DF64'))!.click();
		await vi.waitFor(() => expect(getBeanStore().activeGrinder?.id).toBe(other.id));
		expect(g.id).not.toBe(other.id);
	});

	/** Type `name` into the picker's Add box and take its "Create" row. */
	async function createInPicker(root: HTMLElement, name: string): Promise<void> {
		root.querySelector<HTMLElement>('.bh-block-grinder .bh-block-tap')!.click();
		flushSync();
		root.querySelector<HTMLButtonElement>('[aria-label="Add a grinder"]')!.click();
		flushSync();
		await tick();
		const input = root.querySelector<HTMLInputElement>('[aria-label="Choose grinder"] input[role="combobox"]')!;
		input.value = name;
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		const create = [...root.querySelectorAll('[role="option"]')].find((o) => o.textContent?.includes(`Create “${name}”`));
		if (!create) throw new Error('no Create row');
		create.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
		flushSync();
	}

	it('adding a model already owned picks it and offers "Add another", as Android (#46)', async () => {
		for (const t of getToasts()) dismissToast(t.id);
		const g = setup('4.2', 'niche-zero');
		const other = getBeanStore().addGrinder('DF64')!;
		getBeanStore().setActiveGrinder(other.id);
		const root = await render();
		await createInPicker(root, g.name);
		await vi.waitFor(() => expect(getBeanStore().activeGrinder?.id, 'the owned one is picked').toBe(g.id));
		expect(getBeanStore().grinders, 'nothing added yet').toHaveLength(2);
		const offer = getToasts().find((t) => t.action?.label === 'Add another');
		expect(offer?.message).toBe(`${g.name} is already one of your grinders`);

		offer!.action!.run();
		const second = getBeanStore().grinders.find((x) => x.id !== g.id && x.id !== other.id);
		expect(second?.name).toBe(`${g.name} 2`);
		expect(second?.presetId).toBe(g.presetId);
		expect(getBeanStore().activeGrinder?.id, 'Brew keeps the grinder it picked').toBe(g.id);
		expect(getToasts().some((t) => t.message === `Added ${g.name} 2`)).toBe(true);
		for (const t of getToasts()) dismissToast(t.id);
	});
});

/**
 * #650 review: the Quick Sheet's pinned-profile chips follow the pick lock,
 * as Brew's picker does. Mid-shot (or while it starts) they are disabled with
 * the lock's note and a tap changes nothing; idle, a tap loads.
 */
describe('Quick Sheet profile chips under the pick lock', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		getCremaUiState().patch({ shotInProgress: false, shotStarting: false });
		for (const t of getToasts()) dismissToast(t.id);
	});

	async function chips(): Promise<{ active: string; other: CremaProfile; chip: HTMLButtonElement }> {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const [a, b] = profiles.all.filter((p) => p.source === 'builtin');
		for (const p of [a, b]) if (!profiles.get(p.id)?.pinned) profiles.togglePin(p.id);
		profiles.setActive(a.id);
		const app = fakeCupApp({ state: getCremaUiState() }) as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { ui: getCremaUiState().current } }
		});
		flushSync();
		await tick();
		const chip = [...target.querySelectorAll<HTMLButtonElement>('.qsheet .qfstrip-item')].find((el) =>
			el.textContent?.includes(b.name || 'Untitled profile')
		);
		expect(chip, 'the pinned chip').toBeDefined();
		return { active: a.id, other: b, chip: chip! };
	}

	it.each([
		['a shot', { shotInProgress: true }],
		['a shot starting', { shotStarting: true }]
	] as const)('during %s a chip is disabled with the lock note and a tap changes nothing', async (_, patch) => {
		getCremaUiState().patch(patch);
		const { active, chip } = await chips();
		expect(chip.disabled).toBe(true);
		expect(chip.title).toBe('Finish the current shot first');
		chip.click();
		flushSync();
		expect(getProfileStore().activeId).toBe(active);
	});

	it('with nothing running a chip loads its profile', async () => {
		const { other, chip } = await chips();
		expect(chip.disabled).toBe(false);
		chip.click();
		flushSync();
		expect(getProfileStore().activeId).toBe(other.id);
	});
});

/**
 * "Start from this shot" (#610): Brew applies the core's plan from the
 * History hand-off. A shot whose stop-on-weight or auto-tare differs leaves
 * Settings alone and says so; while a shot runs or starts, nothing applies.
 */
describe('Start from this shot', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		getCremaUiState().patch({ shotInProgress: false, shotStarting: false });
		for (const t of getToasts()) dismissToast(t.id);
	});

	async function startFrom(): Promise<{ before: string; wanted: CremaProfile; setDesiredProfile: ReturnType<typeof vi.fn>; setCupValue: ReturnType<typeof vi.fn> }> {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const [a, b] = profiles.all.filter((p) => p.source === 'builtin');
		profiles.setActive(a.id);
		getBeanStore().clearAll();
		getBrewGrind().set('9');
		const settings = getSettingsStore();
		settings.set('stopOnWeight', true);
		settings.set('autoTareOnShotStart', true);
		requestDialIn({
			id: 'shot:1',
			completedAt: Date.UTC(2026, 11, 2, 12),
			profileName: b.name,
			metadata: { dose: 18.5, grinderSetting: '14.5' },
			stopOnWeight: false,
			autoTare: false
		} as unknown as AnyShot);
		const setDesiredProfile = vi.fn(async () => {});
		const fake = fakeCupApp({ setDesiredProfile, state: getCremaUiState() });
		const setCupValue = fake.setCupValue;
		const app = fake as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { ui: getCremaUiState().current } }
		});
		flushSync();
		await tick();
		await tick();
		flushSync();
		return { before: a.id, wanted: b, setDesiredProfile, setCupValue };
	}

	it('loads the profile, grind and dose, and leaves stop-on-weight and auto-tare in Settings', async () => {
		const { wanted, setDesiredProfile, setCupValue } = await startFrom();
		expect(getProfileStore().activeId).toBe(wanted.id);
		expect(setDesiredProfile).toHaveBeenCalledWith(expect.objectContaining({ id: wanted.id }));
		expect(getBrewGrind().value).toBe('14.5');
		expect(setCupValue).toHaveBeenCalledWith(CupField.Dose, 18.5);
		const settings = getSettingsStore().current;
		expect(settings.stopOnWeight, 'Settings › stop-on-weight unchanged').toBe(true);
		expect(settings.autoTareOnShotStart, 'Settings › auto-tare unchanged').toBe(true);
		const [toast] = getToasts().map((t) => t.message);
		expect(toast).toContain('Stop-on-weight was off for that shot; Settings keeps it on.');
		expect(toast).toContain('Auto-tare was off for that shot; Settings keeps it on.');
	});

	it.each([
		['a shot', { shotInProgress: true }],
		['a shot starting', { shotStarting: true }]
	] as const)('during %s nothing applies and the lock note shows', async (_, patch) => {
		getCremaUiState().patch(patch);
		const { before, setDesiredProfile } = await startFrom();
		expect(getProfileStore().activeId).toBe(before);
		expect(setDesiredProfile).not.toHaveBeenCalled();
		expect(getBrewGrind().value).toBe('9');
		expect(getToasts().map((t) => t.message)).toEqual(['Finish the current shot first']);
	});
});
