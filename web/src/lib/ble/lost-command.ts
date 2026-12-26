import { lostCommandText } from '#lib/wasm/de1_wasm.js';
import { GattTimeoutError, LinkEndedError } from './transport';

/** Hears how each write of one command went. */
export interface WriteOutcomes {
	sent(): void;
	/** It failed with `error`. Not called for one held back on purpose. */
	failed(error: unknown): void;
}

/**
 * The one result of a command a person asked for (`what`: "the tare"), whatever
 * number of writes it takes. The core has the words, for a lost one
 * (`lost_command.rs`).
 */
export class LostCommand implements WriteOutcomes {
	#sent = 0;
	#unsent = 0;
	#unsure = 0;
	#linkLost = false;

	constructor(
		private readonly what: string,
		private readonly device: string,
		private readonly tell: (text: string) => void
	) {}

	/** Whether a write failed with its link. */
	get linkLost(): boolean {
		return this.#linkLost;
	}

	sent(): void {
		this.#sent++;
	}

	failed(error: unknown): void {
		const ended = error instanceof LinkEndedError;
		// A write that times out takes its link down.
		this.#linkLost ||= ended || error instanceof GattTimeoutError;
		if (ended && !error.mayHaveArrived) this.#unsent++;
		else this.#unsure++;
	}

	/** All its writes are over: say so if one of them failed. */
	settle(stop = false): void {
		const text = lostCommandText(this.device, this.what, this.#sent, this.#unsent, this.#unsure, this.#linkLost, stop);
		if (text !== undefined) this.tell(text);
	}
}
