<script lang="ts">
	/**
	 * `MainsConfirmModal` — the type-to-confirm gate the user must pass
	 * before committing the mains heater voltage (`kind="voltage"`) or the
	 * AC mains frequency override (`kind="hz"`), drawn with the shared
	 * confirm panel (X44).
	 *
	 * Heater voltage is **hardware-damaging if mis-set** — writing 120 V
	 * when the wall outlet is 240 V will fry the heater. The Rust core clamps
	 * (last-line guard) and this dialog asks the user to type the value back
	 * (front-line guard) so a stray tap or autocomplete cannot commit it. A
	 * wrong Hz only mis-calibrates the AC-period integrator (~5% volume
	 * drift); it is typed back too, but not drawn as destructive (the core's
	 * gate).
	 *
	 * ## Country hint (web only)
	 *
	 * On mount we lazily call `detectCountry()` (IP → ISO-3166 via ipinfo,
	 * cached in localStorage). If the country has a single known standard
	 * and that standard differs from the value being set, a line says so.
	 * Detection failures are silent; the typed value is always required.
	 */
	import { onMount } from 'svelte';
	import { detectCountry } from '#lib/utils/country-detect.js';
	import { POWER_STANDARDS, countryName } from '#lib/utils/power-standards.js';
	import { gateFor, typedMatches as gateTypedMatches } from '#lib/components/shared/confirm-dialog.svelte.js';
	import ConfirmPanel from '#lib/components/shared/ConfirmPanel.svelte';
	import { mainsText } from '#lib/components/shared/confirm-copy.js';

	let {
		kind,
		chosen,
		onConfirm,
		onCancel
	}: {
		/** Which mains setting the user is changing. */
		kind: 'voltage' | 'hz';
		/** The value the user wants to apply (raw integer). */
		chosen: number;
		/** The value the firmware currently holds (raw integer; `0` = unset). Not shown: the title names the new value. */
		current?: number;
		/** Called once the user types the chosen value and clicks Confirm. */
		onConfirm: () => void;
		/** Called on scrim click, Escape, or the Cancel button. */
		onCancel: () => void;
	} = $props();

	const unit = $derived(kind === 'voltage' ? ' V' : ' Hz');
	const text = $derived(mainsText(kind, chosen));

	// ---- Country detection (lazy on mount) -------------------------------
	let country = $state<string | null>(null);
	let detectionDone = $state(false);

	onMount(async () => {
		country = await detectCountry();
		detectionDone = true;
	});

	const entry = $derived(country ? POWER_STANDARDS[country] : undefined);
	const expectedFromCountry = $derived(
		entry ? (kind === 'voltage' ? entry.voltage : entry.hz) : undefined
	);
	const hasMismatch = $derived(
		expectedFromCountry != null && expectedFromCountry !== chosen
	);
	/**
	 * "In-country variation" — the country exists in the table but the
	 * field the user is editing was deliberately omitted (BO/BR/GY for
	 * voltage, BR/GY/JP for Hz). Suppress the mismatch banner and show a
	 * gentler note instead.
	 */
	const inCountryVariation = $derived(
		country != null && entry != null && expectedFromCountry == null
	);

	// ---- Type-to-confirm input -------------------------------------------
	let typed = $state('');
	/** The value's gate, from the core's table (#602): typed back exactly. */
	const gate = $derived(
		gateFor(kind === 'voltage' ? { type: 'setMainsVoltage', content: chosen } : { type: 'setMainsFrequency', content: chosen })
	);
	const typedMatches = $derived(gateTypedMatches(gate, typed));

	function tryConfirm() {
		if (typedMatches) onConfirm();
	}
</script>

<ConfirmPanel
	title={text.title}
	message={text.message}
	confirmLabel={text.confirmLabel}
	danger={gate.danger}
	{gate}
	bind:typedValue={typed}
	inputmode="numeric"
	onConfirm={tryConfirm}
	{onCancel}
>
	{#if hasMismatch && country}
		<p class="cd-note mc-mismatch" role="alert">
			Your location looks like {countryName(country)}, which uses {expectedFromCountry}{unit}. You are setting
			{chosen}{unit}.
		</p>
	{:else if inCountryVariation}
		<p class="cd-note" role="status">
			{countryName(country!)} uses more than one mains standard. Check your outlet directly.
		</p>
	{:else if !detectionDone}
		<p class="cd-note" aria-live="polite">Checking your region…</p>
	{/if}
</ConfirmPanel>

<style>
	.mc-mismatch {
		color: var(--danger);
		font-weight: 600;
	}
</style>
