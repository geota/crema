/**
 * Give the core an input and run `done` once, when the core has handled it: as
 * the core says so, before the input's output is dispatched, or as the input
 * settles if the core never got to it.
 */
export function handledOnce<T>(
	input: (handled: () => void) => Promise<T>,
	done: () => void
): Promise<T> {
	let waits = true;
	const handled = () => {
		if (!waits) return;
		waits = false;
		done();
	};
	return input(handled).finally(handled);
}
