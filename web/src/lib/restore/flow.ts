/**
 * `#lib/restore/flow` — a restore from the user's side: plan, the report
 * where the plan or the mode needs a yes, then the run and how it went. The
 * dialogs and the run are passed in, so the Settings section and the tests
 * drive the same steps.
 */
import { Verdict, type BackupDestination, type ConfirmAction, type RestorePlan } from '#lib/core/crema-core.js';
import type { ChoiceText, ChoiceValues, ConfirmChoice } from '#lib/components/shared/confirm-dialog.svelte.js';
import { backUpFirstLabelJson } from '#lib/wasm/de1_wasm.js';
import type { RestoreOutcome, WebMode } from './engine';
import { confirmText, deletedHere, outcomeMessage, refusalMessage } from './report';

/** What the flow needs from the app. */
export interface RestoreFlowDeps {
	plan: (reviveDeleted: boolean) => Promise<RestorePlan>;
	run: (reviveDeleted: boolean, expected: RestorePlan) => Promise<RestoreOutcome>;
	/**
	 * A yes before `action` runs, asked only where the plan's gate
	 * ({@link RestorePlan.confirm}) asks: the confirm adapter reads the
	 * action's gate from the core's table, so a Replace's typed word comes
	 * from the core, never from here (#608, #602). Any choice (back up first,
	 * bring deleted shots back) sits inside this one dialog (X44); it
	 * resolves their values, or `null` when dismissed.
	 */
	confirm: (o: {
		title: string;
		message: ChoiceText;
		confirmLabel: ChoiceText;
		action: ConfirmAction;
		choices?: readonly ConfirmChoice[];
	}) => Promise<ChoiceValues | null>;
	/**
	 * Run a backup and say how it went: Replace's "Back up first". `ok` only
	 * when the backup was saved whole; anything else replaces nothing.
	 */
	backUp: () => Promise<{ ok: boolean; line: string }>;
	/** Where {@link backUp} goes, for its choice: Drive when connected, else a
	 *  file. Required, so the label always says where the backup really goes (#680). */
	backUpTo: () => BackupDestination;
	/** A line for the user while it runs. */
	say: (line: string) => void;
	/**
	 * Whether a newer pick is under way: at its report, or running. One still
	 * being read is not, as it may yet be refused. This one's report would
	 * replace the newer one's dialog, so it ends instead (#413, #425).
	 */
	superseded?: () => boolean;
	/** This pick's plan stands (it wasn't refused): it is at its report or running from now on. */
	reported?: () => void;
}

/** An older pick's restore found the device changed after a newer pick (#413). */
export const PICK_AGAIN = 'That backup changed while restoring; pick it again.';

/** An older pick got to its report after a newer pick got to its own, or ran (#425). */
export const OLDER_PICK = 'A newer restore is under way; nothing was changed from the earlier pick.';

/** One pick's part in {@link RestorePicks}. */
export interface RestorePick {
	/** {@link RestoreFlowDeps.superseded} for this pick. */
	superseded: () => boolean;
	/** {@link RestoreFlowDeps.reported} for this pick. */
	reported: () => void;
	/** Its flow has ended: refused, dismissed, failed or done. */
	end: () => void;
}

/**
 * The picks under way, from a file or Drive: the newest pick wins (#413,
 * #425). A pick counts against older ones from when its plan stands until
 * its flow ends, not while it is still being read.
 */
export class RestorePicks {
	#started = 0;
	readonly #shown = new Set<number>();

