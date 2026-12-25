/**
 * `#lib/components/shared/confirm-dialog` — a promise-based in-app replacement
 * for native `confirm()` / `prompt()` (FD4).
 *
 * `await confirmDialog({ title, message })` resolves `true` / `false`;
 * `await promptDialog({ title, message })` resolves the typed string or `null`.
 * A single {@link ConfirmDialog} host (mounted once in the root layout) renders
 * the active request as a real in-app modal (scrim + `role="dialog"` +
 * `aria-modal` + Escape / scrim cancel) drawn by the shared `ConfirmPanel`.
 *
 * Every confirm has the same anatomy (X44): a question title in the serif
 * face, a body that names the object, any choices inside the one dialog, a
 * typed word once (in the field), then dismiss and the action. The action is
 * red only when the core marks it dangerous.
 *
 * `await choiceDialog({ title, message, primaryLabel, secondaryLabel })` is the
 * three-way sibling: `'primary'` / `'secondary'` for the two buttons, `null`
 * when dismissed (Escape / scrim) — for a question where "neither" must stay
 * distinct from the second answer (e.g. the catalogue clash prompt: Keep mine
 * / Use catalogue / dismiss = apply nothing). It is not for a step before a
 * confirm: those choices go inside the confirm as {@link ConfirmChoice}s.
 *
 * One dialog at a time (modal). If a second is requested while one is open the
 * first resolves as cancelled, so its awaiter never hangs. The host traps Tab
 * inside the panel, focuses the panel (or the input) on open, never the
 * action, and restores focus to the opener on close.
 *
 * `await confirmAction(action, { title, message })` is the confirm adapter
 * (#602): the core's table (`confirm_gate`) gives the action's gate (a plain
 * yes, a destructive one, or a typed word), so no call site picks its own
 * (#680). {@link confirmActionWith} is the same with choices inside the
 * dialog, resolving their values. {@link confirmDialog} is a plain question:
 * its options have no way to make it destructive or typed. A hand-rolled gate
 * (the calibration form, the firmware flow, the mains modal) reads
 * {@link gateFor} and matches with {@link typedMatches}.
 * `scripts/check-confirm-gates.sh` backs the types up.
 */
import type { ConfirmAction, ConfirmGate } from '#lib/core/crema-core.js';
import { confirmGateJson } from '#lib/wasm/de1_wasm.js';

/** One option of a {@link ConfirmChoice}. */
export interface ConfirmChoiceOption {
	value: string;
	label: string;
	disabled?: boolean;
}

/**
 * A choice inside a confirm (X44): which age, back up first or not, keep or
 * delete the bags. The dialog never has a second step.
 */
export interface ConfirmChoice {
	/** The key its value resolves under. */
	id: string;
	/** A heading above the controls ("Shots older than", "Back up first"). */
	label?: string;
	/**
	 * `radio`: one option per line. `chips`: a wrapping row, never cut off.
	 * `check`: one checkbox, its `options[0].label` the text; the value is
	 * `'true'` or `'false'`.
	 */
	kind: 'radio' | 'chips' | 'check';
	options: readonly ConfirmChoiceOption[];
	/** The starting value. */
	value: string;
}

/** The values of a confirm's choices, by {@link ConfirmChoice.id}. */
export type ChoiceValues = Readonly<Record<string, string>>;

/** Words that may follow the dialog's choices. */
export type ChoiceText = string | ((values: ChoiceValues) => string);

/** The text `t` gives for `values`. */
export function choiceText(t: ChoiceText, values: ChoiceValues): string {
	return typeof t === 'function' ? t(values) : t;
}

/** Shared options for a confirm or prompt dialog. */
export interface ConfirmOptions {
	/** The question, in the serif face: verb + kind of object + "?" (X44). */
	title: string;
	/** The body text: names the object. Never repeats a typed word. */
	message: ChoiceText;
	/** Confirm-button label (default `"Confirm"`, or `"OK"` for a prompt). */
	confirmLabel?: ChoiceText;
	/** Dismiss-button label (default `"Cancel"`; `"Keep editing"` over an editor). */
	cancelLabel?: string;
	/** Choices inside the dialog, above the typed field. */
	choices?: readonly ConfirmChoice[];
	/** False for these values keeps the action disabled. */
	armed?: (values: ChoiceValues) => boolean;
	/**
	 * Ignore every answer (buttons, Escape, the scrim) for this long after the
	 * dialog opens, ms: a finger still on the screen as it appears must not
	 * answer it (the empty-bag prompt after a shot, #620).
	 */
	armMs?: number;
}

