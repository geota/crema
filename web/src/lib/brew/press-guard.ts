/**
 * What a press on Brew's buttons may do (`planning/specs/recipe-brew-page.md`
 * §4). A gesture belongs to its own pointer and to what its button showed when
 * it began: if that changed before the release, it does nothing, and another
 * finger's press or release says nothing about it.
 *
 * Where the big button becomes one that can start the machine (Next, then
 * Start), only a new press counts that begins {@link START_HOLD_MS} after the
 * new button appeared and after every press from before it ended. A second tap
 * of a double tap on Next is a real tap on the next step's Start: only its
 * time gives it away. A small button that ends the drink ignores a double tap
 * the same way, as it can take the place of the one just tapped (Pause, then
 * End). A sheet that closes over the page counts as both ({@link
 * PressGuard.uncovered}). Stop never waits.
 *
 * One guard for the page, not one per button: swapping the button, or the
 * recipe's for Coffee, can't reset it. A card with its own, for its own
 * buttons' places, still asks the page's whether a sheet just closed.
 */

/** How long after it appears a start takes no press, ms: as the mode chips' own hold (`MODE_START_HOLD_MS`). */
export const START_HOLD_MS = 1000;
/** A second tap this soon after one is the same double tap, ms: the platforms' own. */
export const DOUBLE_TAP_MS = 300;

/** What a button shows: `id` is its whole identity (action, recipe, run and step). */
export interface Control {
	id: string;
	/** It can start the machine. */
	starts: boolean;
	/** It moves a recipe's hand steps on: Next, Skip, Back. */
	hand: boolean;
	/** It ends the drink or drops its shot, for good: End, "Don't count that shot". */
	ends?: boolean;
}

interface Press {
	control: Control;
	at: number;
	button: EventTarget | null;
	/** The pointer or the key is still down. */
	held: boolean;
	/** Its click still counts: not cancelled, dragged off or left by the focus. */
	valid: boolean;
	/** Its pointer's type; null for a key. */
	type: string | null;
}

/** The key's place among the pointers. */
const KEYBOARD_PRESS = 'key';

export class PressGuard {
	/** Each pointer's press, under way or released and not clicked yet. */
	readonly #presses = new Map<number | typeof KEYBOARD_PRESS, Press>();
	/** The big button now. */
	#main: string | null = null;
	/** When a start took the big button's place, and from when it takes presses. */
	#appearedAt = -Infinity;
	#startsFrom = -Infinity;
	#handActedAt = -Infinity;
	/** When the small buttons last changed places, or a press last did something. */
	#shiftedAt = -Infinity;
	#row: string | null = null;
	/** When a sheet over the page last closed. */
	#uncoveredAt = -Infinity;
	readonly #now: () => number;
	readonly #page: PressGuard | null;

	/** `page`: the page's guard, for a button with a guard of its own. What is too early there is here. */
	constructor(now: () => number = () => performance.now(), page: PressGuard | null = null) {
		this.#now = now;
		this.#page = page;
	}

