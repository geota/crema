/** The Done card's row (#1060): a run's run-only row, else its first, among the newest rows. */
import { expect, it } from 'vitest';
import type { ShotRow } from './model';
import { RUN_ROW_WINDOW, runRow } from './reads.svelte';

const row = (id: string, runId?: string, runOnly = false) =>
	({ id, run: runId ? { runId, stepId: 's', stepNo: 1, stepCount: 1 } : undefined, runOnly: runOnly || undefined, metadata: {} }) as unknown as ShotRow;

it("finds the run's run-only row, else its first, among the newest", () => {
	const q = runRow('run:a');
	const live = [row('x'), row('a1', 'run:a'), row('a0', 'run:a', true), row('b', 'run:b')];
	expect(q.p3({ live, raw: live })?.id).toBe('a0');
	expect(q.p3({ live: [row('x'), row('a1', 'run:a')], raw: [] })?.id).toBe('a1');
	expect(q.p3({ live: [row('b', 'run:b')], raw: [] })).toBeNull();
	// Past the window: not looked for.
	const old = [...Array.from({ length: RUN_ROW_WINDOW }, (_, i) => row(`n${i}`)), row('a', 'run:a')];
	expect(q.p3({ live: old, raw: old })).toBeNull();
});
