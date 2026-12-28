/**
 * Quick Controls' Save writes each changed part to its owner (save-boundaries
 * review F1, Android #496 parity). Before, web wrote the grind to the bag
 * before asking for a name (a cancelled prompt kept it) and always created a
 * new profile. Since #488 the grind goes to the (bag, active grinder) row of
 * `Bean.grinds`, and the old `grinderSetting` is never written.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { blankBean, getBeanStore, type Bean } from '#lib/bean/index.js';
import { grindText } from '#lib/bean/grinder.js';
import {
	effectiveCremaProfile,
	getProfileStore,
	newProfileId,
	normalizeCupChanges,
	type CremaProfile
} from '#lib/profiles/index.js';
import { quickSavePlan, QuickSaveUndoOutcome, runQuickSave, undoQuickSave, type QuickSaveDeps } from './quick-save';
import type { BrewPickLockInput } from '#lib/core/crema-core.js';

const IDLE: BrewPickLockInput = { shotRunning: false, guidedBrewRunning: false };
const SHOT: BrewPickLockInput = { shotRunning: true, guidedBrewRunning: false };
const BREW: BrewPickLockInput = { shotRunning: false, guidedBrewRunning: true };

const beans = getBeanStore();
const NO_GRINDER = '';
const profiles = getProfileStore();
const deps: QuickSaveDeps = { beans, profiles, bake: effectiveCremaProfile, newId: newProfileId };

let builtin: CremaProfile;

/** The bag's saved grind for the active grinder (none: the "no grinder" slot). */
function saved(): string | undefined {
	const id = beans.activeGrinder?.id ?? NO_GRINDER;
	return beans.getBean('bean:a')!.grinds?.find((g) => g.grinderId === id)?.grind;
}

function bag(grind = '12'): Bean {
	const id = beans.activeGrinder?.id ?? NO_GRINDER;
	const grinds = grind ? [{ grinderId: id, grinderName: beans.activeGrinder?.name ?? '', grind, starred: false }] : [];
	beans.upsertBean({ ...blankBean('bean:a'), name: 'Guji', grinderSetting: 'old', grinds });
	return beans.getBean('bean:a')!;
}

function custom(): CremaProfile {
	const p: CremaProfile = { ...builtin, id: newProfileId(), name: 'Mine', source: 'custom', pinned: false };
	profiles.save(p);
	return profiles.get(p.id)!;
}

/** The plan and the run's options for a dialled dose on `profile`, with Brew's grind as the stepper writes `dial`. */
function dialled(profile: CremaProfile | null, dial: number, dose?: number, lock: BrewPickLockInput = IDLE) {
	const overrides = profile && dose !== undefined ? normalizeCupChanges(profile, { dose }) : {};
	const brewGrind = grindText(dial, beans.activeGrinder?.scale ?? null);
	return {
		plan: quickSavePlan({ bean: beans.activeBean, grinder: beans.activeGrinder, brewGrind, profile, overrides, lock }),
		opts: { profile, overrides }
	};
}

beforeEach(async () => {
	localStorage.clear();
	beans.clearAll();
	await profiles.ensureLoaded();
	for (const p of profiles.all.filter((x) => x.source === 'custom')) profiles.delete(p.id);
	builtin = profiles.all.find((p) => p.source === 'builtin' && p.dose > 0)!;
	profiles.setActive(null);
});

