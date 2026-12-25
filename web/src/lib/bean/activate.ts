/**
 * `activateBean` — selecting a bag on Brew or Beans, as **one change** (#488,
 * review F6): the core resolves everything the selection changes besides the
 * bag (the linked profile, the starred grinder, its grind) and its inverse,
 * and the words: one message ("Ethiopia Guji: Blooming profile, Niche Zero at
 * 14") with one Undo that reverses all of it, and any notices. The shell
 * shows them as the core wrote them. Nothing besides the bag changed: no
 * message.
 *
 * Call sites are the EXPLICIT activations only (Beans page "Use", the Brew
 * strip / header picker, the editor's activate paths, re-buy); boot-time
 * `activeBeanId` restore and sync pulls go straight to `setActiveBean` and
 * never resolve anything.
 *
 * `selectGrinder` is the grinder pick: the pointer, and the grind by the pick
 * order (the bag's saved grind for it, else its newest shot with it, else the
 * grind stays).
 *
 * With a connected grinder in follow mode (spec grinder-ble §5.3) the core
 * leaves the followed grinder's grind to the collar: the bag's grind becomes
 * "set the collar to 480 μm" in the message, and a pick's Undo that switches
 * back off the followed grinder puts back the grind Brew had.
 */
import { getBeanStore } from './store.svelte';
import { getProfileStore } from '#lib/profiles/index.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { getBrewGrind } from '#lib/brew/grind-session.svelte.js';
import { getGrinderFollow } from '#lib/grinder/follow.svelte.js';
import { requestGrinderApply } from '#lib/grinder/apply.js';
import { getHistoryReads, lastGrinds } from '#lib/history/reads.svelte.js';
import {
	bagSelectionUndo,
	resolveBagSelection,
	resolveGrinderSwitch,
	type LastGrind
} from './grinder';
import { PickTarget, type PickOrigin, type SelectionChange } from '#lib/core/crema-core.js';
import { currentPickLockInput, profileLoadVerdict } from '#lib/brew/load-verdict.js';
import { whenRecipeChangesSaved } from '#lib/history-db/recipe-capture.js';
import { recipeBootPick } from '#lib/brew/recipe-picks.js';
import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';

/** The bag's newest grind per grinder; none when the history can't say yet. */
async function bagLastGrinds(beanId: string): Promise<LastGrind[]> {
	try {
		return await getHistoryReads().answer(lastGrinds(beanId));
	} catch {
		return [];
	}
}

/** Apply one side of a resolved selection: the profile, grinder and grind parts it names. */
function applyChange(c: SelectionChange): void {
	if (c.profileId) getProfileStore().setActive(c.profileId.value ?? null);
	if (c.grinderId) getBeanStore().setActiveGrinder(c.grinderId.value ?? null);
	if (c.grind) getBrewGrind().set(c.grind.value ?? null);
}

/** The core refuses a profile load now (a shot or a guided brew holds it). */
function holdsProfile(): boolean {
	return !profileLoadVerdict(currentPickLockInput()).load;
}

/**
 * Select bag `id`. Resolves once the change (if any) is applied. With a shot
 * or a guided brew in progress the core leaves the linked profile out
 * (`setActive` uploads to the DE1), and its notice says so. What runs is
 * read here, from the app's state (`currentPickLockInput`), not passed in,
 * so no entry point can forget it (#650): Brew, the Beans page and the bag
 * editor all pick the same way. Picking the bag
 * that is already selected changes nothing (FINAL N7): an unsaved grind on
 * Brew stays.
 *
 * Undo puts back only the parts still as the pick set them (the core's
 * `bag_selection_undo`): a dial, grinder or profile change made since
 * stands, and with a shot or a brew in progress the profile stays (FINAL S9).
 */
export async function activateBean(id: string, origin: PickOrigin = { kind: 'picker' }): Promise<void> {
	const library = getBeanStore();
	const before = library.activeBeanId;
	const bean = library.beans.find((b) => b.id === id);
	// On the recipe boot the core's gate decides first (§3.4): refused while
	// anything is being made; a bag that changes a pending "bean's profile"
	// Shot step after the first step ends the run, with Undo (#1226).
	if (bean != null && before !== id) {
		const current = before ? library.beans.find((b) => b.id === before) : undefined;
		let made: Promise<void> | undefined;
		const pick = recipeBootPick(
			{ target: PickTarget.Bag, id, origin, bagChangesProfile: (bean.linkedProfileId ?? null) !== (current?.linkedProfileId ?? null) },
			bean.name,
			() => (made = selectBag(id))
		);
		if (pick !== undefined) return made;
	}
	return selectBag(id);
}

/**
 * Undo making the new bag `id` active (quick add): back to `previous`, only
 * while `id` is still the active bag. A pick like any other to the core's
 * gate, but only the bag goes back: the new one brought nothing with it.
 */
