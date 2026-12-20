/**
 * What the History list says about the recipe a row came from (recipes-unified
 * §4.6, #1224): the rows on screen, with the runs they belong to, go to the
 * core in one call (`run_row_views`). A row with no view is drawn as it
 * always was.
 */
import { runRowViews } from '#lib/brew/recipe-doc.js';
import type { RunRecordJson } from '#lib/brew/recipe-doc.js';
import type { RunDetailRecipe, RunRowView } from '#lib/core/crema-core.js';
import type { ShotRow } from './model.js';

/** The rows asked about come in blocks of this many items, with one block of lead each way. */
export const RUN_ROWS_BLOCK = 32;

/** The items to ask about while `[start, end)` are on screen: whole blocks, so a scroll of one row asks nothing new. */
export function runRowsRange(start: number, end: number, count: number): { start: number; end: number } {
	const first = Math.floor(start / RUN_ROWS_BLOCK) - 1;
	const last = Math.ceil(end / RUN_ROWS_BLOCK) + 1;
	return { start: Math.max(0, first * RUN_ROWS_BLOCK), end: Math.min(count, last * RUN_ROWS_BLOCK) };
}

export interface RunRowsOptions {
	/** The rows in {@link runRowsRange}, as they are now. */
	rows(): readonly ShotRow[];
	/** Every recipe, deleted ones too; null when the library can't be read. */
	library(): RunDetailRecipe[] | null;
	/** The stored runs of `ids`; a missing one is left out. */
	loadRuns(ids: readonly string[]): Promise<RunRecordJson[]>;
	/** Calls back when anything in the history changed. */
	onChange?(f: () => void): () => void;
}

/** The part of a row the core reads. */
const slim = (s: ShotRow): unknown => ({
	id: s.id,
	run: s.run,
	runOnly: s.runOnly,
	recipeName: s.recipeName,
	brewMethod: s.brewMethod,
	metadata: { drinker: s.metadata.drinker },
	record: { duration: s.record.duration }
});

/** Made in a component's setup: it reads the runs in an effect. */
export class RunRows {
	readonly #o: RunRowsOptions;
	#runs = $state.raw<ReadonlyMap<string, RunRecordJson>>(new Map());
	/** Moves when the history changed: every run on screen is read again. */
	#gen = $state(0);
	/** Which rows had a parts line, kept as they scroll away, so their height stays. */
	readonly #tall = new Map<string, boolean>();

	readonly #rows = $derived.by(() => this.#o.rows().filter((s) => s.run != null || !!s.recipeName?.trim()));
	/** The runs of {@link #rows}, as one string: a row edit doesn't read them again. */
	readonly #wanted = $derived([...new Set(this.#rows.flatMap((s) => s.run?.runId || []))].sort().join('\n'));
	readonly #views = $derived.by((): ReadonlyMap<string, RunRowView> => {
		const out = new Map<string, RunRowView>();
		const rows = this.#rows;
		if (rows.length === 0) return out;
		const runs = this.#wanted.split('\n').flatMap((id) => this.#runs.get(id) ?? []);
		try {
			runRowViews(rows.map(slim), runs, this.#o.library()).forEach((view, i) => {
				if (!view) return;
				out.set(rows[i].id, view);
				this.#tall.set(rows[i].id, !!view.parts);
			});
		} catch {
			// The core can't answer: the rows are drawn as they were before runs.
		}
		return out;
	});

	/** The rows with a parts line, as one string: the list places its rows again only when it changes. */
	readonly #tallKey = $derived.by(() => {
		void this.#views;
		return [...this.#tall].flatMap(([id, tall]) => (tall ? [id] : [])).join('\n');
	});

	constructor(o: RunRowsOptions) {
		this.#o = o;
		let gen = -1;
		const asked = new Set<string>();
		let gone = false;
		$effect(() => {
			const now = this.#gen;
			const wanted = this.#wanted;
			if (now !== gen) asked.clear();
			gen = now;
			// A run still going has no record yet: the next change asks again.
			const ids = wanted === '' ? [] : wanted.split('\n').filter((id) => !asked.has(id));
			if (ids.length === 0) return;
			for (const id of ids) asked.add(id);
			void o.loadRuns(ids).then((found) => {
				if (gone || now !== gen) return;
				const next = new Map(this.#runs);
				for (const id of ids) next.delete(id);
				for (const r of found) next.set(String(r.id), r);
				this.#runs = next;
			});
		});
		$effect(() => {
			const off = o.onChange?.(() => this.#gen++);
			return () => {
				gone = true;
				off?.();
			};
		});
	}

	/** What row `id` says about its recipe; null = nothing, or not read yet. */
	of(id: string): RunRowView | null {
		return this.#views.get(id) ?? null;
	}

	/** Row `id` has a parts line. */
	hasParts(id: string): boolean {
		void this.#tallKey;
		return this.#tall.get(id) ?? false;
	}
}
