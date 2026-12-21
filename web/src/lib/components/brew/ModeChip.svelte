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
	 * A tap acts on what the chip showed when it was touched (X60): a run
	 * can end, or start at the group head, between the touch and the
	 * release. The rule: what the chip showed is saved when a press begins
	 * and used only by the click that ends that same press, a drag off and
	 * back included. A press released off the chip, cancelled, or left by
	 * the focus leaves nothing behind. A click with no press of its own (a
	 * keyboard or an accessibility action) acts on what the chip shows at
	 * that moment.
	 */
	import Icon from '#lib/icons/Icon.svelte';
	import XIcon from 'phosphor-svelte/lib/XIcon';

	type Kind = 'steam' | 'water' | 'flush';

	let {
		kind,
		active = false,
		ready = true,
		atTemperature = true,
		icon,
		label,
		sub,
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
		 * Click handler, with whether the chip showed its run's Stop (`active`)
		 * when it was touched. The caller decides start-vs-cancel from it.
		 */
		onTap?: (showedStop: boolean) => void;
	} = $props();

	let chip: HTMLButtonElement;

	/** What the chip showed when the press under way began; `null` with none. */
	let pressShowed: boolean | null = null;

	function pressDown(): void {
		pressShowed = active;
		// Released off the chip, the press is over with no click to end it.
		window.addEventListener('pointerup', pressUp, { capture: true, once: true });
	}

	function pressUp(e: PointerEvent): void {
		if (!(chip && e.target instanceof Node && chip.contains(e.target))) forget();
	}

	/** The press is over: nothing of it is kept. */
	function forget(): void {
		pressShowed = null;
		window.removeEventListener('pointerup', pressUp, { capture: true });
	}

	function click(e: MouseEvent): void {
		// A keyboard or accessibility click (`detail` 0) has no press of its own.
		const showed = e.detail !== 0 && pressShowed !== null ? pressShowed : active;
		forget();
		onTap?.(showed);
	}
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
	disabled={!ready}
	aria-label={active ? `Cancel ${label}` : `Start ${label}`}
	bind:this={chip}
	onpointerdown={pressDown}
	onpointercancel={forget}
	onblur={forget}
	onclick={click}
>
	<Icon name={icon} weight="duotone" aria-hidden="true" />
	<span class="mc-chip-text">
		<span>{label}</span>
		{#if sub}
			<span class="mc-chip-sub">{sub}</span>
		{/if}
	</span>
	{#if active}
		<span class="mc-chip-cancel" aria-hidden="true">
			<XIcon />
		</span>
	{/if}
</button>
