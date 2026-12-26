/**
 * `#lib/beans/unsaved-guard.js` — ask before an editor with unsaved changes
 * is left (save-boundaries review F2): the bag and roaster editors keep a
 * draft until Save, so leaving any other way (Back, a tab, a link) would drop
 * it silently.
 *
 * A navigation inside the app is held and the user asked "Discard unsaved
 * changes?"; Discard then repeats it. Closing or reloading the tab gets the
 * browser's own prompt. The editor's own Save, Cancel and Delete leave
 * through {@link UnsavedGuard.release} first, so they are never asked twice.
 */

import { onDestroy } from 'svelte';
import { beforeNavigate, goto } from '$app/navigation';
import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
import type { DiscardChangesText } from '#lib/core/crema-core.js';
import { discardChangesTextJson } from '#lib/wasm/de1_wasm.js';

export { sameRecord } from '#lib/utils/same-record.js';

/** Ask before dropping a draft, reading the words from the core only when needed. */
export function confirmDiscardChanges(): Promise<boolean> {
	const { title, body, confirmLabel, cancelLabel } = JSON.parse(discardChangesTextJson('null')) as DiscardChangesText;
	return confirmAction({ type: 'discardChanges' }, { title, message: body, confirmLabel, cancelLabel });
}

export interface UnsavedGuard {
	/** The editor is leaving on purpose (Save, a confirmed Cancel, Delete). */
	release(): void;
}

const guarded = new Set<() => boolean>();

/** Whether an open editor holds changes that leaving would drop. */
export function hasUnsavedEdits(): boolean {
	return [...guarded].some((dirty) => dirty());
}

/**
 * Guard the editor being initialised (call from its `<script>`): `isDirty`
 * says whether there is anything to lose; `onDiscard` runs when the user
 * discards by leaving.
 */
export function guardUnsavedChanges(isDirty: () => boolean, onDiscard?: () => void): UnsavedGuard {
	let released = false;
	const dirty = () => !released && isDirty();
	guarded.add(dirty);
	onDestroy(() => guarded.delete(dirty));
	beforeNavigate((nav) => {
		if (!dirty()) return;
		nav.cancel();
		// The document unloads: cancelling it is what shows the browser's prompt.
		if (nav.willUnload) return;
		void (async () => {
			if (!(await confirmDiscardChanges())) return;
			released = true;
			onDiscard?.();
			if (nav.type === 'popstate') history.go(nav.delta);
			else if (nav.to) void goto(nav.to.url);
		})();
	});
	return {
		release: () => {
			released = true;
		}
	};
}