export function undoNewBag(id: string, previous: string | null): void {
	const library = getBeanStore();
	if (library.activeBeanId !== id) return;
	const linked = (bag: string | null) => (bag ? (library.getBean(bag)?.linkedProfileId ?? null) : null);
	const select = () => library.setActiveBean(previous);
	const pick = recipeBootPick(
		{ target: PickTarget.Bag, id: previous ?? '', origin: { kind: 'picker' }, bagChangesProfile: linked(previous) !== linked(id) },
		(previous && library.getBean(previous)?.name) ?? '',
		select
	);
	if (pick === undefined) select();
}

/**
 * Select bag `id`, with its linked profile and grind, as {@link activateBean}
 * describes, without asking the gate: for a part of a pick it already allowed.
 */
export async function selectBag(id: string): Promise<void> {
	const library = getBeanStore();
	const before = library.activeBeanId;
	const bean = library.beans.find((b) => b.id === id);
	library.setActiveBean(id);

	if (bean == null) return;
	const profiles = getProfileStore();
	const linkedId = bean.linkedProfileId ?? null;
	const linked = linkedId ? profiles.get(linkedId) : undefined;
	const linkedMissing = linkedId != null && !linked;
	const history = await bagLastGrinds(id);
	// The grinder is the library's, which waits while a recipe this pick ended is saved.
	await whenRecipeChangesSaved();
	// Another bag picked meanwhile: that selection is the one that counts.
	if (library.activeBeanId !== id) return;
	// What runs as the change lands (after the history read).
	const busy = currentPickLockInput();

	const brewGrind = getBrewGrind().value;
	const sel = resolveBagSelection({
		bag: library.getBean(id) ?? bean,
		activeBeanId: before ?? undefined,
		activeProfileId: profiles.activeId ?? undefined,
		linkedProfileMissing: linkedMissing,
		linkedProfileName: linked?.name,
		shotInProgress: busy.shotRunning,
		brewInProgress: busy.guidedBrewRunning,
		activeGrinderId: library.activeGrinderId ?? undefined,
		grind: brewGrind ?? undefined,
		grinders: library.allGrinders,
		lastGrinds: history,
		// Follow mode (spec grinder-ble §5.3): onto the followed grinder the
		// bag's grind is the collar's target, in the message, not Brew's.
		followedGrinderId: getGrinderFollow().followedGrinderId ?? undefined
	}, (json) => bootedRecipeApp()?.resolveBagSelection(json) ?? null);

	// The core's words, verbatim (REVIEW-FINAL-2 SF4): the one message with
	// its Undo, then the passing notices (a missing linked profile, a profile
	// not loaded mid-shot). A re-pick changes nothing and says nothing.
	if (sel.changed) {
		applyChange(sel.change);
		toast.action(sel.message ?? bean.name, 'Undo', () =>
			applyChange(
				bagSelectionUndo(sel, {
					profileId: profiles.activeId ?? undefined,
					grinderId: library.activeGrinderId ?? undefined,
					grind: getBrewGrind().value ?? undefined,
					// Read again at the Undo; a guided brew holds the profile as a shot does.
					shotInProgress: holdsProfile()
				})
			)
		);
	}
	for (const n of sel.notices ?? []) toast.info(n.text);
	// The bag's settings for the grinder active after the pick: the core
	// sends them once every hold has cleared, and Brew's grind note says so.
	requestGrinderApply(sel.grinderApply);
}

/**
 * Pick grinder `id` (`null` = no grinder) on Brew: the grind follows the
 * pick order for the selected bag; with nothing found it stays.
 */
export async function selectGrinder(id: string | null): Promise<void> {
	const library = getBeanStore();
	const select = () => library.setActiveGrinder(id);
	// On the recipe boot the core's gate decides first (§3.4); a grinder never touches the run.
	const pick =
		id !== library.activeGrinderId
			? recipeBootPick({ target: PickTarget.Grinder, id: id ?? '', origin: { kind: 'picker' } }, '', select)
			: undefined;
	if (pick === false) return;
	if (pick === undefined) select();
	const bag = library.activeBean;
	if (!bag) return;
	const history = await bagLastGrinds(bag.id);
	if (library.activeGrinderId !== id || library.activeBean?.id !== bag.id) return;
	const grind = resolveGrinderSwitch({
		bag: library.getBean(bag.id) ?? bag,
		grinderId: id ?? undefined,
		grinders: library.allGrinders,
		lastGrinds: history,
		// The followed grinder's grind is the collar's (§5.3).
		followedGrinderId: getGrinderFollow().followedGrinderId ?? undefined
	});
	if (grind !== null) getBrewGrind().set(grind);
}
