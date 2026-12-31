<script lang="ts">
	/**
	 * `ScaleButtonsSection` — Devices › Scale › "Scale buttons"
	 * (`scale-buttons.md` § Settings UI; the ScaleButtons and PhoneScaleButtons
	 * boards). What each of the scale's own buttons does in Crema, saved per
	 * scale model in `Settings.scaleButtons` (shared, backed up, handed to the
	 * core, which dispatches the presses).
	 *
	 * The caller shows it only when the scale's capabilities carry `buttons`,
	 * never by model name. Per button: the action, a "During a recipe"
	 * override (default "Same as above" = no `manual` entry) and, on a layout
	 * that tells them apart, a long-press action. A press lights the pressed
	 * button's row (press-to-find). Below: "Show what a press did" and Reset
	 * to defaults (this model's entries go). The dose scale's (`role`) offer
	 * only what the core lets them do, with no recipe override or feedback
	 * switch: the core maps a dose press with no context. Wide screens use selects; the
	 * phone a list whose rows open a bottom-sheet picker.
	 */
	import {
		ButtonAction,
		ButtonContext,
		ScaleRole,
		type ButtonLayout,
		type ButtonMapEntry
	} from '#lib/core/crema-core.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import {
		BUTTON_ACTION_DIVIDER,
		BUTTONS,
		buttonActionOptions,
		sameAsAbove,
		buttonActionLabel,
		buttonName,
		effectiveButtonAction,
		showsLongPress,
		storedButtonAction,
		withButtonAction,
		withoutModel,
		type ButtonSlot
	} from '#lib/scale/button-actions.js';
	import { getScaleButtonFeedback } from '#lib/scale/button-feedback.svelte.js';
	import StToggle from '#lib/components/settings/StToggle.svelte';
	import PhoneOptionSheet, { type PhoneOption } from '#lib/shell/PhoneOptionSheet.svelte';

	/** "Same as above": the core's wording, also the recipe control's value. */
	const sameAs = sameAsAbove();

	let {
		layout,
		model,
		role = ScaleRole.Cup,
		phone = false
	}: {
		/** The connected scale's `capabilities.buttons`. */
		layout: ButtonLayout;
		/** The connected scale's model (`Scale::label()`), the map's key. */
		model: string;
		/** Whose buttons these are. */
		role?: ScaleRole;
		/** The phone list with a bottom-sheet picker. */
		phone?: boolean;
	} = $props();

	const settings = getSettingsStore();
	const feedback = getScaleButtonFeedback();

	const entries = $derived<readonly ButtonMapEntry[]>(settings.current.scaleButtons ?? []);
	const longPress = $derived(showsLongPress(layout));
	const showPill = $derived(settings.current.showButtonFeedback !== false);
	const cup = $derived(role === ScaleRole.Cup);
	const options = $derived(buttonActionOptions(role));
	const hasEntries = $derived(entries.some((e) => e.model === model && (e.role ?? ScaleRole.Cup) === role));
	/** The button just pressed on this scale. */
	const found = $derived(feedback.foundOn === role ? feedback.found : null);

	/** One editable row: which entry it writes and how it reads. */
	interface Row {
		readonly key: string;
		readonly slot: ButtonSlot;
		/** The phone list's label and the select's accessible name. */
		readonly label: string;
		readonly ariaLabel: string;
		/** The recipe row offers "Same as above". */
		readonly recipe: boolean;
	}

	/** The rows of one button: the press, its long press (if told apart) and the recipe override. */
	function rowsFor(button: number): Row[] {
		const name = buttonName(layout.kind, button);
		const slot = (long: boolean, context: ButtonContext): ButtonSlot => ({ model, role, button, long, context });
		const rows: Row[] = [
			{
				key: `${button}-press`,
				slot: slot(false, ButtonContext.Any),
				label: 'Press',
				ariaLabel: `${name} does`,
				recipe: false
			}
		];
		if (longPress) {
			rows.push({
				key: `${button}-long`,
				slot: slot(true, ButtonContext.Any),
				label: 'Long press',
				ariaLabel: `${name}, long press, does`,
				recipe: false
			});
		}
		if (cup) {
			rows.push({
				key: `${button}-recipe`,
				slot: slot(false, ButtonContext.Manual),
				label: 'During a recipe',
				ariaLabel: `${name}, during a recipe, does`,
				recipe: true
			});
		}
		return rows;
	}

	/** What a row's control shows: an action, or "Same as above". */
	function valueOf(row: Row): string {
		if (row.recipe) return storedButtonAction(entries, row.slot) ?? sameAs;
		return effectiveButtonAction(entries, row.slot);
	}

	function labelOf(row: Row): string {
		const v = valueOf(row);
		return v === sameAs ? sameAs : buttonActionLabel(v as ButtonAction);
	}

	function pick(row: Row, value: string): void {
		const action = value === sameAs ? null : (value as ButtonAction);
		settings.set('scaleButtons', withButtonAction(entries, row.slot, action));
	}

	function resetToDefaults(): void {
		settings.set('scaleButtons', withoutModel(entries, model, role));
	}

	/** Why each button starts where it does (the board's hints). */
	function buttonHint(button: number): string {
		if (!cup) return button === 1 ? 'Starts as Tare: it tares the dose scale.' : 'Starts as Nothing.';
		return button === 1
			? 'de1app and decaid use it to tare.'
			: 'Starts as Nothing: starting shots from the scale is opt-in.';
	}

	/** The selected action's own line, else the button's. */
	function rowHint(row: Row, button: number): string {
		const v = valueOf(row);
		return options.find((o) => o.action === v)?.hint ?? buttonHint(button);
	}

	// ── Phone picker ─────────────────────────────────────────────────────
	// The row stays set after the sheet closes: the sheet closes before it
	// reports the pick.
	let sheetRow = $state<Row | null>(null);
	let sheetOpen = $state(false);
	const sheetOptions = $derived<PhoneOption[]>([
		...(sheetRow?.recipe ? [{ id: sameAs, label: sameAs }] : []),
		...options.map((o) => ({ id: o.action, label: o.label, title: o.hint }))
	]);
	const sheetTitle = $derived(
		sheetRow ? `${buttonName(layout.kind, sheetRow.slot.button)} button · ${sheetRow.label.toLowerCase()}` : ''
	);
