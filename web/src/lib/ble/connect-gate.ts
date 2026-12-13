const de1Waiters: Array<() => void> = [];
const otherWaiters: Array<() => void> = [];
let busy = false;

function next(): void {
	const start = de1Waiters.shift() ?? otherWaiters.shift();
	busy = start !== undefined;
	start?.();
}

/** Across devices, give the next connect and discovery slot to the DE1 first. */
export async function withConnectGate<T>(isDe1: boolean, connect: () => Promise<T>): Promise<T> {
	await new Promise<void>((resolve) => {
		const waiters = isDe1 ? de1Waiters : otherWaiters;
		waiters.push(resolve);
		if (!busy) {
			busy = true;
			queueMicrotask(next);
		}
	});
	try {
		return await connect();
	} finally {
		next();
	}
}
