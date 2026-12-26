/**
 * A recipe run's steps as Manual's list draws them: the core's label, key
 * numbers and outcome. The step page and the Shot step's page (#856) show
 * the same list.
 */
import { StepStatus, WaterFollowKind, type RecipeRunView } from '#lib/core/crema-core.js';
import { stepMilkLine } from '#lib/steam/copy.js';
import { jugName } from '#lib/steam/jug.js';
import type { StepRow } from './ManualSteps.svelte';

const STATUS_LABEL: Partial<Record<StepStatus, string>> = {
	[StepStatus.Done]: 'Done',
	[StepStatus.Skipped]: 'Skipped',
	[StepStatus.Redone]: 'Redone',
	[StepStatus.Unconfirmed]: 'Not confirmed',
	[StepStatus.NotRun]: 'Not run'
};

/** The steps to list: a run's, or a recipe's own with none current. */
export type StepList = Pick<RecipeRunView, 'steps' | 'current' | 'waterFollow'>;

export function stepRows(view: StepList | null | undefined): StepRow[] {
	// The water that comes by itself after this shot (#864).
	const follows = view?.waterFollow?.kind === WaterFollowKind.Follows ? view.waterFollow.stepId : null;
	return (view?.steps ?? []).map((s) => ({
		label: s.label,
		spec: s.primary ?? '',
		// The core leaves a Steam step's milk and jug to the shell's words.
		note: s.detail?.type === 'steam' ? stepMilkLine(s.detail.content, jugName(s.detail.content.vesselId)) : (s.secondary ?? null),
		tap: s.ends.holdsForTap,
		status: STATUS_LABEL[s.status] ?? (s.id === follows ? 'Follows' : null)
	}));
}

/** The current step's row, -1 with none. */
export function currentRow(view: StepList | null | undefined): number {
	return view?.steps.findIndex((s) => s.id === view.current) ?? -1;
}
