/**
 * `#lib/bean/bag-empty-prompt.js` — the bean run-out UX.
 *
 * Fired when a pulled shot debits a bag to empty (`beanStore.debitBean` said so):
 * offer to archive the finished bag (and drop it as the active bag so the next
 * shot doesn't bill an empty one), then — if the bag is still unrated — nudge a
 * rating. Called fire-and-forget from the shot-side effect; never throws.
 *
 * The question is pending until it's answered. Whether it shows now is the
 * core's `bag_prompt_shows` (#620), the rule Android reads too: it waits while
 * a shot, steam, hot water or a flush runs (it would cover the run's Stop),
 * and shows again once the machine is free; a run never drops it. The shell
 * feeds the machine's state through {@link setBagPromptMachine}. A new dialog
 * ignores taps for the core's `PROMPT_ARM_MS`, so a finger still on the screen
 * as a shot ends can't land on Archive.
 */
import {
	confirmDialog,
	dismissConfirm,
	type ConfirmOptions
} from '#lib/components/shared/confirm-dialog.svelte.js';
import type { BagPromptInput, MachineState } from '#lib/core/crema-core.js';
import { bagPromptArmMs, bagPromptShowsJson } from '#lib/wasm/de1_wasm.js';
import { goto } from '$app/navigation';
import { resolve } from '$app/paths';
import { getBeanStore } from './store.svelte';

/** A bag's pending question: which step, and whether a rating follows. */
interface Pending {
	beanId: string;
	name: string;
	step: 'archive' | 'rate';
	/** The bag had no rating when it emptied: ask for one after the archive question. */
	unrated: boolean;
	/** Settles {@link promptBagEmpty}'s promise once both questions are answered. */
	done: () => void;
}

/** The questions waiting, oldest first; the head is the one shown. */
const queue: Pending[] = [];
/** What the machine runs, as the shell last said. */
let machine: Omit<BagPromptInput, 'pending'> = { shotRunning: false };
/** The dialog on screen, `null` when none (hidden, answered, or not yet shown). */
let showing: ConfirmOptions | null = null;

/** The core's answer: does the pending question show now? A failed call waits. */
function shows(): boolean {
	try {
		const input: BagPromptInput = { pending: queue.length > 0, ...machine };
		return JSON.parse(bagPromptShowsJson(JSON.stringify(input))) === true;
	} catch {
		return false;
	}
}

function armMs(): number {
	try {
		return bagPromptArmMs();
	} catch {
		return 600;
	}
}

/** Show or hide the head question as the core says. */
function sync(): void {
	if (!shows()) {
		const open = showing;
		showing = null;
		// Hidden, not answered: it stays pending and shows again later.
		if (open) dismissConfirm(open);
		return;
	}
	const head = queue[0];
	if (!head || showing) return;
	const options: ConfirmOptions =
		head.step === 'archive'
			? {
					title: 'Bag empty',
					message: `That was the last of ${head.name}. Archive this bag?`,
					confirmLabel: 'Archive',
					cancelLabel: 'Keep',
					armMs: armMs()
				}
			: {
					title: 'Rate this bag?',
					message: `You haven't rated ${head.name} yet — how was it?`,
					confirmLabel: 'Rate it',
					cancelLabel: 'Later',
					armMs: armMs()
				};
	showing = options;
	void confirmDialog(options).then((answer) => {
		// Hidden by a run: still pending.
		if (showing !== options) return;
		showing = null;
		answered(head, answer);
		sync();
	});
}

/** Act on `head`'s answer and move it on (to the rating question, or off the queue). */
function answered(head: Pending, answer: boolean): void {
	if (head.step === 'archive') {
		if (answer) {
			const store = getBeanStore();
			store.updateBean(head.beanId, { archivedAt: Date.now() });
			// Drop it as the active bag so the next shot isn't debited against an
			// empty, archived one — the user picks a fresh bag when they open it.
			if (store.activeBeanId === head.beanId) store.setActiveBean(null);
		}
		// Nudge a rating while the bag is fresh in memory, only if still unrated.
		if (head.unrated) {
			head.step = 'rate';
			return;
		}
	} else if (answer) {
		void goto(resolve('beans'));
	}
	queue.shift();
	head.done();
}

/**
 * What the machine runs now (the snapshot's `shotInProgress` and machine
 * state): the shell calls it on every change, and the pending question hides
 * or shows to match.
 */
export function setBagPromptMachine(shotRunning: boolean, machineState: MachineState | null): void {
	machine = { shotRunning, machineState: machineState ?? undefined };
	sync();
}

/**
 * Ask about the emptied bag `beanId`: archive it, then rate it if unrated.
 * Resolves once both are answered.
 */
export function promptBagEmpty(beanId: string): Promise<void> {
	const bean = getBeanStore().getBean(beanId);
	if (!bean) return Promise.resolve();
	return new Promise<void>((done) => {
		queue.push({ beanId, name: bean.name, step: 'archive', unrated: bean.rating === 0, done });
		sync();
	});
}
