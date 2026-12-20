/**
 * A recipe pick's grinder message at the bottom of Brew (#861, X58): what
 * was set, with Undo, or why it wasn't or has to wait. Brew has no Quick
 * Controls while a recipe is selected, so a bag's grind note has no place.
 */
import type { GrinderApplyView } from '#lib/core/crema-core.js';
import { dismissToast, toast } from '#lib/components/shared/toast.svelte.js';

const SHOWN_MS = 8000;

export class RecipeApplyToast {
	#view: GrinderApplyView | null = null;
	#toast: number | null = null;

	/** Show `view` in place of the one before; `null`: nothing is the pick's any more. */
	update(view: GrinderApplyView | null, undo: () => void): void {
		if (view === this.#view) return;
		this.#view = view;
		// On its way with nothing to wait for: its outcome follows at once.
		if (view?.status.type === 'Pending' && view.reason == null) return;
		if (this.#toast !== null) dismissToast(this.#toast);
		this.#toast = null;
		if (view === null || view.message === '') return;
		const kind = view.status.type === 'Failed' ? 'error' : 'info';
		this.#toast = view.canUndo
			? toast.action(view.message, 'Undo', undo, SHOWN_MS, kind)
			: toast[kind](view.message, SHOWN_MS);
	}
}
