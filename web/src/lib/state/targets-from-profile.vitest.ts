import { CupField } from '#lib/core/crema-core.js';
import { describe, expect, it } from 'vitest';

import { blankProfile } from '#lib/profiles/model.js';
import { getCremaUiState } from './ui-state.svelte';

/**
 * The stop targets come from the core's desired profile (DESIGN.md §3.10):
 * the shell pushes the profile and its Quick Controls, and nothing else.
 *
 * #314: dialling the yield to 40 g on a 36 g profile, then Reset or another
 * profile, left the weight stop at 40 g, because Reset never pushed the dial
 * and only the stepper's write did.
 */
describe('stop targets from the desired profile', () => {
	async function makeApp() {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const core = await loadCore();
		core.reset();
		await core.setDesiredProfile(null, 0);
		// A reset keeps this cup (#662): start each test with none.
		await core.loadCupJson(null, 0);
		return new CremaApp(core, null);
	}
	const configured = () => getCremaUiState().current.stopTargets?.weightConfiguredG;
	const dotOff = () => getCremaUiState().current.stopTargets?.weightTargetDisabled;
	const p36 = { ...blankProfile(), id: 'p36', yieldOut: 36 };
	const p30 = { ...blankProfile(), id: 'p30', yieldOut: 30 };

	it('a dialled yield, Reset and another profile each move the weight stop (#314)', async () => {
		const app = await makeApp();
		await app.setDesiredProfile(p36);
		await app.setCupValue(CupField.Yield, 40);
		expect(configured()).toBe(40);
		await app.resetCup();
		expect(configured()).toBe(36);
		await app.setDesiredProfile(p30);
		expect(configured()).toBe(30);
	});

	it('the yield dot reads the core, which turns it back on for another profile', async () => {
		const app = await makeApp();
		await app.setDesiredProfile(p36);
		expect(dotOff()).toBe(false);
		await app.applyWeightTargetDisabled(true);
		expect(dotOff()).toBe(true);
		await app.setCupValue(CupField.Yield, 38);
		expect(dotOff()).toBe(true);
		await app.setDesiredProfile(p30);
		expect(dotOff()).toBe(false);
	});

	it('a profile with no yield of its own stops at the dialled yield (#318)', async () => {
		const app = await makeApp();
		await app.setDesiredProfile({ ...blankProfile(), id: 'none', yieldOut: 0 });
		await app.setCupValue(CupField.Yield, 36);
		expect(configured()).toBe(36);
		expect(dotOff()).toBe(false);
	});

	/**
	 * #662 / #735 blocker 1: this cup is set one value at a time. On a 1:2
	 * profile at 18 g a dose of 20 stops at 40 g, never the 36 g an all-fields
	 * payload would pin; a temperature-only edit leaves the yield the ratio's.
	 */
	it('a dose on a 1:2 profile stops at 40 g, and a temperature edit pins no yield', async () => {
		const app = await makeApp();
		const ratio = {
			...blankProfile(),
			id: 'ratio',
			dose: 18,
			yieldOut: 36,
			yieldMode: 'ratio',
			targetRatio: 2
		} as unknown as ReturnType<typeof blankProfile>;
		await app.setDesiredProfile(ratio);
		await app.setCupValue(CupField.Dose, 20);
		expect(configured()).toBe(40);
		await app.resetCup();
		await app.setCupValue(CupField.BrewTemp, ratio.brewTemp + 1);
		await app.setCupValue(CupField.Dose, 20);
		expect(configured()).toBe(40);
		expect(app.resolvedCup?.yieldG.from).toBe('profile');
	});
});
