/**
 * `#lib/history-db/read-in-time.js` — a time limit for a read of the private
 * file system, which can hang for good (#1343). Only for reads: one that
 * answers after its limit is dropped, and has changed nothing.
 */

/** How long one read may take. */
export const READ_MS = 5_000;

/** A read that took longer than {@link READ_MS}: nothing is known from it. */
export class ReadTimedOut extends Error {
	override name = 'ReadTimedOut';
	constructor() { super('The private file system did not answer'); }
}

/** `read`'s answer; rejects with {@link ReadTimedOut} when it takes too long. */
export function readInTime<T>(read: () => Promise<T>): Promise<T> {
	return new Promise((resolve, reject) => {
		const timer = setTimeout(() => reject(new ReadTimedOut()), READ_MS);
		read().then(resolve, reject).finally(() => clearTimeout(timer));
	});
}