</script>

{#snippet actionOptions(recipe: boolean)}
	{#if recipe}
		<option value={sameAs}>{sameAs}</option>
	{/if}
	{#each options as o, i (o.action)}
		{#if cup && i === BUTTON_ACTION_DIVIDER}
			<option disabled value="">──────────</option>
		{/if}
		<option value={o.action}>{o.label}</option>
	{/each}
{/snippet}

{#snippet glyph(button: number)}
	<span class={['sbs-glyph', button === 1 ? 'is-circle' : 'is-square']} aria-hidden="true"><span></span></span>
{/snippet}

<section class={['sbs', { 'is-phone': phone }]} id="scale-buttons" aria-labelledby="sbs-head">
	<div class="sbs-head">
		<h2 id="sbs-head" class={phone ? 't-eyebrow sbs-phead' : 'sbs-title'}>Scale buttons</h2>
		<p class="sbs-sub">
			{#if cup}
				What the buttons on this {model} do in Crema. Saved for every {model} you connect. Press one to find its row.
			{:else}
				What the buttons on this {model} do as the dose scale. Saved for every {model} you use as the dose scale. Press one to find its row.
			{/if}
		</p>
	</div>

	{#if phone}
		{#each BUTTONS as button (button)}
			<h3 class="t-eyebrow sbs-peye">{buttonName(layout.kind, button)} button</h3>
			<div class={['sbs-pcard', { 'is-found': found === button }]} data-button={button}>
				{#each rowsFor(button) as row (row.key)}
					<button
						type="button"
						class="sbs-prow"
						aria-haspopup="dialog"
						aria-label="{row.ariaLabel} {labelOf(row)}"
						onclick={() => {
							sheetRow = row;
							sheetOpen = true;
						}}
					>
						<span class="sbs-prow-t">{row.label}</span>
						<span class={['sbs-prow-v', { 'is-quiet': valueOf(row) === sameAs || valueOf(row) === ButtonAction.Nothing }]}
							>{labelOf(row)}</span
						>
					</button>
				{/each}
			</div>
		{/each}
		<PhoneOptionSheet
			open={sheetOpen}
			title={sheetTitle}
			options={sheetOptions}
			value={sheetRow ? valueOf(sheetRow) : ''}
			onpick={(id) => {
				if (sheetRow) pick(sheetRow, id);
			}}
			onClose={() => (sheetOpen = false)}
		/>
	{:else}
		<div class="sbs-card">
			{#each BUTTONS as button (button)}
				{#each rowsFor(button) as row, i (row.key)}
					<div
						class={['sbs-row', { 'is-sub': i > 0, 'is-found': found === button }]}
						data-button={button}
					>
						{#if i === 0}
							{@render glyph(button)}
						{:else}
							<span></span>
						{/if}
						<div class="sbs-row-text">
							{#if i === 0}
								<span class="sbs-row-title">{buttonName(layout.kind, button)}</span>
								<span class="sbs-hint">{rowHint(row, button)}</span>
							{:else}
								<span class="sbs-hint">{row.label}</span>
							{/if}
						</div>
						<div class="st-select-wrap">
							<select
								class={['st-select', 'sbs-select', { 'is-quiet': row.recipe && valueOf(row) === sameAs }]}
								aria-label={row.ariaLabel}
								value={valueOf(row)}
								onchange={(e) => pick(row, e.currentTarget.value)}
							>
								{@render actionOptions(row.recipe)}
							</select>
						</div>
					</div>
				{/each}
			{/each}
		</div>
	{/if}

	{#if cup || !longPress}
		<div class={phone ? 'sbs-pcard' : 'sbs-card'}>
			{#if cup}
				<div class="sbs-row sbs-row-2">
					<div class="sbs-row-text">
						<span class="sbs-row-title">Show what a press did</span>
						<span class="sbs-hint">A short note at the top of the screen. Off: presses still work, quietly.</span>
					</div>
					<StToggle
						on={showPill}
						onChange={(v) => settings.set('showButtonFeedback', v)}
						label="Show what a press did"
					/>
				</div>
			{/if}
			{#if !longPress}
				<div class="sbs-row sbs-row-2">
					<div class="sbs-row-text">
						<span class="sbs-row-title">Long press</span>
						<span class="sbs-hint">This scale reports only short presses.</span>
					</div>
					<span class="sbs-note">not on this scale</span>
				</div>
			{/if}
		</div>
	{/if}
	<button type="button" class="sbs-reset" onclick={resetToDefaults} disabled={!hasEntries}>Reset to defaults</button>
</section>

<style>
	.sbs {
		display: flex;
		flex-direction: column;
		gap: 10px;
		margin-bottom: 18px;
		scroll-margin-top: 24px;
		container-type: inline-size;
	}
	/* A narrow column (Devices › Scale's settings beside the table): the
	   select drops under its button's name. */
	@container (max-width: 460px) {
		.sbs-row:not(.sbs-row-2) {
			grid-template-columns: 44px 1fr;
			row-gap: 8px;
		}
		.sbs-row:not(.sbs-row-2) > .st-select-wrap {
			grid-column: 2;
		}
		.sbs-select {
			width: 100%;
			min-width: 0;
		}
	}
	.sbs-head {
		display: flex;
		flex-direction: column;
		gap: 3px;
	}
	.sbs-title {
		margin: 0;
		font-family: var(--font-serif);
		font-weight: 400;
		font-size: 18px;
		letter-spacing: -0.01em;
		color: var(--fg-1);
	}
	.sbs-sub {
		margin: 0;
		font-family: var(--font-sans);
		font-size: 12px;
		line-height: 1.45;
		color: var(--fg-muted);
	}
	.sbs-card {
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-lg, 14px);
		overflow: hidden;
	}
	.sbs-row {
		display: grid;
		grid-template-columns: 44px 1fr auto;
		gap: 14px;
		align-items: center;
		padding: 14px 18px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.04);
		transition: background var(--dur-2, 240ms) var(--ease, ease);
	}
	.sbs-row:last-child {
		border-bottom: 0;
	}
	.sbs-row.is-sub {
		padding-top: 6px;
	}
	.sbs-row-2 {
		grid-template-columns: 1fr auto;
	}
	.sbs-row.is-found,
	.sbs-pcard.is-found {
		background: color-mix(in srgb, var(--copper-500) 12%, transparent);
	}
	.sbs-row-text {
		display: flex;
		flex-direction: column;
		gap: 3px;
		min-width: 0;
	}
	.sbs-row-title {
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 500;
		color: var(--fg-1);
	}
	.sbs-hint {
		font-family: var(--font-sans);
		font-size: 11px;
		line-height: 1.45;
		color: var(--fg-muted);
	}
	.sbs-note {
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--fg-muted);
	}
	.sbs-select {
		min-width: 200px;
		font-size: 13px;
		padding-top: 8px;
		padding-bottom: 8px;
	}
	.sbs-select.is-quiet {
		color: var(--fg-3);
	}
	.sbs-glyph {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 40px;
		height: 40px;
		box-sizing: border-box;
		border: 2px solid var(--fg-accent);
		color: var(--fg-accent);
	}
	.sbs-glyph > span {
		width: 12px;
		height: 12px;
		box-sizing: border-box;
		border: 2px solid currentColor;
	}
	.sbs-glyph.is-circle,
	.sbs-glyph.is-circle > span {
		border-radius: 50%;
	}
	.sbs-glyph.is-square {
		border-radius: 10px;
	}
	.sbs-glyph.is-square > span {
		border-radius: 2px;
	}
	.sbs-reset {
		align-self: flex-start;
		border: 1px solid rgba(var(--tint-rgb), 0.16);
		background: transparent;
		color: var(--fg-1);
		border-radius: var(--radius-pill, 999px);
		padding: 7px 14px;
		font-family: var(--font-sans);
		font-size: 12px;
		cursor: pointer;
	}
	.sbs-reset:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.sbs-reset:focus-visible,
	.sbs-prow:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}

	/* Phone: the PhoneScaleButtons board's list. */
	.sbs-phead {
		margin: 0;
	}
	.sbs-peye {
		margin: 8px 0 0;
	}
	.sbs-pcard {
		background: var(--bg-surface);
		border-radius: 16px;
		overflow: hidden;
		transition: background var(--dur-2, 240ms) var(--ease, ease);
	}
	.sbs-pcard .sbs-row {
		padding: 12px 16px;
	}
	.sbs-prow {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 2px;
		width: 100%;
		min-height: 56px;
		padding: 10px 16px;
		border: 0;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.05);
		background: transparent;
		color: var(--fg-1);
		font-family: var(--font-sans);
		text-align: left;
		cursor: pointer;
	}
	.sbs-prow:last-child {
		border-bottom: 0;
	}
	.sbs-prow-t {
		font-size: 12px;
		color: var(--fg-muted);
	}
	.sbs-prow-v {
		font-size: 15px;
	}
	.sbs-prow-v.is-quiet {
		color: var(--fg-3);
	}
</style>
