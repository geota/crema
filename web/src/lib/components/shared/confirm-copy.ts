/**
 * `#lib/components/shared/confirm-copy` — web's side of the confirm words
 * (X44): the core's table (`de1_domain::confirm_text`) gives every title,
 * body and button, so web and Android say the same thing (#602). Here they
 * take the confirm dialog's shape, with the choices and the sentences only
 * web needs.
 */
import type { ConfirmQuestion, ConfirmText } from '#lib/core/crema-core.js';
import { confirmTextJson } from '#lib/wasm/de1_wasm.js';
import type { ConfirmOptions } from './confirm-dialog.svelte';

/** A confirm's words, as the dialog and {@link ConfirmOptions} name them. */
export interface ConfirmWords {
	title: string;
	message: string;
	confirmLabel: string;
}

/** The core's words for `question`. */
export function confirmText(question: ConfirmQuestion): ConfirmWords {
	const { title, body, confirmLabel } = JSON.parse(confirmTextJson(JSON.stringify(question))) as ConfirmText;
	return { title, message: body, confirmLabel };
}

/** "N thing" / "N things", grouped as the core's words are ("1,234 bags"). */
export function plural(n: number, one: string, many = `${one}s`): string {
	return `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;
}

/** Settings › Erase all data (web: the app reset, which reloads the page). */
export function eraseAllText(): ConfirmWords {
	const text = confirmText({ type: 'eraseAll' });
	return { ...text, message: `${text.message} The page will reload.` };
}

/**
 * A shot's date and time as a confirm names it: "Dec 6, 18:33" (the year
 * when it isn't this one), in the History list's own formats (`shotStamp`).
 */
export function shotWhen(at: number | Date, now: Date = new Date()): string {
	const d = at instanceof Date ? at : new Date(at);
	const date = d.toLocaleDateString('en-US', {
		month: 'short',
		day: 'numeric',
		...(d.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' })
	});
	const time = d.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
	return `${date}, ${time}`;
}

/** Delete a shot: named by its profile (or method) and when it was pulled. */
export function deleteShotText(
	shot: { name: string; when: string | null; pinned: boolean },
	remote: boolean
): ConfirmWords {
	return confirmText({
		type: 'deleteShot',
		content: { name: shot.name, pulled: shot.when ?? undefined, pinned: shot.pinned, onVisualizer: remote }
	});
}

/** Delete a bag. */
export function deleteBagText(name: string, remote: boolean): ConfirmWords {
	return confirmText({ type: 'deleteBag', content: { name, onVisualizer: remote } });
}

/** What a roaster delete does with the bags filed under it. */
export type RoasterBags = 'keep' | 'delete';

/**
 * Delete a roaster. With bags, a radio inside the dialog keeps them (with no
 * roaster) or deletes them too; the words follow the choice.
 */
export function deleteRoasterText(name: string, bagCount: number, remote: boolean): ConfirmOptions {
	const text = (deleteBags: boolean) =>
		confirmText({ type: 'deleteRoaster', content: { name, bags: bagCount, deleteBags, onVisualizer: remote } });
	if (bagCount === 0) return text(false);
	const bags = plural(bagCount, 'bag');
	return {
		title: text(false).title,
		choices: [
			{
				id: 'bags',
				kind: 'radio',
				options: [
					{ value: 'keep', label: `Keep the ${bags} (shown as “No roaster”)` },
					{ value: 'delete', label: `Delete the ${bags} too` }
				],
				value: 'keep'
			}
		],
		message: (v) => text(v.bags === 'delete').message,
		confirmLabel: (v) => text(v.bags === 'delete').confirmLabel
	};
}

/** Delete a custom profile; the bags that prefer it lose the link. */
export function deleteProfileText(name: string, preferring: number): ConfirmWords {
	return confirmText({ type: 'deleteProfile', content: { name, bags: preferring } });
}

/** Delete a custom brew method; its recipes stay. */
export function deleteBrewMethodText(name: string, recipeCount: number): ConfirmWords {
	return confirmText({ type: 'deleteBrewMethod', content: { name, recipes: recipeCount } });
}

/** Set the heater's mains voltage or the AC mains frequency. */
export function mainsText(kind: 'voltage' | 'hz', value: number): ConfirmWords {
	return confirmText({ type: kind === 'voltage' ? 'setMainsVoltage' : 'setMainsFrequency', content: value });
}
