<script lang="ts">
	/**
	 * `BagGrindSettings` — a saved grind's grinder settings in the bag editor
	 * (grind-by-weight GW3): Preset, Grind rpm and Feed rpm, shown by what the
	 * grinder's model can set, and "Use the grinder's current settings" while
	 * that grinder is connected and linked. A bag pick sends them to the
	 * grinder (Devices › Grinder's switch), with an Undo on Brew.
	 *
	 * It edits the draft row only (`onChange`); the editor's Save writes it.
	 * What the fields show and what an edit stores are the core's
	 * (`bag_grind_settings`): parts left empty aren't sent, a speed is a whole
	 * number clamped to the grinder's range, and other keys are kept.
	 */
	import type { BagGrindSettingsEdit, GrinderPreset, GrinderSettable, GrinderSyncSettings } from '#lib/core/crema-core.js';
	import { bagGrindSettingsView, editBagGrindSettings } from '#lib/bean/grinder-settings.js';

	let {
		settings,
		settable,
		presetId,
		presets = null,
		live = null,
		label,
		onChange
	}: {
		/** The row's stored settings, as stored (plain JSON). */
		settings: unknown;
		/** What the grinder's model can set. */
		settable: GrinderSettable;
		/** The row grinder's catalogue entry: the core checks edits against it. */
		presetId: string | undefined;
		/** The connected grinder's presets, when it is this row's grinder. */
		presets?: readonly GrinderPreset[] | null;
		/** What this row's grinder is set to now, when connected and linked. */
		live?: GrinderSyncSettings | null;
		/** The row's name, for the fields' labels. */
		label: string;
		onChange: (next: Record<string, unknown> | undefined) => void;
	} = $props();

	const uid = $props.id();
	/** The fields as the core reads the row: a part it can't read shows empty. */
	const view = $derived(bagGrindSettingsView(settings, presets));

	/** The core's edit; only a change goes to the draft. */
	function apply(edit: BagGrindSettingsEdit): void {
		const out = editBagGrindSettings(settings, edit, presetId, presets);
		if (out.changed) onChange(out.settings);
	}

	/** A typed speed: the field shows what the row holds after the edit (clamped, or as it was). */
	function setRpm(kind: 'GrindRpm' | 'FeedRpm', input: HTMLInputElement): void {
		const key = kind === 'GrindRpm' ? 'grindRpm' : 'feedRpm';
		const out = editBagGrindSettings(settings, { type: kind, content: { text: input.value } }, presetId, presets);
		const shown = bagGrindSettingsView(out.settings, presets)[key];
		input.value = shown == null ? '' : String(shown);
		if (out.changed) onChange(out.settings);
	}

	function onKey(e: KeyboardEvent): void {
		if (e.key === 'Enter') {
			e.preventDefault();
			(e.currentTarget as HTMLInputElement).blur();
		}
	}
</script>

<div class="bgs" role="group" aria-label="{label} grinder settings">
	{#if settable.presets != null}
		<label class="bgs-field">
			<span class="bgs-label">Preset</span>
			<select
				class="bgs-input"
				aria-label="{label} preset"
				value={view.selected}
				onchange={(e) => apply({ type: 'Preset', content: { value: e.currentTarget.value } })}
			>
				{#each view.choices as c (c.value)}
					<option value={c.value}>{c.label}</option>
				{/each}
			</select>
		</label>
	{/if}
	{#if settable.grindRpm}
		{@const range = settable.grindRpm}
		<label class="bgs-field">
			<span class="bgs-label">Grind rpm</span>
			<input
				class="bgs-input bgs-num"
				type="text"
				inputmode="numeric"
				aria-label="{label} grind rpm"
				placeholder="{range.min}–{range.max}"
				value={view.grindRpm ?? ''}
				onblur={(e) => setRpm('GrindRpm', e.currentTarget)}
				onkeydown={onKey}
			/>
		</label>
	{/if}
	{#if settable.feedRpm}
		{@const range = settable.feedRpm}
		<label class="bgs-field">
			<span class="bgs-label">Feed rpm</span>
			<input
				class="bgs-input bgs-num"
				type="text"
				inputmode="numeric"
				aria-label="{label} feed rpm"
				placeholder="{range.min}–{range.max}"
				value={view.feedRpm ?? ''}
				onblur={(e) => setRpm('FeedRpm', e.currentTarget)}
				onkeydown={onKey}
			/>
		</label>
	{/if}
	<button
		type="button"
		class="bgs-use"
		id="{uid}-use"
		disabled={live === null}
		title={live === null ? 'Connect this grinder to use its settings' : undefined}
		onclick={() => live && apply({ type: 'Live', content: { settings: live } })}
	>
		Use the grinder's current settings
	</button>
</div>

<style>
	.bgs {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: 6px 10px;
		/* A full line in the grinder row, under its name. */
		flex: 1 1 100%;
		order: 5;
		min-width: 0;
		box-sizing: border-box;
		padding: 0 4px 6px 54px;
	}
	@media (max-width: 680px) {
		.bgs {
			padding-left: 4px;
		}
	}
	.bgs-field {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.bgs-label {
		font-size: 11px;
		color: var(--fg-3);
	}
	/* The card's field look (Devices › Grinder's link select), compact. */
	.bgs-input {
		min-height: 36px;
		box-sizing: border-box;
		border: 1px solid var(--field-border);
		border-radius: var(--radius-sm, 8px);
		background: var(--bg-sunken, var(--bg-page));
		padding: 0 8px;
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 14px;
		min-width: 0;
	}
	.bgs-num {
		width: 6.5em;
	}
	.bgs-use {
		border: none;
		background: transparent;
		color: var(--fg-accent);
		font: inherit;
		font-size: 12px;
		padding: 4px 0;
		cursor: pointer;
	}
	.bgs-use:disabled {
		color: var(--fg-3);
		cursor: default;
	}
</style>
