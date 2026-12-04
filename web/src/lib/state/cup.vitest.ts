/**
 * This cup in the web shell (#662): the next cup comes from the core with no
 * fallback of the shell's own, and the cup is saved until it ends.
 */
import { describe, expect, it } from 'vitest';
import { CupField } from '#lib/core/crema-core.js';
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
});