/** What the host renders: the words, plus the gate the core gave. */
export interface DialogOptions extends ConfirmOptions {
	/** Render the confirm button as destructive (`st-btn-danger`). */
	danger?: boolean;
	/**
	 * Type-to-confirm (GitHub delete-repo pattern): the confirm button stays
	 * disabled until the user types this word. Only from the core's gate.
	 */
	requireTyped?: string;
	/** Match {@link requireTyped} in any case. */
	typedIgnoreCase?: boolean;
	/** The core's gate these came from, for the panel's field. */
	gate?: ConfirmGate;
}

/** The core's gate for `action` (#602): its level, danger and typed-word rule. */
export function gateFor(action: ConfirmAction): ConfirmGate {
	return JSON.parse(confirmGateJson(JSON.stringify(action))) as ConfirmGate;
}

/** The word `gate` asks the user to type, or `null`. */
export function typedWord(gate: ConfirmGate): string | null {
	return gate.level.type === 'typed' ? gate.level.content : null;
}

/** Whether `typed` passes `gate`'s word: trimmed, in any case where the gate allows. */
export function typedMatches(gate: ConfirmGate, typed: string): boolean {
	const word = typedWord(gate);
	if (word == null) return true;
	const got = typed.trim();
	return gate.ignoreCase ? got.toLowerCase() === word.toLowerCase() : got === word;
}

/**
 * The words in `options` and nothing else: a plain question can't turn
 * destructive or typed by passing extra fields (structural typing lets a
 * variable carry them past the type).
 */
function wordsOnly(options: ConfirmOptions): ConfirmOptions {
	const { title, message, confirmLabel, cancelLabel, armMs, choices, armed } = options;
	return { title, message, confirmLabel, cancelLabel, armMs, choices, armed };
}

/** The starting values of `choices`. */
export function initialValues(choices: readonly ConfirmChoice[] | undefined): ChoiceValues {
	return Object.fromEntries((choices ?? []).map((c) => [c.id, c.value]));
}

/** The dialog options for `action`: the words, at the gate the core gives it. */
export function gatedOptions(action: ConfirmAction, options: ConfirmOptions): DialogOptions {
	const gate = gateFor(action);
	const word = typedWord(gate);
	return {
		...wordsOnly(options),
		danger: gate.danger,
		...(word == null ? {} : { requireTyped: word, typedIgnoreCase: gate.ignoreCase, gate })
	};
}

/**
 * Ask before `action` runs, at the gate the core's table gives it (#602).
 * Resolves `true` on confirm. A `none` or `undo` action doesn't open a
 * dialog: the caller runs it (and offers Undo) without asking.
 */
export function confirmAction(action: ConfirmAction, options: ConfirmOptions): Promise<boolean> {
	return openConfirm(gatedOptions(action, options), options, yes);
}

/**
 * {@link confirmAction} with choices inside the dialog: resolves their values
 * on confirm, `null` on dismiss.
 */
export function confirmActionWith(action: ConfirmAction, options: ConfirmOptions): Promise<ChoiceValues | null> {
	return openConfirm(gatedOptions(action, options), options, values);
}

/** Prompt-only extras. */
export interface PromptOptions extends ConfirmOptions {
	/** Input placeholder. */
	placeholder?: string;
	/** Pre-filled input value. */
	initialValue?: string;
}

/** A two-answer dialog where dismissing is a third, separate outcome. */
export interface ChoiceOptions {
	/** The question, in the serif face. */
	title: string;
	/** The body text. */
	message: string;
	/** The default / safe answer — the filled button, focused on open. */
	primaryLabel: string;
	/** The other answer — the outlined button. */
	secondaryLabel: string;
}

