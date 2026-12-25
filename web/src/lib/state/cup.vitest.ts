/**
 * This cup in the web shell (#662): the next cup comes from the core with no
 * fallback of the shell's own, and the cup is saved until it ends.
 */
import { describe, expect, it } from 'vitest';
import { CupField, YieldMode } from '#lib/core/crema-core.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { CUP_KEY } from './cup-store';

async function makeApp() {
	const { loadCore } = await import('#lib/core/index.js');
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const core = await loadCore();
	core.reset();
	await core.setDesiredProfile(null, 0);
	await core.loadCupJson(null, 0);
	return { app: new CremaApp(core, null), core };
}

/** Let the saves the events queued settle. */
const settle = () => new Promise((r) => setTimeout(r, 0));

/** Wait (bounded) for `done`, letting queued work run. */
async function until(what: string, done: () => boolean): Promise<void> {
	for (let i = 0; i < 200 && !done(); i++) await settle();
	expect(done(), what).toBe(true);
}

describe('this cup in the web shell', () => {
	it('no_profile_seeds_from_brew_defaults', async () => {
		const settings = getSettingsStore();
		settings.set('defaultDoseG', 17);
		settings.set('defaultRatio', 2.5);
		const { app } = await makeApp();
		await app.refreshCup();
		expect(app.resolvedCup?.dose.value).toBe(17);
		expect(app.resolvedCup?.dose.from).toBe('default');
		expect(app.resolvedCup?.yieldG.value).toBe(42.5);
		settings.set('defaultDoseG', 18);
		settings.set('defaultRatio', 2);
	});

	it("a Save's Undo puts this cup back on the restored body", async () => {
		localStorage.removeItem(CUP_KEY);
		const { app } = await makeApp();
		const before = { ...blankProfile(), id: 'mine', dose: 18, yieldOut: 36 };
		await app.setDesiredProfile(before);
		await app.setCupValue(CupField.Dose, 19);
		const saved = { ...before, dose: 19 };
		await app.cupSaved(saved);
		expect(app.resolvedCup?.dose.from).toBe('profile');
		await app.undoCupEnd(before);
		expect(app.resolvedCup?.dose.value).toBe(19);
		expect(app.resolvedCup?.dose.from).toBe('cup');
	});

	it('cup_survives_reload', async () => {
		localStorage.removeItem(CUP_KEY);
		const { app, core } = await makeApp();
		const p36 = { ...blankProfile(), id: 'p36', yieldOut: 36 };
		await app.setDesiredProfile(p36);
		await app.setCupValue(CupField.Yield, 40);
		await settle();
		expect(localStorage.getItem(CUP_KEY)).toContain('"yield":40');
		// A reload: the core starts with no cup, then the shell seeds it.
		await core.loadCupJson(null, 0);
		await app.refreshCup();
		expect(app.resolvedCup?.yieldG.value).toBe(36);
		await app.seedCup();
		expect(app.resolvedCup?.yieldG.value).toBe(40);
		expect(app.resolvedCup?.yieldG.from).toBe('cup');
	});

	it('ratio_toggle_writes_ratio_and_keeps_the_number', async () => {
		localStorage.removeItem(CUP_KEY);
		const { app } = await makeApp();
		await app.setDesiredProfile({ ...blankProfile(), id: 'g', dose: 18, yieldOut: 36 });
		await app.setCupValue(CupField.Yield, 37);
		await app.setCupYieldMode(YieldMode.Ratio);
		expect(app.resolvedCup?.yieldTarget.mode).toBe('ratio');
		expect(app.resolvedCup?.yieldG.value, 'the same 37 g').toBe(37);
		await app.setCupValue(CupField.Dose, 20);
		expect(app.resolvedCup?.yieldG.value, '37/18 × 20, up to the tenth').toBe(41.2);
		await app.setCupYieldMode(YieldMode.Grams);
		expect(app.resolvedCup?.yieldTarget).toEqual({ mode: 'grams', value: 41.2 });
	});

	it('profile_pick_message_offers_undo_and_restores', async () => {
		localStorage.removeItem(CUP_KEY);
		const { app } = await makeApp();
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const a = { ...blankProfile(), id: 'pick-a', name: 'A', source: 'custom' as const, yieldOut: 36 };
		const b = { ...blankProfile(), id: 'pick-b', name: 'Blooming', source: 'custom' as const, yieldOut: 36 };
		profiles.save(a);
		profiles.save(b);
		profiles.onActivate = (p) => void app.setDesiredProfile(p);
		profiles.setActive(a.id);
		await until('A is desired', () => app.resolvedCup?.yieldG.value === 36);
		await app.setCupValue(CupField.Yield, 40);
		await app.setCupValue(CupField.BrewTemp, 94);
		const before = getToasts().length;
		profiles.setActive(b.id);
		await until('the pick message', () => getToasts().length > before);
		const t = getToasts()[getToasts().length - 1];
		expect(t.message).toBe('Blooming \u00b7 this cup\u2019s 40 g, 94 \u00b0C cleared');
		expect(t.action?.label).toBe('Undo');
		expect(app.resolvedCup?.yieldG.value).toBe(36);
		t.action!.run();
		await until('A again, with this cup back', () => app.resolvedCup?.yieldG.from === 'cup');
		expect(profiles.activeId).toBe(a.id);
		expect(app.resolvedCup?.yieldG.value).toBe(40);
		expect(app.resolvedCup?.brewTemp.value).toBe(94);
		profiles.onActivate = undefined;
		profiles.setActive(null);
	});

	it("a recipe's prepared profile is the one a later pick's Undo goes back to", async () => {
		localStorage.removeItem(CUP_KEY);
		const { app, core } = await makeApp();
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const a = { ...blankProfile(), id: 'prep-a', name: 'A', source: 'custom' as const, yieldOut: 36 };
		const b = { ...blankProfile(), id: 'prep-b', name: 'B', source: 'custom' as const, yieldOut: 38 };
		const c = { ...blankProfile(), id: 'prep-c', name: 'C', source: 'custom' as const, yieldOut: 42 };
		for (const p of [a, b, c]) profiles.save(p);
		profiles.onActivate = (p) => void app.setDesiredProfile(p);
		profiles.setActive(a.id);
		await until('A is desired', () => app.resolvedCup?.yieldG.value === 36);
		// A recipe's Shot step on B (§3.6): the core adopts B and stores the key.
		await core.setDesiredProfile(b as never, 0);
		(app as unknown as { applyCoreOutput(o: unknown): void }).applyCoreOutput({ events: [{ type: 'StoreSelection', content: { stored: { activeProfileId: b.id } } }], commands: [] });
		expect(profiles.activeId).toBe(b.id);
		await app.refreshCup();
		await app.setCupValue(CupField.Yield, 40);
		const before = getToasts().length;
		profiles.setActive(c.id);
		await until('the pick message', () => getToasts().length > before);
		const t = getToasts()[getToasts().length - 1];
		expect(t.action?.label).toBe('Undo');
		t.action!.run();
		await until('B again, with this cup back', () => app.resolvedCup?.yieldG.from === 'cup');
		expect(profiles.activeId).toBe(b.id);
		expect(app.resolvedCup?.yieldG.value).toBe(40);
		profiles.onActivate = undefined;
		profiles.setActive(null);
	});

	it('kept_shot_shows_reset_line_and_clears_italics', async () => {
		localStorage.removeItem(CUP_KEY);
		const { app, core } = await makeApp();
		await app.setDesiredProfile({ ...blankProfile(), id: 'kept', yieldOut: 36 });
		await app.setCupValue(CupField.Yield, 40);
		await app.setCupValue(CupField.BrewTemp, 94);
		expect(app.cupView?.chip).toBe('This cup \u00b7 40 g \u00b7 94 \u00b0C');
		expect(app.cupView?.items.map((i) => i.value)).toEqual(['40 g', '94 \u00b0C']);
		// A kept shot: Espresso, then Idle 11 s later.
		await core.onNotification('De1State', new Uint8Array([4, 5]), 1_000);
		await core.onNotification('De1State', new Uint8Array([2, 0]), 12_000);
		await app.refreshCup();
		expect(app.cupView?.chip, 'the italics clear').toBeNull();
		expect(app.cupView?.lines[0]?.text).toMatch(/^Back to 36 g \u00b7 /);
		expect(app.cupView?.lines[0]?.action).toBe('save');
	});

	it('aborted_shot_keeps_changes', async () => {
		localStorage.removeItem(CUP_KEY);
		const { app, core } = await makeApp();
		await app.setDesiredProfile({ ...blankProfile(), id: 'aborted', yieldOut: 36 });
		await app.setCupValue(CupField.Yield, 40);
		// 4 s in Espresso: discarded as aborted, so this cup stays.
		await core.onNotification('De1State', new Uint8Array([4, 5]), 1_000);
		await core.onNotification('De1State', new Uint8Array([2, 0]), 5_000);
		await app.refreshCup();
		expect(app.cupView?.chip).toBe('This cup \u00b7 40 g');
		expect(app.resolvedCup?.yieldG.value).toBe(40);
	});

	it('scale_target_equals_resolved_dose', async () => {
		localStorage.removeItem(CUP_KEY);
		const { app } = await makeApp();
		await app.setDesiredProfile({ ...blankProfile(), id: 'scale', dose: 18, yieldOut: 36 });
		await app.setCupValue(CupField.Dose, 19.5);
		// The /scale page's target (#639) is the resolved dose Brew shows.
		expect(app.resolvedCup?.dose.value).toBe(19.5);
		expect(app.resolvedCup?.dose.from).toBe('cup');
	});
});
