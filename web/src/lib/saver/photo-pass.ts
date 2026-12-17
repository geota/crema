/**
 * The slideshow's order (Android's `PhotoPass`): a pass is fixed until used
 * up. Photos added since the last pass lead the next one, the rest are
 * shuffled with no repeats; a photo removed mid-pass is skipped. Keys only,
 * never decoded pixels.
 */
export class PhotoPass {
	#previous = new Set<string>();
	#pending: string[] = [];
	#last: string | null = null;

	constructor(private readonly random: () => number = Math.random) {}

	/** The next photo's key from the folder's keys, newest first; null when
	 *  there are none. */
	next(newestFirst: readonly string[]): string | null {
		const available = new Set(newestFirst);
		while (this.#pending.length > 0 && !available.has(this.#pending[0])) this.#pending.shift();
		if (this.#pending.length === 0) {
			const fresh = newestFirst.filter((k) => !this.#previous.has(k));
			const rest = this.#shuffled(newestFirst.filter((k) => this.#previous.has(k)));
			this.#pending = [...fresh, ...rest];
			this.#previous = available;
			// No immediate repeat across a pass boundary, when there's a choice.
			if (this.#pending.length > 1 && this.#pending[0] === this.#last) this.#pending.push(this.#pending.shift() as string);
		}
		const next = this.#pending.shift() ?? null;
		this.#last = next;
		return next;
	}

	#shuffled(keys: string[]): string[] {
		const out = [...keys];
		for (let i = out.length - 1; i > 0; i--) {
			const j = Math.floor(this.random() * (i + 1));
			[out[i], out[j]] = [out[j], out[i]];
		}
		return out;
	}
}
