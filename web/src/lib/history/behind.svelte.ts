/**
 * `#lib/history/behind.js` — the shots that can be behind the live graph, from
 * the history to the core and back (shot-insight spec, part B).
 *
 * The core says which coffee and profile come next (`nextShotPair`), the
 * history finds their two shots (`shotsBehind`), and the core keeps the ones a
 * shot starts with and says which to draw. Nothing waits for any of it: a shot
 * started before an answer has nothing behind it.
 */
import { behindCurve } from '#lib/wasm/de1_wasm.js';
import type { CremaCore } from '#lib/core/index.js';
import { GraphBehind, type BehindPoint, type BehindShot, type ShotPair } from '#lib/core/crema-core.js';
import { historyLiveSent } from './live.svelte';
import type { ChangeSet } from '#lib/history-db/protocol.js';
import { getHistoryStore, type HistoryStore } from './store.svelte';

export interface BehindFeedDeps {
	core: Pick<CremaCore, 'nextShotPair' | 'setShotsBehind' | 'shotsBehindChanged' | 'graphBehind'>;
	/** A shot runs, or a replay has the core: nothing is read then. */
	busy: () => boolean;
	store?: () => Pick<HistoryStore, 'shotsBehind' | 'loadShot'>;
	liveSent?: () => Promise<boolean>;
}

export class BehindFeed {
	readonly #d: BehindFeedDeps;
	readonly #store: () => Pick<HistoryStore, 'shotsBehind' | 'loadShot'>;
	readonly #liveSent: () => Promise<boolean>;
	/** Moves when the core's answer may have. */
	#told = $state(0);
	/** The next shot's pair, as last asked. */
	#pair: string | null = null;
	/** The curves read last, by shot: a mark or a note reads none again. */
	#curves = new Map<string, BehindPoint[]>();
	#reading: Promise<void> | null = null;
	#again = false;

	constructor(d: BehindFeedDeps) {
		this.#d = d;
		this.#store = d.store ?? getHistoryStore;
		this.#liveSent = d.liveSent ?? historyLiveSent;
	}

	/** The coffee, the profile or the recipe may have changed: another pair is looked up. */
	check(): void {
		if (this.#d.busy()) return;
		const pair = this.#next();
		if (pair === this.#pair) return;
		this.#pair = pair;
		this.#told++;
		void this.refresh();
	}

	/**
	 * The history changed; `null`: anything may have. The core lets go of the
	 * next shot's ones the change may have made wrong, also while a shot runs,
	 * and they are read again.
	 */
	changed(change: ChangeSet | null): void {
		try {
			if (this.#d.core.shotsBehindChanged(change)) this.#told++;
		} catch {
			// A core that stopped draws nothing.
		}
		void this.refresh();
	}

	/** Reads the pair's shots again. An answer still on its way is dropped. */
	refresh(): Promise<void> {
		this.#again = true;
		this.#reading ??= this.#read().finally(() => (this.#reading = null));
		return this.#reading;
	}

	/** The core restarted and holds no shots. */
	coreRestarted(): void {
		this.#told++;
		void this.refresh();
	}

	/** The shot to draw. `shotShown`: the graph shows a shot, running or done, not the ready state. */
	drawn(setting: GraphBehind, shotShown: boolean): BehindShot | null {
		void this.#told;
		if (setting === GraphBehind.Off) return null;
		try {
			return this.#d.core.graphBehind(setting, shotShown);
		} catch {
			return null;
		}
	}

	#next(): string | null {
		try {
			return this.#d.core.nextShotPair();
		} catch {
			return null;
		}
	}

	async #read(): Promise<void> {
		while (this.#again && !this.#d.busy()) {
			this.#again = false;
			const pair = (this.#pair = this.#next());
			if (pair === null) continue;
			try {
				// The bags say which shots are the same coffee.
				if (!(await this.#liveSent())) continue;
				const shots = await this.#store().shotsBehind(JSON.parse(pair) as ShotPair);
				if (!shots) continue;
				const found = [shots.marked, shots.last].filter((s) => s !== undefined);
				const curves = new Map<string, BehindPoint[]>();
				for (const shot of found) {
					if (shot.points.length === 0) shot.points = curves.get(shot.id) ?? this.#curves.get(shot.id) ?? (await this.#curveOf(shot.id));
					if (shot.points.length > 0) curves.set(shot.id, shot.points);
				}
				this.#curves = curves;
				// Asked for before the last change, or a replay or a shot began: not the next shot's.
				if (this.#again || this.#d.busy()) continue;
				this.#d.core.setShotsBehind(pair, shots);
				this.#told++;
			} catch (e) {
				// The next change asks again.
				console.warn('[history] the shots behind the graph couldn’t be read', e);
			}
		}
	}

	async #curveOf(id: string): Promise<BehindPoint[]> {
		const samples = (await this.#store().loadShot(id))?.record.samples ?? [];
		return JSON.parse(behindCurve(JSON.stringify(samples))) as BehindPoint[];
	}
}
