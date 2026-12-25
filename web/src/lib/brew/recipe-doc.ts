/**
 * The recipe document calls R11 draws on (recipes-unified §6, §7.3): the
 * editor's view and ops, Save as recipe's plan, and the share files.
 * Every rule is the core's (`recipe_call`); this file only types the JSON
 * and gathers the library facts the views check against.
 */
import type {
	ImportRow,
	PickOrigin,
	RecipeEditOp,
	RecipeEditorView,
	RecipeFacts,
	RecipeFileLimits,
	RecipeGrinderPick,
	RecipeShareSheet,
	RecipeSummary,
	RecipeTemplateInfo,
	RecipeUpdateDiff,
	RunDetailRecipe,
	RunDetailView,
	RunRowView,
	ShotProfile,
	SuggestedName
} from '#lib/core/crema-core.js';
import { EditRefusal } from '#lib/core/crema-core.js';
import { newProfileId, newRecipeId, recipeCall } from '#lib/wasm/de1_wasm.js';
import type { Bean } from '#lib/bean/model.js';
import type { Grinder } from '#lib/bean/grinder.js';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { getProfileStore } from '#lib/profiles/store.svelte.js';
import { coffeeKey } from '#lib/history/search.js';

/** A stored recipe document: opaque JSON only the core reads. */
export type RecipeDocJson = Record<string, unknown> & { id: string };

function call<T>(fn: string, input: unknown): T {
	return JSON.parse(recipeCall(fn, JSON.stringify(input))) as T;
}

/** What `recipe_edit` gives back. */
export interface RecipeEditResult {
	doc: RecipeDocJson;
	view: RecipeEditorView;
	/** The op that puts it back; absent when nothing changed. */
	undo?: RecipeEditOp | null;
	refused?: EditRefusal | null;
}

/** What picking a recipe does to the grinder (the core's `recipe_grinder_apply`). */
export function recipeGrinderPick(input: {
	doc: RecipeDocJson;
	origin: PickOrigin;
	bag: Bean | null;
	grinders: readonly Grinder[];
	activeGrinderId: string | null;
}): RecipeGrinderPick {
	return call('recipe_grinder_apply', input);
}

/** A fresh `recipe:` UUID v7, as the core's save and import ask. */
export const mintRecipeId = (): string => newRecipeId();
/** A fresh profile UUID v7, for a profile an import brings along. */
export const mintProfileId = (): string => newProfileId();

/** An empty recipe: the start of New recipe's "By hand" and blank rows. */
export function blankRecipeDoc(id: string = mintRecipeId(), now: number = Date.now()): RecipeDocJson {
	return { v: 1, id, name: '', steps: [], createdAt: now, updatedAt: now };
}

/** The units the views write values in. */
const UNITS = { weight: 'g', temp: 'c' };

/** The facts the editor checks a recipe against: what this device has. */
export function recipeFacts(): RecipeFacts {
	const beans = getBeanStore();
	const profiles = getProfileStore();
	const roasterName = (id: string | null | undefined): string | undefined =>
		id ? beans.allRoasters.find((r) => r.id === id)?.name : undefined;
	const open = beans.beans.filter((b) => !b.archivedAt && !b.deletedAt);
	return {
		library: {
			profileIds: profiles.all.map((p) => p.id),
			openCoffeeKeys: [
				...new Set(
					open.map((b) => coffeeKey(b.name, roasterName(b.roasterId))).filter((k): k is string => !!k)
				)
			],
			grinderIds: beans.grinders.map((g) => g.id),
			grinderModels: beans.grinders.map((g) => g.presetId).filter((m): m is string => !!m)
		}
	};
}

export function editorView(doc: RecipeDocJson, facts: RecipeFacts = recipeFacts()): RecipeEditorView {
	return call<RecipeEditorView>('recipe_editor_view', { doc, facts, units: UNITS });
}

export function editRecipe(
	doc: RecipeDocJson,
	op: RecipeEditOp,
	facts: RecipeFacts = recipeFacts()
): RecipeEditResult {
	return call<RecipeEditResult>('recipe_edit', { doc, op, facts, units: UNITS });
}

/** Whether `draft` differs from `saved` in anything stored (the leave guard). */
export function recipeDirty(saved: RecipeDocJson, draft: RecipeDocJson): boolean {
	return call<{ dirty: boolean }>('recipe_dirty', { saved, draft }).dirty;
}

