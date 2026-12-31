/**
 * `button-actions` — the shell's half of the scale-button map
 * (`scale-buttons.md`, #672): the picker's actions and copy, the button
 * names, reading and editing `CommonSettings.scaleButtons`, and the activity
 * log line. The core owns the dispatch and the defaults' meaning; this file
 * only mirrors the defaults so the settings rows can show them.
 *
 * Pure (no runes) so the event-log fold in `ui-state` can use it.
 */

import { buttonActionsForJson, scale_button_same_as_above } from '#lib/wasm/de1_wasm.js';
import {
	ButtonAction,
	ButtonContext,
	ButtonKind,
	ScaleRole,
	type ButtonLayout,
	type ButtonMapEntry,
	type ButtonOutcome
} from '#lib/core/crema-core.js';

/** One picker row. */
export interface ButtonActionOption {
	readonly action: ButtonAction;
	readonly label: string;
	/** A short line under the label, where the action needs one. */
	readonly hint?: string;
}

/**
 * The picker, in owner decision 2's order: the useful actions, then (after
 * {@link BUTTON_ACTION_DIVIDER}) the scale timer, wake / sleep and nothing.
 */
export const BUTTON_ACTION_OPTIONS: readonly ButtonActionOption[] = [
	{ action: ButtonAction.Tare, label: 'Tare' },
	{
		action: ButtonAction.StartStopShot,
		label: 'Start / stop shot',
		hint: 'Starts only when the DE1 is awake and idle.'
	},
	{
		action: ButtonAction.StopRunning,
		label: 'Stop what’s running',
		hint: 'Shot, steam, hot water or flush. Never starts anything.'
	},
	{ action: ButtonAction.NextStep, label: 'Next step', hint: 'During a recipe only.' },
	{
		action: ButtonAction.ScaleTimer,
		label: 'Scale timer start / stop',
		hint: 'The scale’s own timer, as de1app does.'
	},
	{ action: ButtonAction.WakeSleep, label: 'Wake / sleep DE1' },
	{ action: ButtonAction.Nothing, label: 'Nothing' }
];

/** The divider sits before this index of {@link BUTTON_ACTION_OPTIONS}. */
export const BUTTON_ACTION_DIVIDER = 4;

/** The picker's rows for `role`'s buttons: the core's `button_actions_for`
 *  (the dose scale never gets the shot's start or stop, Next step or the
 *  shot timer, #664). */
export function buttonActionOptions(role: ScaleRole): readonly ButtonActionOption[] {
	if (role === ScaleRole.Cup) return BUTTON_ACTION_OPTIONS;
	const offered = JSON.parse(buttonActionsForJson(JSON.stringify({ role }))) as ButtonAction[];
	return BUTTON_ACTION_OPTIONS.filter((o) => offered.includes(o.action));
}

/** The picker label of `action`. */
export function buttonActionLabel(action: ButtonAction): string {
	return BUTTON_ACTION_OPTIONS.find((o) => o.action === action)?.label ?? String(action);
}

/** The "During a recipe" row's "Same as above" choice (no `manual` entry):
 *  the core's wording, shared with Android, also the control's value. */
export function sameAsAbove(): string {
	return scale_button_same_as_above();
}

/** A button's name: Circle / Square on a Skale II, O / [] on a Decent Scale. */
export function buttonName(kind: ButtonKind | undefined, button: number): string {
	if (kind === ButtonKind.OSquare) return button === 1 ? 'O' : '[]';
	return button === 1 ? 'Circle' : 'Square';
}

/** The default with no entry: circle / O = Tare, the rest Nothing (the core's rule). */
export function defaultButtonAction(button: number, long: boolean): ButtonAction {
	return button === 1 && !long ? ButtonAction.Tare : ButtonAction.Nothing;
}

/** The two buttons every layout has. */
export const BUTTONS: readonly number[] = [1, 2];

/** Which entry a settings row edits. */
export interface ButtonSlot {
	readonly model: string;
	/** Whose button; the brew scale's when left out. */
	readonly role?: ScaleRole;
	readonly button: number;
	readonly long: boolean;
	readonly context: ButtonContext;
}

function matches(e: ButtonMapEntry, slot: ButtonSlot): boolean {
	return (
		e.model === slot.model &&
		(e.role ?? ScaleRole.Cup) === (slot.role ?? ScaleRole.Cup) &&
		e.button === slot.button &&
		(e.long ?? false) === slot.long &&
		(e.context ?? ButtonContext.Any) === slot.context
	);
}

/** The stored action of `slot`, or `undefined` (the last duplicate wins, as in the core). */
export function storedButtonAction(
	entries: readonly ButtonMapEntry[],
	slot: ButtonSlot
): ButtonAction | undefined {
	for (let i = entries.length - 1; i >= 0; i--) {
		if (matches(entries[i], slot)) return entries[i].action;
	}
	return undefined;
}

/** What the "any time" row shows: its entry, else the default. */
export function effectiveButtonAction(entries: readonly ButtonMapEntry[], slot: ButtonSlot): ButtonAction {
	return storedButtonAction(entries, slot) ?? defaultButtonAction(slot.button, slot.long);
}

/**
 * `entries` with `slot` set to `action` (appended last, the core's
 * most-recent-wins order), or removed when `action` is `null` ("Same as
 * above" on a recipe row). Other models' entries are untouched.
 */
export function withButtonAction(
	entries: readonly ButtonMapEntry[],
	slot: ButtonSlot,
	action: ButtonAction | null
): ButtonMapEntry[] {
	const rest = entries.filter((e) => !matches(e, slot));
	if (action === null) return rest;
	const entry: ButtonMapEntry = {
		model: slot.model,
		role: slot.role ?? ScaleRole.Cup,
		button: slot.button,
		action
	};
	if (slot.long) entry.long = true;
	if (slot.context !== ButtonContext.Any) entry.context = slot.context;
	return [...rest, entry];
}

/** "Reset to defaults": `entries` without any of `model`'s in `role`. */
export function withoutModel(entries: readonly ButtonMapEntry[], model: string, role: ScaleRole = ScaleRole.Cup): ButtonMapEntry[] {
	return entries.filter((e) => e.model !== model || (e.role ?? ScaleRole.Cup) !== role);
}

/** The long-press rows show only on a layout that tells long presses apart. */
export function showsLongPress(layout: ButtonLayout | null | undefined): boolean {
	return layout?.long_press === true;
}

/** The outcome in a word or two, for the activity log. */
export function outcomeLogText(outcome: ButtonOutcome): string {
	switch (outcome.kind) {
		case 'Done':
			return 'done';
		case 'Refused':
			return `refused (${outcome.details.reason.kind})`;
		case 'Unmapped':
			return 'not set up';
	}
}

/**
 * The activity-log line for a press: the button, the action and the
 * outcome, plus the pill's sentence when there is one. Starts with "Scale"
 * so the Devices activity panel keeps it.
 */
export function buttonActionLogLine(p: {
	button: number;
	long: boolean;
	action: ButtonAction;
	outcome: ButtonOutcome;
	message?: string | null;
}): string {
	const press = `${p.button}${p.long ? ' (long)' : ''}`;
	const said = p.message ? `: ${p.message}` : '';
	return `Scale button ${press} → ${buttonActionLabel(p.action)}, ${outcomeLogText(p.outcome)}${said}`;
}
