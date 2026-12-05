<script lang="ts">
	/**
	 * `ModeChip` — single Steam / Hot-water / Flush mode chip on the Brew
	 * page action row. Ported from `mode-controls.jsx:ModeChip` in the
	 * `crema-chips` handoff.
	 *
	 * Class-driven states:
	 * - default (idle)      — neutral tint
	 * - `is-active is-<kind>` — mode running; mode-colored border + icon,
	 *   `×` cancel chip on the right
	 * - `is-disabled`       — DE1 not ready; greyed, `cursor: not-allowed`
 * - `is-cold`           — heater still warming; the ICON dims, chip stays live
	 *
	 * The chip is a single button. The HANDOFF spec says "tap to start,
	 * again to cancel" — the same click handler fires from any state, the
	 * orchestrator decides whether to request the mode or return to Idle.
	 *
	 * On a machine that starts flows only from its group head (`groupHead`)
	 * the chip reads Ready, as de1app's buttons do. After a tap lit the
	 * group-head button, the caller passes the core's `prompt` and a resting
	 * chip draws "Press **Steam** on the group head" instead (#808); it pulses
	 * only when a press would work, else shows why not. A tap then goes to
	 * the caller, which cancels.
	 */
	import Icon from '#lib/icons/Icon.svelte';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import type { PressPrompt } from '#lib/core/crema-core.js';

	type Kind = 'steam' | 'water' | 'flush';

	let {
		kind,
		active = false,
		ready = true,
		atTemperature = true,
		icon,
		label,
		sub,
		prompt = null,
		groupHead = false,
		onTap
	}: {
		/** Which mode this chip represents. Drives the active-state colour. */
		kind: Kind;
		/** Whether the DE1 is currently in *this* chip's mode. */
		active?: boolean;
		/** Whether the DE1 is ready to accept the mode-request write. */
		ready?: boolean;
		/**
		 * Whether the heater this mode draws on is up to temperature. Dims the
		 * ICON ONLY — deliberately not the chip, because `ready` already greys
		 * the whole chip to mean "you cannot press this". A cold heater IS
		 * pressable: the DE1 queues the request and heats. Two greys with
		 * opposite meanings would be worse than none.
		 */
		atTemperature?: boolean;
		/** Phosphor icon name (e.g. `'cloud'`, `'drop'`, `'sparkle'`). */
		icon: string;
		/** Top label inside the chip (e.g. `'Steam'`). */
		label: string;
		/** Sub-label (e.g. `'148 °C · 8 s'` or `'In progress'`). */
		sub?: string;
		/**
		 * The core's group-head prompt, when the app may not start this mode
		 * (`de1_domain::press_prompt`); `null` when it may.
		 */
		prompt?: PressPrompt | null;
		/** The machine starts flows only from its group head: read Ready. */
		groupHead?: boolean;
		/** Click handler. Caller decides start-vs-cancel from `active`. */
		onTap?: () => void;
	} = $props();

	/** Draw the prompt: a resting chip on a machine that won't take the start. */
	const prompting = $derived(prompt !== null && !active);
	/** The prompt's words around the button's name, which is set in bold. */
	const promptParts = $derived.by(() => {
		if (!prompt) return null;
		const at = prompt.button ? prompt.message.indexOf(prompt.button) : -1;
		return at < 0
			? { before: prompt.message, after: '' }
			: { before: prompt.message.slice(0, at), after: prompt.message.slice(at + prompt.button.length) };
	});
</script>

<button
	type="button"
	class="mc-chip"
	class:is-active={active}
	class:is-steam={kind === 'steam'}
	class:is-water={kind === 'water'}
	class:is-flush={kind === 'flush'}
	class:is-disabled={!ready}
	class:is-cold={!atTemperature}
	class:is-prompt={prompting}
	class:is-live={prompting && prompt?.live}
	disabled={!ready}
	aria-label={active
		? `Cancel ${label}`
		: prompting && prompt
			? `${prompt.message}. Tap to cancel.`
			: `${groupHead ? 'Ready' : 'Start'} ${label}`}
	onclick={() => onTap?.()}
>
	<Icon name={icon} weight="duotone" aria-hidden="true" />
	<span class="mc-chip-text">
		{#if prompting && prompt && promptParts}
			<span class="mc-chip-prompt">{promptParts.before}{#if prompt.button}<strong>{prompt.button}</strong>{/if}{promptParts.after}</span>
			{#if prompt.reason}
				<span class="mc-chip-sub">{prompt.reason}</span>
			{/if}
		{:else}
			<span>{label}</span>
			{#if groupHead && !active}
				<span class="mc-chip-sub">{sub ? `Ready · ${sub}` : 'Ready'}</span>
			{:else if sub}
				<span class="mc-chip-sub">{sub}</span>
			{/if}
		{/if}
	</span>
	{#if active}
		<span class="mc-chip-cancel" aria-hidden="true">
			<XIcon />
		</span>
	{/if}
</button>
