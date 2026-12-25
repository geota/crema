/**
 * What a Brew button showed when a press began (X60, #1299; Android
 * `PressShown`): a run can end, or the DE1 wake, between the touch and the
 * release, and the release acts on what the person saw.
 *
 * What the button showed is saved when a press begins and used only by the
 * click that ends that same press, a drag off and back included. A press
 * released off the button, cancelled, or left by the focus leaves nothing
 * behind. A click with no press of its own (a keyboard or an accessibility
 * action) acts on what the button shows at that moment.
 */
export class PressShown<T> {
	#now: () => T;
	#button: Node | null = null;
	/** What the press under way showed when it began; `null` with none. */
	#showed: { value: T } | null = null;

	/** @param now What the button shows now. */
	constructor(now: () => T) {
		this.#now = now;
	}

	/** The button's `onpointerdown`. */
	down = (e: PointerEvent): void => {
		this.#button = e.currentTarget as Node;
		this.#showed = { value: this.#now() };
		// Released off the button, the press is over with no click to end it.
		window.addEventListener('pointerup', this.#up, { capture: true, once: true });
	};

	#up = (e: PointerEvent): void => {
		if (!(e.target instanceof Node && this.#button?.contains(e.target))) this.forget();
	};

	/** The press is over, nothing of it is kept: `onpointercancel`, `onblur`. */
	forget = (): void => {
		this.#showed = null;
		window.removeEventListener('pointerup', this.#up, { capture: true });
	};

	/** What this click acts on; the press is over. */
	take(e: MouseEvent): T {
		// A keyboard or accessibility click (`detail` 0) has no press of its own.
		const showed = e.detail !== 0 && this.#showed ? this.#showed.value : this.#now();
		this.forget();
		return showed;
	}
}
