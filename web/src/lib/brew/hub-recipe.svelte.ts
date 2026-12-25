/**
 * `#lib/brew/hub-recipe` — a recipe a home automation hub picked over MQTT
 * (#865, recipes-unified §3.8, §7.4), as Android's: it is armed through the
 * core's arm-only entry, which can start nothing, and becomes what Brew
 * shows. The runner's card says where it came from, with an Undo until the
 * recipe starts.
 */
import { DeviceRole, HeadlessSource, PickTarget, RunPhase, type RecipeRunView } from '#lib/core/crema-core.js';
import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { requestRecipeGrinder } from '#lib/grinder/apply.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { recipeBootPick } from './recipe-picks';
import { armPlan, shotProfiles } from './recipe-run.svelte';
import { getRecipeStore } from './recipes.svelte.js';
import { getBrewSelectionStore } from './selection.svelte.js';

const SOURCE = HeadlessSource.Mqtt;

/** The run a hub armed, with Brew's recipe before and after: what Undo takes back. */
let armed = $state.raw<{ runId: string; before: string | null; after: string } | null>(null);

/**
 * Arm recipe `id` for a hub and show it on Brew: `null` once armed, or why
 * not (nothing changed then). `refusal` is asked in the turn of the arm: why
 * the command may no longer run.
 */
export async function armRecipeForHub(id: string, refusal: () => string | null): Promise<string | null> {
	const app = bootedRecipeApp();
	if (!app) return "This browser can't run recipes now";
	const doc = getRecipeStore().docJson(id);
	if (!doc) return "This recipe can't run here.";
	const ui = app.state.current;
	const connected = (role: DeviceRole) => (role === DeviceRole.DoseScale ? ui.doseScale.state : ui.scaleState) === 'ready';
	const selection = getBrewSelectionStore();
	// Never by the cup on the scale: whoever picked isn't at it.
	return app.armLocalRecipe(doc, armPlan(id, connected, false), {}, shotProfiles(doc), {
		source: SOURCE,
		refusal,
		armed: () => {
			const before = selection.recipeId;
			selection.pickRecipe(id);
			// Sets no grinder: the core only drops what the pick before left waiting.
			requestRecipeGrinder(id, { kind: 'headless', content: SOURCE });
			const runId = app.localRecipeView?.runId;
			armed = runId ? { runId, before, after: id } : null;
		}
	});
}

/** "Armed over MQTT" for an armed run nobody at the app armed; `null` otherwise. */
export function armedOver(view: RecipeRunView | null | undefined): string | null {
	if (view?.runId == null || view.phase !== RunPhase.Armed) return null;
	switch (view.armedBy) {
		case HeadlessSource.Mqtt:
			return 'Armed over MQTT';
		case HeadlessSource.HomeAssistant:
			return 'Armed by Home Assistant';
		case HeadlessSource.Widget:
			return 'Armed from the widget';
		default:
			return null;
	}
}

/** Whether this page can still undo the arm of `view`'s run. */
export function canUndoHubRecipe(view: RecipeRunView | null | undefined): boolean {
	return armed != null && view?.runId === armed.runId && view.phase === RunPhase.Armed;
}

/**
 * Undo a hub's pick: its run is disarmed, and Brew shows the recipe it did
 * before, unless another was picked since. It arms nothing.
 */
export function undoHubRecipe(): void {
	const app = bootedRecipeApp();
	const u = armed;
	if (!app || !u || !canUndoHubRecipe(app.localRecipeView)) return;
	const selection = getBrewSelectionStore();
	// Back to the profile: a pick that ends an armed run of any recipe.
	const profile = getProfileStore().activeId ?? '';
	const made = recipeBootPick(
		{ target: PickTarget.Profile, id: profile, origin: { kind: 'picker' } },
		'',
		() => {
			if (selection.recipeId !== u.after || u.before === u.after) return;
			if (u.before) selection.pickRecipe(u.before);
			else selection.clearRecipe();
		},
		(message) => void toast.info(message),
		false
	);
	if (made) armed = null;
}
