/**
 * `#lib/testing/pointers` — a finger as the browser reports it: pointerdown,
 * pointerup, then its click, each naming its pointer, so a test can hold one
 * and tap with another. NOT a test file; not used by the app.
 */
export function finger(pointerId = 1) {
	const init = { bubbles: true, pointerId, pointerType: 'touch', isPrimary: pointerId === 1 };
	const send = (type: string, on: Element) => on.dispatchEvent(new PointerEvent(type, { ...init, detail: type === 'click' ? 1 : 0 }));
	const down = (on: Element) => send('pointerdown', on);
	/** The release on `on`, with the click it ends in. */
	const up = (on: Element) => {
		send('pointerup', on);
		send('click', on);
	};
	return {
		down,
		up,
		/** Lifted where it makes no click. */
		lift: () => send('pointerup', document.body),
		tap: (on: Element) => {
			down(on);
			up(on);
		}
	};
}