	/** A new pick, newer than every one before it. */
	start(): RestorePick {
		const pick = ++this.#started;
		return {
			superseded: () => [...this.#shown].some((p) => p > pick),
			reported: () => void this.#shown.add(pick),
			end: () => void this.#shown.delete(pick)
		};
	}
}

/** The "Back up first" choice, by where the backup goes: the core's words (#680). */
export function backUpLabel(to: BackupDestination): string {
	return JSON.parse(backUpFirstLabelJson(JSON.stringify(to))) as string;
}

/** "N shot(s)". */
const shots = (n: number): string => `${n} shot${n === 1 ? '' : 's'}`;

/**
 * The plan's gate says whether to ask ({@link RestorePlan.confirm}): a clean
 * Merge runs at once. Replace asks in one dialog (X44): Back up first (on by
 * default) or not, and the plan's typed word (#608). Backing up runs first,
 * and only a backup that was saved lets the replace run; one that wasn't
 * comes back to the report, saying so. A Merge whose backup has shots
 * deleted here offers to bring them back with a checkbox, and the report's
 * numbers follow the checkbox before anything runs. A device that changed
 * while the report was open shows the new numbers and asks again. The
 * newest pick wins: this one ends, rather than ask or run, once a newer pick
 * is under way (#413, #425). Returns the line to show after, or the outcome
 * for the caller to finish.
 */
export async function restoreFlow(
	mode: WebMode,
	deps: RestoreFlowDeps
): Promise<{ line: string; outcome: RestoreOutcome | null }> {
	let revive = false;
	let plan = await deps.plan(false);
	let ask = plan.confirm.type !== 'none';
	/** How "Back up first" went, leading the report it comes back to (#608 review). */
	let backedUp: string | null = null;
	for (;;) {
		if (plan.verdict === Verdict.Refused) return { line: refusalMessage(plan), outcome: null };
		deps.reported?.();
		// Its dialog would preempt the newer pick's, and its run go under it (#425).
		if (deps.superseded?.()) return { line: OLDER_PICK, outcome: null };
		if (ask) {
			const report = confirmText(plan);
			const { title } = report;
			// Shown where Replace is decided: no one types ERASE thinking they have a backup they don't.
			const lead = backedUp ? `${backedUp}\n\n` : '';
			if (mode === 'wipe') {
				const answer = await deps.confirm({
					title,
					message: lead + report.message,
					choices: [
						{
							id: 'backup',
							label: 'Back up first',
							kind: 'chips',
							options: [
								{ value: 'yes', label: backUpLabel(deps.backUpTo()) },
								{ value: 'no', label: 'Don\u2019t back up' }
							],
							value: 'yes'
						}
					],
					confirmLabel: (v) => (v.backup === 'no' ? 'Replace everything' : 'Back up, then replace'),
					// Replace wipes this device: the plan's gate (typed ERASE) before it runs.
					action: { type: 'restoreReplace' }
				});
				if (answer == null) return { line: 'Nothing was changed.', outcome: null };
				// A newer pick's report opened over the gate (#425).
				if (deps.superseded?.()) return { line: OLDER_PICK, outcome: null };
				if (answer.backup !== 'no') {
					const made = await deps.backUp();
					deps.say(made.line);
					if (!made.ok) {
						// Nothing replaced: back to the report, which says why.
						backedUp = made.line;
						plan = await deps.plan(revive);
						continue;
					}
					if (deps.superseded?.()) return { line: OLDER_PICK, outcome: null };
				}
			} else if (deletedHere(plan) > 0 && !revive) {
				// Both reports up front, so the numbers follow the checkbox.
				const revived = await deps.plan(true);
				const reviveReport = revived.verdict === Verdict.Refused ? null : confirmText(revived);
				const answer = await deps.confirm({
					title,
					message: (v) => lead + (v.revive === 'true' && reviveReport ? reviveReport.message : report.message),
					choices: reviveReport
						? [
								{
									id: 'revive',
									kind: 'check',
									options: [
										{ value: 'true', label: `Also bring back ${shots(deletedHere(plan))} deleted on this device` }
									],
									value: 'false'
								}
							]
						: [],
					confirmLabel: 'Restore',
					action: { type: 'restoreMerge' }
				});
				if (answer == null) return { line: 'Nothing was changed.', outcome: null };
				if (deps.superseded?.()) return { line: OLDER_PICK, outcome: null };
				if (answer.revive === 'true' && reviveReport) {
					revive = true;
					plan = revived;
				}
			} else {
				const answer = await deps.confirm({
					title,
					message: lead + report.message,
					confirmLabel: 'Restore',
					action: { type: 'restoreMerge' }
				});
				if (answer == null) return { line: 'Nothing was changed.', outcome: null };
			}
		}
		deps.say('Restoring… Other Crema tabs will reload when this finishes.');
		const outcome = await deps.run(revive, plan);
		if (outcome.kind === 'changed') {
			if (deps.superseded?.()) return { line: PICK_AGAIN, outcome: null };
			plan = outcome.plan;
			ask = true;
			backedUp = null;
			deps.say(outcomeMessage(outcome));
			continue;
		}
		return { line: outcomeMessage(outcome), outcome };
	}
}