/** Why an edit changed nothing, in words. */
export function refusalText(r: EditRefusal): string {
	switch (r) {
		case EditRefusal.StepCap:
			return '20 steps is the most';
		case EditRefusal.NoSuchStep:
			return 'That step is gone';
		case EditRefusal.UnknownStep:
			return 'A step from a newer Crema can only move or be removed';
		case EditRefusal.NotThisKind:
			return "This step doesn't have that";
		case EditRefusal.NoHandBrew:
			return 'There is no hand brew';
		case EditRefusal.NeedsProfile:
			return 'Pick a profile first';
		case EditRefusal.BadValue:
			return "That value can't be used";
	}
}

/** The name a suggestion shows, a hand brew's from its method label. */
export function suggestionText(s: SuggestedName, methodLabel: (m: string) => string): string {
	return s.type === 'text' ? s.content.name : methodLabel(s.content.method);
}

// ── New recipe (§5.3) ──────────────────────────────────────────────────

export function recipeTemplates(): RecipeTemplateInfo[] {
	return call<RecipeTemplateInfo[]>('recipe_templates', {});
}

export function recipeFromTemplate(
	slug: string,
	ctx: { bagProfileLink: boolean; currentProfile?: ShotProfile },
	id: string,
	nowMs: number
): RecipeDocJson | null {
	return call<RecipeDocJson | null>('recipe_from_template', { slug, ctx, id, nowMs });
}

// ── Save as recipe (§6.1) ──────────────────────────────────────────────

export type SaveSource =
	| { kind: 'shot'; shot: unknown }
	| { kind: 'handBrew'; shot: unknown }
	| { kind: 'run'; run: unknown };

export interface SavePlanRow {
	/** The step as it will be stored. */
	step: Record<string, unknown>;
	defaultTicked: boolean;
	/** A capture-ring session: seconds from the shot's end. */
	offsetS?: number;
}

export interface SavePlan {
	rows: SavePlanRow[];
	suggestedName: SuggestedName;
	name: string;
	brew?: Record<string, unknown>;
	base: Record<string, unknown>;
}

/** A capture-ring session (none recorded on web yet). */
export interface CapturedSession {
	kind: 'water';
	startedAt: number;
	grams?: number;
	volumeMl?: number;
	tempC?: number;
}

export function saveAsRecipePlan(source: SaveSource, sessions: CapturedSession[] = []): SavePlan {
	return call<SavePlan>('save_as_recipe_plan', { source, sessions });
}

export function recipeFromPlan(plan: SavePlan, ticked: boolean[], id: string, now: number): RecipeDocJson {
	return call<RecipeDocJson>('recipe_from_plan', { plan, ticked, id, now });
}

// ── Update … from this (§4.6) ──────────────────────────────────────────

/** A stored run record: JSON the core reads; only these fields are used here. */
export type RunRecordJson = Record<string, unknown> & {
	recipeId: string;
	recipeName?: string | null;
	parts?: unknown;
};

/** The ids of the history rows a run's shots wrote. */
export function runShotIds(run: RunRecordJson): string[] {
	const parts: unknown[] = Array.isArray(run.parts) ? run.parts : [];
	return parts.flatMap((p) => {
		const id = (p as { shotId?: unknown } | null)?.shotId;
		return typeof id === 'string' ? [id] : [];
	});
}

/** What `run` did differently from `doc`; `shots` are its rows still in the history. */
export function recipeUpdateDiff(doc: RecipeDocJson, run: RunRecordJson, shots: readonly unknown[]): RecipeUpdateDiff {
	return call<RecipeUpdateDiff>('recipe_update_diff', { doc, run, shots, units: UNITS });
}

/** `doc` with the ticked rows written in, as one edit with one undo. */
export function applyRecipeUpdate(doc: RecipeDocJson, diff: RecipeUpdateDiff, ticked: readonly boolean[]): RecipeEditResult {
	return call<RecipeEditResult>('apply_recipe_update', { doc, diff, ticked, facts: recipeFacts(), units: UNITS });
}

// ── History's Recipe section (§4.6) ────────────────────────────────────

/** A history row's Recipe section; null = it has none. */
export function runDetailView(
	of: { run: RunRecordJson; shots: readonly unknown[] } | { row: unknown },
	library: RunDetailRecipe[] | null
): RunDetailView | null {
	return call<RunDetailView | null>('run_detail_view', { ...of, library, units: UNITS });
}