describe('Quick Controls Save', () => {
	it('only the grind changed: saves just the grind to the bag, no profile, no prompt', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		const count = profiles.all.length;
		const { plan, opts } = dialled(builtin, 12.5);
		expect(plan.enabled).toBe(true);
		expect(plan.needsName, 'a grind-only Save asks for no name').toBe(false);
		const r = runQuickSave(plan, deps, opts)!;
		expect(saved()).toBe('12.5');
		expect(beans.getBean('bean:a')!.grinderSetting, 'the old field is never written').toBe('old');
		expect(profiles.all.length, 'no profile copy').toBe(count);
		expect(r.message).toBe('Grind 12.5 saved to Guji');
		expect(r.undo).toBeNull();
	});

	it('saves to the active grinder\'s row, with its unit, and never moves the star', () => {
		const niche = beans.addGrinder('', 'bookoo-motto-80')!;
		beans.setActiveGrinder(niche.id);
		beans.upsertBean({
			...blankBean('bean:a'),
			name: 'Guji',
			grinds: [{ grinderId: 'grinder:other', grinderName: 'Other', grind: '9', starred: true }]
		});
		beans.setActiveBean('bean:a');
		const { plan, opts } = dialled(null, 480);
		const r = runQuickSave(plan, deps, opts)!;
		const rows = beans.getBean('bean:a')!.grinds!;
		expect(rows.find((g) => g.grinderId === niche.id)).toMatchObject({ grind: '480', starred: false });
		expect(rows.find((g) => g.grinderId === 'grinder:other')).toMatchObject({ grind: '9', starred: true });
		expect(r.message).toBe(`Grind 480 μm saved to Guji · ${niche.name}`);
	});

	it('save_label_names_destination: the core names where Save writes (#662)', () => {
		const mine = custom();
		expect(dialled(mine, 0, mine.dose + 1).plan.label).toBe('Save to Mine');
		expect(dialled(builtin, 0, builtin.dose + 1).plan.label).toBe('Save copy\u2026');
		expect(dialled(mine, 0).plan.label, 'nothing for the profile').toBe('Save');
	});

	it('nothing changed: Save is off', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		expect(dialled(builtin, 12).plan.enabled).toBe(false);
		expect(dialled(null, 12).plan.enabled).toBe(false);
	});

	it('no grind on Brew has nothing to save', () => {
		bag('');
		beans.setActiveBean('bean:a');
		const plan = quickSavePlan({ bean: beans.activeBean, grinder: null, brewGrind: null, profile: null, overrides: {}, lock: IDLE });
		expect(plan.enabled).toBe(false);
		const moved = quickSavePlan({ bean: beans.activeBean, grinder: null, brewGrind: '4.4', profile: null, overrides: {}, lock: IDLE });
		expect(moved.grind).toBe('4.4');
	});

	it('a step finer than 0.1 saves the dial as it shows: 2.25 on a 0.05 step (review M2)', () => {
		const fine = beans.addGrinder('Fine')!;
		const g = beans.saveGrinderEdit(fine, { ...fine, scale: { min: 0, max: 10, step: 0.05, unit: '' } })!;
		beans.setActiveGrinder(g.id);
		bag('2.2');
		beans.setActiveBean('bean:a');
		expect(grindText(2.25, g.scale)).toBe('2.25');
		const { plan, opts } = dialled(null, 2.25);
		expect(plan.grind, 'not rounded to one decimal').toBe('2.25');
		runQuickSave(plan, deps, opts);
		expect(saved()).toBe('2.25');
	});

	it('a grind that isn\'t a plain number saves as typed, and matches as trimmed text (review N2)', () => {
		bag('2.1.3');
		beans.setActiveBean('bean:a');
		const same = quickSavePlan({ bean: beans.activeBean, grinder: null, brewGrind: ' 2.1.3 ', profile: null, overrides: {}, lock: IDLE });
		expect(same.enabled, 'the same text: nothing to save').toBe(false);
		const moved = quickSavePlan({ bean: beans.activeBean, grinder: null, brewGrind: '2.1.4', profile: null, overrides: {}, lock: IDLE });
		expect(moved.grind).toBe('2.1.4');
	});

	it('a grind saved as "12,5" is the dial at 12.5', () => {
		bag('12,5');
		beans.setActiveBean('bean:a');
		expect(dialled(null, 12.5).plan.enabled).toBe(false);
	});

	it('no profile loaded: Save still saves the grind', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		const { plan, opts } = dialled(null, 14);
		expect(plan.enabled).toBe(true);
		runQuickSave(plan, deps, opts);
		expect(saved()).toBe('14');
	});

	it('a custom profile is updated in place, with Undo, and Save as new is offered', () => {
		const mine = custom();
		const count = profiles.all.length;
		const { plan, opts } = dialled(mine, 4.2, mine.dose + 1);
		expect(plan.needsName).toBe(false);
		expect(plan.offersSaveAsNew).toBe(true);
		const r = runQuickSave(plan, deps, opts)!;
		expect(profiles.all.length, 'no copy').toBe(count);
		expect(profiles.get(mine.id)!.dose).toBe(mine.dose + 1);
		expect(r.message).toBe('“Mine” updated');
		const undone = undoQuickSave(r.undo!, deps);
		expect(undone.profileRestored).toBe(true);
		expect(profiles.get(mine.id)!.dose).toBe(mine.dose);
	});

	it('Undo after a later edit of the profile keeps that edit (REVIEW-496 M1)', () => {
		const mine = custom();
		const { plan, opts } = dialled(mine, 4.2, mine.dose + 1);
		const r = runQuickSave(plan, deps, opts)!;
		profiles.togglePin(mine.id);
		const undone = undoQuickSave(r.undo!, deps);
		expect(undone.profileRestored).toBe(false);
		expect(undone.message).toBe('“Mine” changed since; not undone');
		expect(profiles.get(mine.id)!.pinned, 'the later pin stands').toBe(true);
		expect(profiles.get(mine.id)!.dose).toBe(mine.dose + 1);
	});

	it('Undo puts the grind back only while it is still the one written', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		const mine = custom();
		const first = dialled(mine, 13, mine.dose + 1);
		const r = runQuickSave(first.plan, deps, first.opts)!;
		expect(r.message).toBe('“Mine” updated · grind 13 saved to Guji');
		undoQuickSave(r.undo!, deps);
		expect(saved()).toBe('12');

		const again = dialled(profiles.get(mine.id)!, 13, mine.dose + 1);
		const r2 = runQuickSave(again.plan, deps, again.opts)!;
		beans.saveBagGrind('bean:a', null, '15');
		const u2 = undoQuickSave(r2.undo!, deps);
		expect(saved()).toBe('15');
		expect(u2.outcome).toBe(QuickSaveUndoOutcome.ProfileOnly);
		expect(u2.message).toBe('“Mine” put back; the grind changed since, not undone');
	});

	it('Undo checks the one (bag, grinder) row: a save to another grinder\'s row since does not block it (REVIEW-CORE M2)', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		const mine = custom();
		const { plan, opts } = dialled(mine, 13, mine.dose + 1);
		const r = runQuickSave(plan, deps, opts)!;
		const df64 = beans.addGrinder('DF64')!;
		beans.saveBagGrind('bean:a', df64, '30');
		const u = undoQuickSave(r.undo!, deps);
		expect(u.outcome).toBe(QuickSaveUndoOutcome.Undone);
		expect(saved(), 'this grinder\'s row is back').toBe('12');
		const rows = beans.getBean('bean:a')!.grinds!;
		expect(rows.find((g) => g.grinderId === df64.id)?.grind, 'the other row stands').toBe('30');
	});

	it('Undo of a grind on a bag with no saved grinds puts back none, not an empty list (follow-up 13)', () => {
		beans.upsertBean({ ...blankBean('bean:a'), name: 'Guji', grinds: null });
		beans.setActiveBean('bean:a');
		const mine = custom();
		const { plan, opts } = dialled(mine, 13, mine.dose + 1);
		const r = runQuickSave(plan, deps, opts)!;
		expect(saved()).toBe('13');
		// The core's Undo record says so; the core puts it back (#488 follow-up 44).
		expect(r.undo!.core.grind?.grindsWereNone).toBe(true);
		const u = undoQuickSave(r.undo!, deps);
		expect(u.outcome).toBe(QuickSaveUndoOutcome.Undone);
		// No list, as the bag had it: the core leaves the key out (`None`), which
		// reads as not migrated like `null` does.
		expect(beans.getBean('bean:a')!.grinds ?? null, 'as the bag had it').toBeNull();
		expect(beans.getBean('bean:a')!.grinds, 'not an empty list').not.toEqual([]);
	});

	it('Undo of a grind the Save added removes just that row', () => {
		beans.upsertBean({
			...blankBean('bean:a'),
			name: 'Guji',
			grinds: [{ grinderId: 'grinder:other', grinderName: 'Other', grind: '9', starred: true }]
		});
		beans.setActiveBean('bean:a');
		const mine = custom();
		const { plan, opts } = dialled(mine, 13, mine.dose + 1);
		undoQuickSave(runQuickSave(plan, deps, opts)!.undo!, deps);
		expect(beans.getBean('bean:a')!.grinds).toEqual([
			{ grinderId: 'grinder:other', grinderName: 'Other', grind: '9', starred: true }
		]);
	});

	it('Save as new copies a custom profile and leaves it as it was', () => {
		const mine = custom();
		const { plan, opts } = dialled(mine, 4.2, mine.dose + 1);
		const r = runQuickSave(plan, deps, { ...opts, asNew: true, copyName: 'Mine strong' })!;
		expect(profiles.get(mine.id)!.dose).toBe(mine.dose);
		const copy = profiles.all.find((p) => p.name === 'Mine strong')!;
		expect(copy.dose).toBe(mine.dose + 1);
		expect(profiles.activeId).toBe(copy.id);
		expect(r.undo).toBeNull();
	});

	it('a built-in asks for a name: without one nothing is written, the grind included', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		const count = profiles.all.length;
		const { plan, opts } = dialled(builtin, 13, builtin.dose + 1);
		expect(plan.needsName).toBe(true);
		expect(plan.offersSaveAsNew).toBe(false);
		expect(runQuickSave(plan, deps, { ...opts, copyName: null })).toBeNull();
		expect(saved(), 'a cancelled prompt writes no grind').toBe('12');
		expect(profiles.all.length).toBe(count);

		const r = runQuickSave(plan, deps, { ...opts, copyName: 'My blooming' })!;
		const copy = profiles.all.find((p) => p.name === 'My blooming')!;
		expect(copy.source).toBe('custom');
		expect(copy.dose).toBe(builtin.dose + 1);
		expect(profiles.activeId).toBe(copy.id);
		expect(saved()).toBe('13');
		expect(r.message).toBe('Saved “My blooming” · grind 13 saved to Guji');
	});

	// #751 review: the core hears of a Save only for what saved this cup.
	it('which Saves the core is told of: in place, and a copy before it is picked', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		const told: string[] = [];
		const watching: QuickSaveDeps = {
			...deps,
			beforeActivate: (copy) => told.push(`${copy.name} while active ${profiles.activeId}`)
		};
		// A built-in's copy, made active: told first, while the built-in is still active.
		profiles.setActive(builtin.id);
		const copied = dialled(builtin, 12, builtin.dose + 1);
		const r1 = runQuickSave(copied.plan, watching, { ...copied.opts, copyName: 'Told' })!;
		expect(told).toEqual([`Told while active ${builtin.id}`]);
		expect(r1.savedInPlace).toBeNull();
		// Held back by a shot: not told.
		profiles.setActive(builtin.id);
		const held = dialled(builtin, 12, builtin.dose + 1, SHOT);
		const r2 = runQuickSave(held.plan, watching, { ...held.opts, copyName: 'Held' })!;
		expect(told).toHaveLength(1);
		expect(r2.savedInPlace).toBeNull();
		// In place: the profile as written.
		const mine = custom();
		profiles.setActive(mine.id);
		const inPlace = dialled(mine, 12, mine.dose + 1);
		const r3 = runQuickSave(inPlace.plan, watching, inPlace.opts)!;
		expect(r3.savedInPlace?.id).toBe(mine.id);
		expect(r3.savedInPlace?.dose).toBe(mine.dose + 1);
		// The grind alone: not told.
		const grind = dialled(mine, 14);
		const r4 = runQuickSave(grind.plan, watching, grind.opts)!;
		expect(r4.savedInPlace).toBeNull();
		expect(told).toHaveLength(1);
	});

	// #611: a copy made while a shot or a guided brew holds the pick is saved,
	// not made active, and the message offers "Load now" for it.
	it('a built-in copy during a shot is saved but not made active, with Load now', () => {
		bag('12');
		beans.setActiveBean('bean:a');
		profiles.setActive(builtin.id);
		const { plan, opts } = dialled(builtin, 13, builtin.dose + 1, SHOT);
		expect(plan.activateCopy).toBe(false);
		const r = runQuickSave(plan, deps, { ...opts, copyName: 'My blooming' })!;
		const copy = profiles.all.find((p) => p.name === 'My blooming')!;
		expect(copy.dose, 'the copy is saved').toBe(builtin.dose + 1);
		expect(profiles.activeId, 'the running shot keeps its profile').toBe(builtin.id);
		expect(r.loadNow).toEqual({ profileId: copy.id });
		expect(r.message).toBe('Saved “My blooming” · grind 13 saved to Guji · Finish the current shot first');
		expect(r.undo).toBeNull();
	});

	it("a built-in recipe's Save needs a name, makes a copy, and one a running brew holds back offers Load now (#1215)", () => {
		const doc = { id: 'builtin:x', name: 'Example V60' };
		const base = dialled(builtin, 12, undefined).plan;
		const plan = { ...base, enabled: true, writesRecipe: false, recipe: { id: doc.id, name: doc.name, copy: true, runId: '', doc } } as unknown as typeof base;
		const saveCopy = vi.fn((): string | null => 'recipe:copy');
		const pickRecipeCopy = vi.fn((): string | null => null);
		const d: QuickSaveDeps = { ...deps, recipes: { doc: () => null, putDoc: vi.fn(() => true), saveCopy }, pickRecipeCopy };
		const opts = { profile: null, overrides: {} };
		expect(runQuickSave(plan, d, opts)).toBeNull();
		expect(saveCopy).not.toHaveBeenCalled();

		expect(runQuickSave(plan, d, { ...opts, copyName: 'Mine' })).toMatchObject({ message: 'Saved “Mine”', undo: null, loadNow: null });
		expect(saveCopy).toHaveBeenCalledWith(doc, 'Mine');
		expect(pickRecipeCopy).toHaveBeenCalledWith('recipe:copy', 'Mine', doc.id);
		expect(d.recipes!.putDoc).not.toHaveBeenCalled();

		pickRecipeCopy.mockReturnValue('Finish the brew first');
		const held = runQuickSave(plan, d, { ...opts, copyName: 'Mine' })!;
		expect(held.loadNow).toEqual({ recipeId: 'recipe:copy' });
		expect(held.message).toContain('Finish the brew first');

		// The drink isn't finished: the copy is only stored, and the message says so.
		pickRecipeCopy.mockClear();
		const during = { ...plan, activateCopy: false, copyLoadNote: 'It goes on', recipe: { ...plan.recipe!, keepRun: true } };
		expect(runQuickSave(during, d, { ...opts, copyName: 'Mine' })).toMatchObject({ message: 'Saved “Mine” · It goes on', loadNow: null });
		expect(pickRecipeCopy).not.toHaveBeenCalled();

		saveCopy.mockReturnValue(null);
		expect(() => runQuickSave(plan, d, { ...opts, copyName: 'Mine' })).toThrow("Couldn't write the library");
	});

	it('a copy the recipe boot refuses to pick is saved, not made active, and says what to finish', () => {
		profiles.setActive(builtin.id);
		const told: string[] = [];
		const { plan, opts } = dialled(builtin, 13, builtin.dose + 1);
		expect(plan.activateCopy).toBe(true);
		const asking = (answer: string | null): QuickSaveDeps => ({
			...deps,
			beforeActivate: (copy) => told.push(copy.name),
			pickCopy: (_, make) => {
				if (answer === null) make();
				return answer;
			}
		});
		const held = runQuickSave(plan, asking('Finish steaming first'), { ...opts, copyName: 'Held copy' })!;
		const copy = profiles.all.find((p) => p.name === 'Held copy')!;
		expect(profiles.activeId).toBe(builtin.id);
		expect(told, 'this cup was not saved to it').toEqual([]);
		expect(held.loadNow).toEqual({ profileId: copy.id });
		expect(held.message.endsWith(' · Finish steaming first')).toBe(true);
		const made = runQuickSave(plan, asking(null), { ...opts, copyName: 'Made copy' })!;
		expect(profiles.get(profiles.activeId!)?.name).toBe('Made copy');
		expect(made.loadNow).toBeNull();
	});

	it('Save as new during a guided brew is saved but not made active', () => {
		const mine = custom();
		profiles.setActive(mine.id);
		const { plan, opts } = dialled(mine, 4.2, mine.dose + 1, BREW);
		const r = runQuickSave(plan, deps, { ...opts, asNew: true, copyName: 'Mine strong' })!;
		const copy = profiles.all.find((p) => p.name === 'Mine strong')!;
		expect(profiles.activeId).toBe(mine.id);
		expect(r.loadNow).toEqual({ profileId: copy.id });
		expect(r.message).toBe('Saved “Mine strong” · Finish the current brew first');
	});

	it('an in-place update during a shot updates the profile and keeps it active', () => {
		const mine = custom();
		profiles.setActive(mine.id);
		const { plan, opts } = dialled(mine, 4.2, mine.dose + 1, SHOT);
		const r = runQuickSave(plan, deps, opts)!;
		expect(profiles.get(mine.id)!.dose).toBe(mine.dose + 1);
		expect(profiles.activeId).toBe(mine.id);
		expect(r.loadNow).toBeNull();
		expect(r.undo).not.toBeNull();
	});

	it('with nothing running, a copy is made active and offers no Load now', () => {
		const { plan, opts } = dialled(builtin, 13, builtin.dose + 1);
		const r = runQuickSave(plan, deps, { ...opts, copyName: 'Free' })!;
		expect(profiles.activeId).toBe(profiles.all.find((p) => p.name === 'Free')!.id);
		expect(r.loadNow).toBeNull();
	});
});
