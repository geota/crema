/**
 * What History's Recipe section reads (recipes-unified §4.6): the run and its
 * shots' numbers, never their curves. The lines are the core's
 * (`run_detail_view`); a run it can't read has no section.
 */
import { runDetailView, runShotIds, type RunRecordJson } from '#lib/brew/recipe-doc.js';
import type { RunDetailRecipe, RunDetailView } from '#lib/core/crema-core.js';
import type { ShotFields, StoredShot } from './model.js';

/** The section of a row in `run`; `row` finds a shot still in the history. */
export function runSection(
	run: RunRecordJson,
	row: (id: string) => ShotFields | undefined,
	library: RunDetailRecipe[] | null
): RunDetailView | null {
	const shots = runShotIds(run).flatMap((id) => {
		const s = row(id);
		return s ? [{ id, profileName: s.profileName, yieldTarget: s.yieldTarget, metadata: s.metadata, duration: s.record.duration }] : [];
	});
	return read({ run, shots }, library);
}

/** The section of a guided brew from before recipes (§4.5): its name and stage marks. */
export function legacyRunSection(shot: StoredShot, library: RunDetailRecipe[] | null): RunDetailView | null {
	const { recipeName, brewSeries, record } = shot;
	const row = { recipeName, brewSeries: { stageMarks: brewSeries?.stageMarks ?? [] }, record: { duration: record.duration } };
	return read({ row }, library);
}

function read(of: Parameters<typeof runDetailView>[0], library: RunDetailRecipe[] | null): RunDetailView | null {
	try {
		return runDetailView(of, library);
	} catch {
		return null;
	}
}