/** Which {@link choiceDialog} button was pressed. */
export type DialogChoice = 'primary' | 'secondary';

/** The currently-open dialog, or `null`. Read by {@link ConfirmDialog}. */
export interface ActiveDialog {
	readonly kind: 'confirm' | 'prompt' | 'choice';
	/** For a choice: `confirmLabel` = primary, `cancelLabel` = secondary. */
	readonly options: DialogOptions & Partial<PromptOptions>;
	/** The options the caller passed, for {@link dismissConfirm}. */
	readonly source?: object;
	readonly resolve: (value: DialogAnswer) => void;
}

/**
 * What the host answers: a confirm's choice values (or `true`) on confirm,
 * a prompt's text, a choice's button, or `false` / `null` on dismiss.
 */
export type DialogAnswer = boolean | string | null | ChoiceValues;

// Raw: only ever replaced, and `dismissConfirm` matches its `options` by identity.
let active = $state.raw<ActiveDialog | null>(null);

/** The live active-dialog handle — call from a reactive context to track it. */
export function getActiveDialog(): ActiveDialog | null {
	return active;
}

/** Cancel any open dialog so a replacement never strands the prior awaiter. */
function preempt(): void {
	const prior = active;
	if (prior) {
		active = null;
		prior.resolve(prior.kind === 'confirm' ? false : null);
	}
}

/**
 * Show a confirm dialog. Resolves `true` if the user confirms, `false` on
 * cancel / Escape / scrim click. The async sibling of native `confirm()`.
 */
export function confirmDialog(options: ConfirmOptions): Promise<boolean> {
	return openConfirm(wordsOnly(options), options, yes);
}

/** A confirm's answer as a yes or no. */
const yes = (v: ChoiceValues | null): boolean => v != null;
/** A confirm's answer as its choice values, `null` on dismiss. */
const values = (v: ChoiceValues | null): ChoiceValues | null => v;

/**
 * Open a confirm. The answer is mapped as it resolves, not in a `.then`, so
 * an awaiter wakes as soon as it did before choices existed.
 */
function openConfirm<T>(options: DialogOptions, source: ConfirmOptions, as: (v: ChoiceValues | null) => T): Promise<T> {
	preempt();
	return new Promise<T>((resolve) => {
		const answer = (v: DialogAnswer) => {
			if (v === true) resolve(as(initialValues(options.choices)));
			else if (v != null && typeof v === 'object') resolve(as(v));
			else resolve(as(null));
		};
		active = { kind: 'confirm', options, source, resolve: answer };
	});
}

/**
 * Close the confirm dialog opened with `options` (the caller's, or the
 * active dialog's), as a cancel. A no-op once it has closed or another
 * dialog has replaced it.
 */
export function dismissConfirm(options: ConfirmOptions): void {
	if (active != null && (active.options === options || active.source === options)) preempt();
}

/**
 * Show a prompt dialog. Resolves the trimmed-by-the-caller typed string, or
 * `null` on cancel. The async sibling of native `prompt()`.
 */
export function promptDialog(options: PromptOptions): Promise<string | null> {
	preempt();
	return new Promise<string | null>((resolve) => {
		active = {
			kind: 'prompt',
			options,
			resolve: (v) => resolve(typeof v === 'string' ? v : null)
		};
	});
}

/**
 * Show a two-answer dialog. Resolves `'primary'` / `'secondary'` for the
 * buttons, or `null` when dismissed (Escape / scrim click).
 */
export function choiceDialog(options: ChoiceOptions): Promise<DialogChoice | null> {
	preempt();
	return new Promise<DialogChoice | null>((resolve) => {
		active = {
			kind: 'choice',
			options: {
				title: options.title,
				message: options.message,
				confirmLabel: options.primaryLabel,
				cancelLabel: options.secondaryLabel
			},
			resolve: (v) => resolve(v === 'primary' || v === 'secondary' ? v : null)
		};
	});
}

/** Resolve + close the active dialog. Called by {@link ConfirmDialog}. */
export function resolveActive(value: DialogAnswer): void {
	const a = active;
	active = null;
	a?.resolve(value);
}
