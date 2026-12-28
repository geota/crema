/**
 * What a press on Brew's buttons may do (`planning/specs/recipe-brew-page.md`
 * §4). A gesture belongs to what its button showed when it began: if that
 * changed before the release, it does nothing.
 *
 * Where the big button becomes one that can start the machine (Next, then
 * Start), only a new press counts that begins {@link START_HOLD_MS} after the
 * last press ended and the new button appeared. A second tap of a double tap
 * on Next is a real tap on the next step's Start: only its time gives it away.
 * Stop never waits.
 *
 * One guard for the page, not one per button: swapping the button, or the
 * recipe's for Coffee, can't reset it.
 */

/** How long after it appears a start takes no press, ms: as the mode chips' own hold (`MODE_START_HOLD_MS`). */
export const START_HOLD_MS = 1000;
/** A second tap this soon after one on a hand step is the same double tap, ms: the platforms' own. */
export const DOUBLE_TAP_MS = 300;

/** What a button shows: `id` is its whole identity (action, recipe, run and step). */
export interface Control {
	id: string;
	/** It can start the machine. */
	starts: boolean;
	/** It moves a recipe's hand steps on: Next, Skip, Back. */
	hand: boolean;
}

interface Press {
	control: Control;
	at: number;
	button: Node | null;
	/** A key's, whose click has `detail` 0. */
	key: boolean;
}

export class PressGuard {
	/** The press under way, or released and not clicked yet. */
	#press: Press | null = null;
	/** A pointer or key is down. */
	#held = false;
	/** The big button now. */
	#main: string | null = null;
	/** When a start took the big button's place, and from when it takes presses. */
	#appearedAt = -Infinity;
	#startsFrom = -Infinity;
	#handActedAt = -Infinity;
	readonly #now: () => number;

	constructor(now: () => number = () => performance.now()) {
		this.#now = now;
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

	/** A press begins on a button that shows `control`. */
	down(control: Control, button: EventTarget | null = null, key = false): void {
		this.#press = { control, at: this.#now(), button: button instanceof Node ? button : null, key };
		if (this.#held) return;
		this.#held = true;
		window.addEventListener('pointerup', this.#up, { capture: true });
		window.addEventListener('pointercancel', this.cancel, { capture: true });
	}

	/** The gesture is over: a start that appeared under it counts from here. */
	#end(): void {
		window.removeEventListener('pointerup', this.#up, { capture: true });
		window.removeEventListener('pointercancel', this.cancel, { capture: true });
		if (!this.#held) return;
		this.#held = false;
		// Only a press from before it: an early tap on the start itself doesn't put it off again.
		if (this.#press && this.#press.at <= this.#appearedAt) this.#startsFrom = this.#now() + START_HOLD_MS;
	}

	#up = (e: PointerEvent): void => {
		this.#end();
		// Released off its button, it has no click.
		const button = this.#press?.button;
		if (button && !(e.target instanceof Node && button.contains(e.target))) this.#press = null;
	};

	/** The press is over with no click: cancelled, or dragged off. */
	cancel = (): void => {
		this.#end();
		this.#press = null;
	};

	/** The focus left a button: its press is over. The button pressed next has begun its own by then. */
	blur = (e: FocusEvent): void => {
		if (this.#press?.button === e.currentTarget) this.cancel();
	};

	/**
	 * Whether this click does what its button shows now (`shown`). A click with
	 * no press of its own is a keyboard's or a screen reader's (`detail` 0) and
	 * acts on what is shown; from a pointer it is a press this page never saw
	 * begin, and does nothing.
	 */
	take(e: Pick<MouseEvent, 'detail'>, shown: Control): boolean {
		this.#end();
		const own = this.#press?.key === (e.detail === 0) ? this.#press : null;
		const press = own ?? (e.detail === 0 ? { control: shown, at: this.#now() } : null);
		this.#press = null;
		if (!press || press.control.id !== shown.id) return false;
		if (shown.starts && press.at < this.#startsFrom) return false;
		if (shown.hand) {
			if (press.at - this.#handActedAt < DOUBLE_TAP_MS) return false;
			this.#handActedAt = this.#now();
		}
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
		else if (e.key === ' ') this.down(control, e.currentTarget, true);
	}
}
