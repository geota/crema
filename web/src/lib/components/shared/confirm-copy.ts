/**
 * `#lib/components/shared/confirm-copy` — the words of web's confirms (X44),
 * one place per confirm, as the approved copy table gives them. Android
 * carries the same words; the gate (danger, typed word) is the core's.
 *
 * Every title is a question: verb + kind of object + "?". Every body names
 * the object ("X" in curly quotes; a shot also by date and time) and says
 * "This can't be undone." only when that is true. No body repeats a typed
 * word: the field says it.
 */
import type { ConfirmOptions } from './confirm-dialog.svelte';

/** "N thing" / "N things". */
export function plural(n: number, one: string, many = `${one}s`): string {
	return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

const UNDONE = 'This can’t be undone.';

/** Settings › Erase all data (web: the app reset). */
export const ERASE_ALL: ConfirmOptions = {
	title: 'Erase all data on this device?',
	message:
		'Every bag, roaster, shot, recipe and custom profile, bag photos, all preferences, your paired devices, Bluetooth captures, ' +
		'and your Visualizer, Decent and Google Drive sign-ins are deleted from this device. Built-in profiles, ' +
		`backups you saved, and your DE1’s own settings stay. ${UNDONE} The page will reload.`,
	confirmLabel: 'Erase everything'
};

/** Settings › Reset preferences: the library and history stay. */
export const RESET_PREFERENCES: ConfirmOptions = {
	title: 'Reset preferences?',
	message: 'Crema’s settings go back to their defaults. Your bags, profiles and shots are kept.',
	confirmLabel: 'Reset'
};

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
): ConfirmOptions {
	const from = shot.when ? ` from ${shot.when}` : '';
	return {
		title: 'Delete shot?',
		message:
			`“${shot.name}”${from} will be removed from this device${remote ? ' and from Visualizer' : ''}. ` +
			`${shot.pinned ? 'It’s pinned. ' : ''}${UNDONE}`,
		confirmLabel: 'Delete'
	};
}

/** Delete a bag. */
export function deleteBagText(name: string, remote: boolean): ConfirmOptions {
	return {
		title: 'Delete bag?',
		message: `“${name}” will be removed from this device${remote ? ' and from Visualizer' : ''}. ${UNDONE}`,
		confirmLabel: 'Delete'
	};
}

/** What a roaster delete does with the bags filed under it. */
export type RoasterBags = 'keep' | 'delete';

/**
 * Delete a roaster. With bags, a radio inside the dialog keeps them (with no
 * roaster) or deletes them too; the words follow the choice.
 */
export function deleteRoasterText(name: string, bagCount: number, remote: boolean): ConfirmOptions {
	const where = `from this device${remote ? ' and from Visualizer' : ''}`;
	if (bagCount === 0) {
		return {
			title: 'Delete roaster?',
			message: `“${name}” will be removed ${where}. ${UNDONE}`,
			confirmLabel: 'Delete'
		};
	}
	const bags = plural(bagCount, 'bag');
	return {
		title: 'Delete roaster?',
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
		message: (v) =>
			v.bags === 'delete'
				? `“${name}” and its ${bags} will be removed ${where}. ${UNDONE}`
				: `“${name}” will be removed. Its ${bags} stay in your library, with no roaster.`,
		confirmLabel: (v) => (v.bags === 'delete' ? `Delete roaster and ${bags}` : 'Delete')
	};
}

/** Delete a custom profile; the bags that prefer it lose the link. */
export function deleteProfileText(name: string, preferring: number): ConfirmOptions {
	const links =
		preferring === 1
			? ' 1 bag prefers it; that link will be cleared.'
			: preferring > 1
				? ` ${preferring.toLocaleString()} bags prefer it; their links will be cleared.`
				: '';
	return {
		title: 'Delete profile?',
		message: `“${name}” will be removed.${links} ${UNDONE}`,
		confirmLabel: 'Delete'
	};
}

/** Delete a recipe. */
export function deleteRecipeText(name: string): ConfirmOptions {
	return {
		title: 'Delete recipe?',
		message: `“${name}” will be removed. ${UNDONE}`,
		confirmLabel: 'Delete'
	};
}

/** Delete a custom brew method; its recipes stay. */
export function deleteBrewMethodText(name: string, recipeCount: number): ConfirmOptions {
	const recipes =
		recipeCount === 0
			? ''
			: recipeCount === 1
				? ' Your recipe for it stays and still runs.'
				: ` Your ${recipeCount.toLocaleString()} recipes for it stay and still run.`;
	return {
		title: 'Delete brew method?',
		message: `“${name}” leaves the method pickers. Past brews keep the name.${recipes}`,
		confirmLabel: 'Delete'
	};
}