/** What each of `rows` says about its recipe in the History list (#1224), in their order; null = nothing. */
export function runRowViews(
	rows: readonly unknown[],
	runs: readonly RunRecordJson[],
	library: RunDetailRecipe[] | null
): (RunRowView | null)[] {
	return call<(RunRowView | null)[]>('run_row_views', { rows, runs, library, units: UNITS });
}

// ── The share files (§7.3) ────────────────────────────────────────

/** The stored containers as the share file and the import name them. */
function shareContainers(): unknown[] {
	return getBeanStore().containers.map((c) => ({ id: c.id, name: c.name, emptyWeightG: c.emptyG }));
}

/** `doc` in every format it can be shared in, with what each file holds. */
export function recipeShareFormats(doc: RecipeDocJson): RecipeShareSheet {
	return call<RecipeShareSheet>('recipe_share_formats', {
		doc,
		profiles: getProfileStore().customProfiles,
		grinders: getBeanStore().allGrinders.map((g) => ({ id: g.id, name: g.name, presetId: g.presetId ?? null })),
		containers: shareContainers()
	});
}

/** One reference the import matches against this library. */
export interface ImportMatch {
	/** `profile` (then `profile:2`, …), `coffee`, `grinder` or `container:<step>`. */
	key: string;
	/** The source's name for it. */
	name?: string | null;
	/** Local ids that may stand for it. */
	candidates: string[];
	/** Only the profile is required: without one the recipe can't run. */
	required: boolean;
	/** The one certain match, taken unless the user picks another. */
	suggestedId?: string | null;
}

/** The import preview: kept whole and handed back to apply. */
export interface ImportPreview {
	format: string;
	name: string;
	matches: ImportMatch[];
	clashes: string[];
	/** "decaid workflow". */
	formatLabel: string;
	/** What becomes of each thing the file names, in the core's words. */
	rows: ImportRow[];
	/** The recipe as a library row shows it; null = this build can't make it. */
	summary?: RecipeSummary | null;
	needsNewerCrema: boolean;
	grind?: string | null;
	steps: Record<string, unknown>[];
	[key: string]: unknown;
}

export interface ImportResult {
	recipes: RecipeDocJson[];
	profiles: unknown[];
	writes: { kind: string; id?: string }[];
}

/** What the importer matches against: this device's library. */
export function importLibrary(recipeNames: string[], recipeIds: string[]): unknown {
	const beans = getBeanStore();
	const roasterName = (id: string | null | undefined): string | undefined =>
		id ? beans.allRoasters.find((r) => r.id === id)?.name : undefined;
	const coffees = new Map<string, { coffeeKey: string; name: string; roaster: string | null; bagIds: string[] }>();
	for (const b of beans.beans.filter((b) => !b.archivedAt && !b.deletedAt)) {
		const roaster = roasterName(b.roasterId);
		const key = coffeeKey(b.name, roaster);
		if (!key) continue;
		const c = coffees.get(key) ?? { coffeeKey: key, name: b.name, roaster: roaster ?? null, bagIds: [] };
		c.bagIds.push(b.id);
		coffees.set(key, c);
	}
	return {
		recipeNames,
		recipeIds,
		profiles: getProfileStore().all,
		coffees: [...coffees.values()],
		grinders: beans.grinders.map((g) => ({ id: g.id, name: g.name, presetId: g.presetId ?? null })),
		containers: shareContainers()
	};
}

/** Whether `m` is one of the recipe's profiles. */
export const isProfileMatch = (m: ImportMatch): boolean => m.key === 'profile' || m.key.startsWith('profile:');

/** The largest recipe file read, and what to say of a larger one. */
export const recipeFileLimits = (): RecipeFileLimits => call<RecipeFileLimits>('recipe_file_limits', {});

export function importPreview(text: string, library: unknown): ImportPreview {
	return call<ImportPreview>('recipe_import_preview', { text, library, units: UNITS });
}

export function importApply(
	preview: ImportPreview,
	choices: {
		recipeId: string;
		nowMs: number;
		/** A fresh id for each profile match, in their order. */
		newProfileIds: string[];
		references: Record<string, string | null>;
	}
): ImportResult {
	return call<ImportResult>('recipe_import_apply', {
		preview,
		choices: { ...choices, grindBagId: null }
	});
}
