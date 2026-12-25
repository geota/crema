/**
 * `#lib/history/detail-hold.svelte.js` — the History page's side of shot
 * detail's unsaved edits (X43).
 *
 * While the open detail holds unsaved edits its shot stays selected: a
 * filter, search or sort change that drops it from the list can't take the
 * detail, and the edits with it, away (the list says the shot is hidden by
 * the filters). Every pick that would replace the detail (a row, compare,
 * a just-logged brew) goes through {@link DetailHold.afterDiscard}, which
 * asks "Discard unsaved changes?" first.
 */

export class DetailHold {
	/** The open detail holds unsaved edits. */
	unsaved = $state(false);
	/** The shot those edits are on. */
	heldId = $state<string | null>(null);
	/** The page's Save can run: a net change, and no refused value in a field (review 11). */
	saveable = $state(false);

	/** `confirm` asks "Discard unsaved changes?"; true discards. */
	constructor(private readonly confirm: () => Promise<boolean>) {}

	/**
	 * The detail mounted for `id` says whether it holds unsaved edits, and
	 * whether its Save can run (`saveable`, default: whenever unsaved).
	 */
	report(unsaved: boolean, id: string, saveable: boolean = unsaved): void {
		if (unsaved) {
			this.unsaved = true;
			this.heldId = id;
			this.saveable = saveable;
		} else if (this.heldId === id || this.heldId === null) {
			this.unsaved = false;
			this.heldId = null;
			this.saveable = false;
		}
	}

	/** The held shot through `lookup` (gone, e.g. deleted elsewhere: none). */
	held<T>(lookup: (id: string) => T | undefined): T | undefined {
		return this.heldId ? lookup(this.heldId) : undefined;
	}

	/**
	 * Run `go`, which takes the detail away, once its unsaved edits are
	 * discarded, or at once with none. False when the user kept them.
	 */
	async afterDiscard(go: () => void): Promise<boolean> {
		if (this.unsaved && !(await this.confirm())) return false;
		this.unsaved = false;
		this.heldId = null;
		this.saveable = false;
		go();
		return true;
	}
}