/** Remove (archive) a grinder. */
export function removeGrinderText(name: string): ConfirmOptions {
	return {
		title: 'Remove grinder?',
		message: `“${name}” leaves Devices and the pickers. Shots and bags keep it, and you can restore it from Archived.`,
		confirmLabel: 'Remove'
	};
}

/** Lower the raw-capture limit: the older captures go now. */
export function deleteCapturesText(n: number): ConfirmOptions {
	return {
		title: `Delete ${plural(n, 'raw capture')}?`,
		message:
			`This deletes the raw captures of ${plural(n, 'older shot')} now. ` +
			'They can’t be rebuilt; the shots and their curves stay. Pinned shots keep theirs.',
		confirmLabel: 'Delete captures'
	};
}

/** Start with an empty history after the stored one couldn't open. */
export const START_EMPTY_HISTORY: ConfirmOptions = {
	title: 'Start an empty history?',
	message: 'The old copy and any backups stay where they are.',
	confirmLabel: 'Start empty'
};

/** A maintenance cycle's confirm. */
export type MaintenanceCycle = 'descale' | 'clean' | 'steamrinse';

/** Start a descale, cleaning or steam-rinse cycle. */
export function maintenanceText(cycle: MaintenanceCycle): { title: string; message: string; confirmLabel: string } {
	switch (cycle) {
		case 'descale':
			return {
				title: 'Start the descale cycle?',
				message: 'Have descaling solution in the tank and a container under the group. It takes about 15 minutes.',
				confirmLabel: 'Start'
			};
		case 'clean':
			return {
				title: 'Start the cleaning cycle?',
				message: 'Fit the blind basket with a cleaning tablet. It pumps water through at high pressure.',
				confirmLabel: 'Start'
			};
		case 'steamrinse':
			return {
				title: 'Start a steam rinse?',
				message: 'Clears the steam line. Keep the wand over the drip tray.',
				confirmLabel: 'Start'
			};
	}
}

/** Set the heater's mains voltage or the AC mains frequency. */
export function mainsText(kind: 'voltage' | 'hz', value: number): { title: string; message: string; confirmLabel: string } {
	return kind === 'voltage'
		? {
				title: `Set mains voltage to ${value} V?`,
				message:
					'Wrong voltage on your mains can permanently damage your heater. Check your wall outlet matches before you go on.',
				confirmLabel: `Set ${value} V`
			}
		: {
				title: `Set mains frequency to ${value} Hz?`,
				message:
					'Wrong AC frequency mis-calibrates the volume integrator (no hardware damage, but shot volumes drift up to 5 %). Check your mains frequency.',
				confirmLabel: `Set ${value} Hz`
			};
}

/** Write a sensor calibration ("pressure", "flow", "temperature"). */
export function calibrateText(sensor: string): { title: string; message: string; confirmLabel: string } {
	return {
		title: `Calibrate the ${sensor} sensor?`,
		message: `Calibration changes how the DE1 reads ${sensor} from now on. Enter what the DE1 showed and what your reference measured.`,
		confirmLabel: 'Apply'
	};
}

/** Put a sensor's calibration back to its factory reading. */
export function resetCalibrationText(sensor: string): { title: string; message: string; confirmLabel: string } {
	return {
		title: `Reset the ${sensor} calibration?`,
		message: `The DE1 goes back to its factory reading for ${sensor}.`,
		confirmLabel: 'Reset'
	};
}

/** Set the machine-wide flow multiplier. */
export function setFlowDefaultText(multiplier: string): { title: string; message: string; confirmLabel: string } {
	return {
		title: 'Set the machine default?',
		message: `Profiles without their own value pour at this multiplier (×${multiplier}). Calibrate only against a known reference.`,
		confirmLabel: `Apply ×${multiplier}`
	};
}

/** Put the machine-wide flow multiplier back to its default. */
export function resetFlowDefaultText(): { title: string; message: string; confirmLabel: string } {
	return {
		title: 'Reset the machine default?',
		message: 'Profiles without their own value go back to ×1.00.',
		confirmLabel: 'Reset'
	};
}

/** Flash new DE1 firmware: the field's own words. */
export const FIRMWARE_UPDATE = {
	title: 'Update the DE1 firmware?',
	typedHint: (word: string) => `Type ${word} to start (any case)`,
	confirmLabel: 'Start update'
} as const;