	/** The big button shows `control` now. Call it on every change, before the page draws it. */
	shows(control: Pick<Control, 'id' | 'starts'>): void {
		if (control.id === this.#main) return;
		const first = this.#main === null;
		this.#main = control.id;
		if (first) return;
		this.#appearedAt = control.starts ? this.#now() : -Infinity;
		this.#startsFrom = this.#appearedAt + START_HOLD_MS;
	}

	/** The small buttons are `row` now, in order: any may stand where another did. Call it as {@link shows}. */
	places(row: string): void {
		if (this.#row !== null && row !== this.#row) this.#shiftedAt = this.#now();
		this.#row = row;
	}

	/**
	 * A sheet over the page closed: the buttons under it are back, and the tap
	 * that closed it, or its double tap's second, isn't theirs. A start takes a
	 * new press as if it had just appeared.
	 */
	uncovered(): void {
		const now = this.#now();
		this.#uncoveredAt = this.#appearedAt = this.#handActedAt = this.#shiftedAt = now;
		this.#startsFrom = now + START_HOLD_MS;
	}

	/** Whether a press from `at` is too early for a start beside the big button (Hot water, Steam, Flush): it closed a sheet, or was that tap's second. */
	early(at: number): boolean {
		return at < this.#uncoveredAt + START_HOLD_MS;
	}

	/** A pointer goes down on a button that shows `control`. */
	down(control: Control, e: Pick<PointerEvent, 'currentTarget' | 'pointerId' | 'pointerType' | 'isPrimary' | 'button'>): void {
		// The mouse's other buttons press nothing, and may never report their release.
		if (e.button) return;
		for (const [id, p] of this.#presses) {
			// Released long since with no click; or its release never came: a first finger means no other is down.
			if (!p.held || id === e.pointerId || (e.isPrimary && p.type === e.pointerType)) this.#drop(id);
		}
		this.#presses.set(e.pointerId, { control, at: this.#now(), button: e.currentTarget, held: true, valid: true, type: e.pointerType });
		window.addEventListener('pointerup', this.#up, { capture: true });
		window.addEventListener('pointercancel', this.cancel, { capture: true });
	}

	/** `press` is over: a start that appeared under it counts from here. */
	#release(press: Press): void {
		if (!press.held) return;
		press.held = false;
		// Only a press from before it: an early tap on the start itself doesn't put it off again.
		if (press.at <= this.#appearedAt) this.#startsFrom = this.#now() + START_HOLD_MS;
		if (this.#fingers().length > 0) return;
		window.removeEventListener('pointerup', this.#up, { capture: true });
		window.removeEventListener('pointercancel', this.cancel, { capture: true });
	}

	/** The pointers still down. */
	#fingers(): Press[] {
		return [...this.#presses.values()].filter((p) => p.held && p.type !== null);
	}

	#drop(id: number | typeof KEYBOARD_PRESS): void {
		const press = this.#presses.get(id);
		if (!press) return;
		this.#presses.delete(id);
		this.#release(press);
	}

	#up = (e: PointerEvent): void => {
		const press = this.#presses.get(e.pointerId);
		if (!press) return;
		this.#release(press);
		// Released off its button, it has no click.
		if (!press.valid || (press.button instanceof Node && !(e.target instanceof Node && press.button.contains(e.target)))) this.#presses.delete(e.pointerId);
	};

	/** The browser took this pointer's press for something else, a scroll: no click comes. */
	cancel = (e: Pick<PointerEvent, 'pointerId'>): void => this.#drop(e.pointerId);

	/** The focus left a button: its presses do nothing. A finger still on it is down all the same. */
	blur = (e: Pick<FocusEvent, 'currentTarget'>): void => {
		for (const [id, p] of this.#presses) {
			if (p.button !== e.currentTarget) continue;
			p.valid = false;
			if (id === KEYBOARD_PRESS || !p.held) this.#drop(id);
		}
	};

	/** The press a click ends: its own pointer's, or where the browser doesn't name it the last one released on this button. */
	#own(e: ClickLike): Press | null {
		const own = (id: number | typeof KEYBOARD_PRESS): Press | null => {
			const press = this.#presses.get(id) ?? null;
			this.#drop(id);
			return press?.valid ? press : null;
		};
		if (e.detail === 0) return own(KEYBOARD_PRESS);
		if (e.pointerId !== undefined && this.#presses.has(e.pointerId)) return own(e.pointerId);
		const here = [...this.#presses].filter(([id, p]) => id !== KEYBOARD_PRESS && (e.currentTarget == null || p.button === e.currentTarget));
		const last = here.filter(([, p]) => !p.held).at(-1) ?? here.at(-1);
		return last ? own(last[0]) : null;
	}

	/**
	 * Whether this click does what its button shows now (`shown`). A click with
	 * no press of its own is a keyboard's or a screen reader's (`detail` 0) and
	 * acts on what is shown; from a pointer it is a press this page never saw
	 * begin, and does nothing.
	 */
	take(e: ClickLike, shown: Control): boolean {
		const press = this.#own(e) ?? (e.detail === 0 ? { control: shown, at: this.#now() } : null);
		if (!press || press.control.id !== shown.id) return false;
		if (shown.starts && this.#page?.early(press.at)) return false;
		// A finger down since before the start appeared holds it back until it lifts.
		if (shown.starts && (press.at < this.#startsFrom || this.#fingers().some((p) => p.at <= this.#appearedAt))) return false;
		if (shown.ends && press.at - this.#shiftedAt < DOUBLE_TAP_MS) return false;
		if (shown.hand && press.at - this.#handActedAt < DOUBLE_TAP_MS) return false;
		// A double tap on Start doesn't take the first step's Next with it.
		if (shown.hand || shown.starts) this.#handActedAt = this.#now();
		this.#shiftedAt = this.#now();
		return true;
	}

	/**
	 * A key on a button that shows `control`: a held key's repeats are no
	 * presses, and Space, which clicks on its release, acts on what it was
	 * pressed on.
	 */
	key(e: KeyboardEvent, control: Control): void {
		if (e.key !== 'Enter' && e.key !== ' ') return;
		if (e.repeat) e.preventDefault();
		else if (e.key === ' ') this.#presses.set(KEYBOARD_PRESS, { control, at: this.#now(), button: e.currentTarget, held: true, valid: true, type: null });
	}
}

/** What a click says of itself. Not every browser gives it a `pointerId`. */
type ClickLike = Pick<MouseEvent, 'detail'> & { pointerId?: number; currentTarget?: EventTarget | null };
