/**
 * `#lib/history/history-bags.js` — the bean library and history.db agree on
 * the bags' weights (X70). history.db holds them: a shot's row and what it
 * takes land there in one transaction, and the library is a copy.
 *
 * - **Only the recipe app's tab has one of these**, the one that owns the app
 *   (`takeAppOwner`): no other page reconciles or saves a weight.
 * - **`reconcile`** comes first each time history.db is opened: until then it
 *   takes from no bag (`bagsNotReady`), and what takes waits. The file is
 *   opened again by a new owner too: a Worker that restarted, a tab that came
 *   back from the background.
 * - **`copy`** follows every write: it reads the weights and saves the library
 *   if they differ. Once too often is harmless; one that never came is made up
 *   for by the next, and by every start.
 * - **`set`** is every other change of a weight, in history.db first.
 *
 * One at a time, in order: a copy read before a set never lands after it.
 */
import type { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import type { BagMoves, BagOf, HistoryBags as Held, LibraryBags, SetBags, WaitingDebit } from '#lib/history-db/protocol.js';
import type { CaptureCommit, RecipeInboxEntry } from '#lib/history-db/recipe-capture.js';

type Client = Pick<HistoryDbClient, 'once' | 'read'> & Partial<Pick<HistoryDbClient, 'onChange' | 'onBagsNotReady' | 'resendWrites'>>;
type Library = Pick<BeanLibraryStore, 'storedBags' | 'takeHistoryBags' | 'holdBags' | 'bagsToTell' | 'bagsTold' | 'bagsAreHistorys' | 'onBagsMoved' | 'onBagsStored'>;

/** What became of a set: made, or not, as a shot still waits or history can't be used. */
export type BagSet = 'set' | 'waiting' | 'unavailable';
/** Why a weight isn't set, for the person. */
export const BAG_NOT_SET: Record<Exclude<BagSet, 'set'>, string> = {
	waiting: 'Still saving a shot. Try again in a moment.',
	unavailable: 'History isn’t available, so the bag’s weight can’t be changed.'
};
/** The history store: the shots that still have to take. */
type Shots = { landTakes(): Promise<boolean>; readonly takesWaiting: boolean };

const codeOf = (e: unknown): string | undefined => (e as { code?: string } | null)?.code;
export const isBagsNotReady = (e: unknown): boolean => codeOf(e) === 'bagsNotReady';

export class HistoryBags {
	#client: Client;
	readonly #library: Library;
	readonly #waiting: () => Promise<WaitingDebit[]>;
	#ready = false;
	#closed = false;
	#chain: Promise<unknown> = Promise.resolve();
	#reconciling: Promise<void> | null = null;
	#copying: Promise<void> | null = null;
	#unlisten: (() => void)[] = [];
	onLog: (line: string) => void = (line) => console.warn('[Crema]', line);

	/** `waiting`: what an older version left half done ({@link waitingDebits}). */
	constructor(client: Client, library: Library, waiting: () => Promise<WaitingDebit[]>) {
		this.#client = client;
		this.#library = library;
		this.#waiting = waiting;
		library.bagsAreHistorys();
		library.onBagsMoved = () => this.#quietly('Bags not told to history', this.#run(() => this.#tell()));
		library.onBagsStored = (id) => this.#quietly('Bags not confirmed', this.#once('confirmBags', id));
		this.#listen();
		current = this;
	}

	#listen(): void {
		const c = this.#client;
		this.#unlisten = [
			c.onChange?.(() => this.#quietly('Bags not copied', this.copy())),
			c.onBagsNotReady?.(() => {
				this.#ready = false;
				this.#quietly('Bags not reconciled', this.reconcile());
			})
		].filter((off) => off !== undefined);
	}

	/** A recovery put the history in another file, with a client of its own. */
	follow(client: Client): void {
		if (this.#closed) return;
		for (const off of this.#unlisten.splice(0)) off();
		this.#client = client;
		this.#ready = false;
		this.#listen();
	}

	close(): void {
		this.#closed = true;
		for (const off of this.#unlisten.splice(0)) off();
		if (current === this) current = null;
	}

	/** The two agree on the bags. Rejects, with nothing changed here, when the
	 * library can't be read or history can't be used: what takes goes on waiting. */
	reconcile(): Promise<void> {
		return (this.#reconciling ??= this.#run(() => this.#reconcile()).finally(() => (this.#reconciling = null)));
	}

	async #reconcile(): Promise<void> {
		const waiting = await this.#waiting();
		const library = this.#library.storedBags();
		const held = await this.#once<Held>('reconcileBags', { ...library, waiting } satisfies LibraryBags);
		if (this.#closed) return;
		this.#ready = true;
		this.#library.takeHistoryBags(held, library.id);
		// Bags only memory has: the library couldn't be saved with them.
		await this.#tell();
		this.#client.resendWrites?.();
	}

	/** A write history may refuse as `bagsNotReady`: its file was opened again
	 * since the two last agreed. They do, and it is made once more. */
	async agreed<T>(write: () => Promise<T>, reconcile = () => this.reconcile()): Promise<T> {
		try {
			return await write();
		} catch (e) {
			if (!isBagsNotReady(e)) throw e;
			this.#ready = false;
			await reconcile();
			return write();
		}
	}

	/** The weights as they are now, into the library. */
	copy(): Promise<void> {
		return (this.#copying ??= this.#run(async () => {
			this.#copying = null;
			await this.#copy();
		}));
	}

	async #copy(): Promise<void> {
		if (!this.#ready) return;
		const held = await this.#held();
		if (held && !this.#closed) this.#library.takeHistoryBags(held);
	}

	#held(): Promise<Held | null> {
		return this.#client.read<Held | null>('bags');
	}

	/** Bags that entered or left the library, before a shot takes from one. */
	tell(): Promise<void> {
		return this.#run(() => this.#tell());
	}

	async #tell(): Promise<void> {
		const told = this.#library.bagsToTell;
		if (!told || !this.#ready) return;
		try {
			await this.#once<BagMoves>('setBags', told satisfies SetBags);
		} catch (e) {
			if (isBagsNotReady(e)) {
				this.#ready = false;
				throw e;
			}
			// The answer may have been lost, and a shot may have taken since: a
			// bag that is there isn't set again, or the shot's grams come back.
			const there = new Set((await this.#held())?.bags.map((b) => b.beanId));
			if (!told.bags.every((b) => there.has(b.beanId)) || told.forget.some((id) => there.has(id))) throw e;
		}
		this.#library.bagsTold(told);
	}

	/**
	 * Set `bags` in history.db (`all`: to no others), and only then `save` the
	 * library, which finds them there. The shots that wait land first, as they
	 * came off the weight before this one. `bags` is asked after that, with the
	 * library as they left it, or it would put back what they took.
	 */
	async set(bags: () => BagOf[], save: () => void, shots: Shots, all = false): Promise<BagSet> {
		try {
			if (!this.#ready) await this.reconcile();
		} catch {
			return 'unavailable';
		}
		if (!(await shots.landTakes())) return 'waiting';
		return this.#run(async () => {
			let set: BagOf[] | null;
			try {
				// This holds the chain: `reconcile()` would wait for it.
				set = await this.agreed(async () => {
					await this.#copy();
					// One that finished meanwhile. From here to the request nothing can.
					if (shots.takesWaiting) return null;
					const now = bags();
					await this.#once<BagMoves>('setBags', { bags: now, all } satisfies SetBags);
					return now;
				}, () => this.#reconcile());
			} catch {
				// It may have landed: the copy shows it then.
				void this.copy().catch(() => {});
				return 'unavailable';
			}
			if (!set) return 'waiting';
			this.#library.holdBags(set, all);
			save();
			return 'set';
		});
	}

	#once<T>(name: Parameters<HistoryDbClient['once']>[0], arg?: unknown): Promise<T> {
		return this.#client.once<T>(name, arg);
	}

	#run<T>(work: () => Promise<T>): Promise<T> {
		const next = this.#chain.then(() => {
			if (this.#closed) throw new Error('Crema is closing');
			return work();
		});
		this.#chain = next.catch(() => {});
		return next;
	}

	/** Nobody waits for this one: the next one, or the next start, makes up for it. */
	#quietly(what: string, work: Promise<unknown>): void {
		work.catch((e: unknown) => {
			if (!this.#closed) this.onLog(`${what}: ${e instanceof Error ? e.message : String((e as { message?: unknown } | null)?.message ?? e)}`);
		});
	}
}

let current: HistoryBags | null = null;
/** This page's, when it runs the recipe app. */
export function historyBags(): HistoryBags | null {
	return current;
}

/** Whether a weight can be set now, for a restore, which must not start otherwise. */
export async function bagsSettable(library: Pick<BeanLibraryStore, 'historyHoldsBags'>, shots: Shots): Promise<BagSet> {
	if (!library.historyHoldsBags) return 'set';
	try {
		if (!current) return 'unavailable';
		await current.reconcile();
	} catch {
		return 'unavailable';
	}
	return (await shots.landTakes()) ? 'set' : 'waiting';
}

/**
 * Set bags' weights where they are held: in history.db first, then `save`
 * the library; or, in a page whose library holds them, only that, at once.
 * `bags` is worked out from the library as it is when it's called: once no
 * shot is still to take from it. Unless it answers `set`, `save` hasn't run.
 */
export async function setBags(
	library: Pick<BeanLibraryStore, 'historyHoldsBags'>,
	bags: () => BagOf[],
	save: () => void,
	shots: Shots,
	all = false
): Promise<BagSet> {
	if (library.historyHoldsBags) return current ? current.set(bags, save, shots, all) : 'unavailable';
	save();
	return 'set';
}

/** What `commit` takes, in the order an older version charged it. */
function frozenDebits(commit: CaptureCommit): WaitingDebit[] {
	return [commit.component_debit, commit.aborted_ground?.plan, commit.brew_debit].flatMap((plan) => {
		const remaining = plan?.debit?.remaining;
		if (!plan?.rowId || !plan.bag || remaining == null) return [];
		const before = plan.bag.weight.remaining;
		return [{ shotId: plan.rowId, beanId: plan.bag.beanId, before, grams: Math.fround(before) - Math.fround(remaining) }];
	});
}

/**
 * The debits an older version froze for the head of its inbox and may not
 * have charged yet, or charged with no row (design section 7). Of a shot with no
 * recipe, and of what was set aside, each part left is one debit: written,
 * as nothing in the store tells that an aborted one was.
 */
export function waitingDebits(inbox: readonly RecipeInboxEntry[]): WaitingDebit[] {
	const [head] = inbox;
	const progress = head?.progress;
	if (!progress) return [];
	if ('commit' in progress) return frozenDebits(progress.commit);
	const { unowned } = progress;
	return [unowned, ...(unowned.then ?? [])].flatMap(({ rowJson, debit }, i) => {
		if (!debit) return [];
		return [{
			shotId: shotIdOf(rowJson) ?? (i === 0 ? shotIdOf(unowned.present.shotJson) : null) ?? `aside:${head.id}:${i}`,
			beanId: debit.beanId,
			before: debit.before,
			grams: Math.fround(debit.before) - Math.fround(debit.remaining),
			written: true
		}];
	});
}

export function shotIdOf(json: unknown): string | null {
	if (typeof json !== 'string') return null;
	const id = (JSON.parse(json) as { id?: unknown } | null)?.id;
	return typeof id === 'string' && id ? id : null;
}
