/**
 * `#lib/restore/flow` — a restore from the user's side: plan, the report
 * where the plan or the mode needs a yes, then the run and how it went. The
 * dialogs and the run are passed in, so the Settings section and the tests
 * drive the same steps.
 */
import { Verdict, type BackupDestination, type ConfirmAction, type RestorePlan } from '#lib/core/crema-core.js';
import { backUpFirstLabelJson } from '#lib/wasm/de1_wasm.js';
import type { RestoreOutcome, WebMode } from './engine';
import { confirmText, deletedHere, outcomeMessage, refusalMessage } from './report';

/** What the flow needs from the app. */
export interface RestoreFlowDeps {
	plan: (reviveDeleted: boolean) => Promise<RestorePlan>;
	run: (reviveDeleted: boolean, expected: RestorePlan) => Promise<RestoreOutcome>;
	/** Two answers and a dismiss (`null`). */
	choose: (o: { title: string; message: string; primaryLabel: string; secondaryLabel: string }) => Promise<
		'primary' | 'secondary' | null
	>;
	/**
	 * A yes before `action` runs, asked only where the plan's gate
	 * ({@link RestorePlan.confirm}) asks: the confirm adapter reads the
	 * action's gate from the core's table, so a Replace's typed word comes
	 * from the core, never from here (#608, #602).
	 */
	confirm: (o: { title: string; message: string; confirmLabel: string; action: ConfirmAction }) => Promise<boolean>;
	/** Run a backup and say how it went: Replace's "Back up first". */
	backUp: () => Promise<string>;
	/** Where {@link backUp} goes, for its button: Drive when connected, else a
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

/** The "Back up first" button, by where the backup goes: the core's words (#680). */
export function backUpLabel(to: BackupDestination): string {
	return JSON.parse(backUpFirstLabelJson(JSON.stringify(to))) as string;
}

/**
 * The plan's gate says whether to ask ({@link RestorePlan.confirm}): a clean
 * Merge runs at once. Replace offers Back up first, and then asks for the
 * plan's typed word before it runs (#608). A Merge whose
 * backup has shots deleted here offers to bring them back, and then shows
 * the numbers that would bring before running them. A device that changed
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
			const message = backedUp ? `${backedUp}\n\n${report.message}` : report.message;
			if (mode === 'wipe') {
				const choice = await deps.choose({
					title,
					message,
					primaryLabel: backUpLabel(deps.backUpTo()),
					secondaryLabel: 'Replace'
				});
				if (choice === null) return { line: 'Nothing was changed.', outcome: null };
				if (choice === 'primary') {
					backedUp = await deps.backUp();
					deps.say(backedUp);
					plan = await deps.plan(revive);
					continue;
				}
				// Replace wipes this device: the plan's gate (typed ERASE) before it runs.
				const yes = await deps.confirm({ title, message, confirmLabel: 'Replace everything', action: { type: 'restoreReplace' } });
				if (!yes) return { line: 'Nothing was changed.', outcome: null };
				// A newer pick's report opened over the gate (#425).
				if (deps.superseded?.()) return { line: OLDER_PICK, outcome: null };
			} else if (deletedHere(plan) > 0 && !revive) {
				const choice = await deps.choose({
					title,
					message,
					primaryLabel: 'Restore',
					secondaryLabel: 'Bring them back too'
				});
				if (choice === null) return { line: 'Nothing was changed.', outcome: null };
				if (choice === 'secondary') {
					// Bringing them back changes the numbers: show those first.
					revive = true;
					plan = await deps.plan(true);
					continue;
				}
			} else if (!(await deps.confirm({ title, message, confirmLabel: 'Restore', action: { type: 'restoreMerge' } }))) {
				return { line: 'Nothing was changed.', outcome: null };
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

