<script lang="ts">
	/**
	 * `SteamPointsSheet` — the calibration points at one flow, each with Delete
	 * (#848, design section 7). Closes with the last one.
	 */
	import type { CalibrationPoint } from '#lib/core/crema-core.js';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { flowText, milkText, pointSub, secondsText } from '#lib/steam/copy.js';

	let {
		flowMlS,
		points,
		onDelete,
		onClose
	}: {
		flowMlS: number;
		points: CalibrationPoint[];
		onDelete: (atMs: number) => void;
		onClose: () => void;
	} = $props();

	const prefs = $derived(getSettingsStore().current);

	function remove(atMs: number): void {
		const last = points.every((p) => p.atMs === atMs);
		onDelete(atMs);
		if (last) onClose();
	}
</script>

{#snippet foot()}
	<div class="sf-foot"><button type="button" class="sf-btn is-filled" onclick={onClose}>Done</button></div>
{/snippet}

<PhoneSheet open {onClose} title={flowText(flowMlS)} dialog={!phoneLayout.current} {foot}>
	<div class="sf-rows">
		{#each points as point (point)}
			{@const what = `${milkText(point.milkG, prefs.weightUnit)} in ${secondsText(point.seconds)}`}
			<div class="sf-row">
				<div>
					<div class="sf-title">{what}</div>
					<div class="sf-sub">{pointSub(point, prefs.tempUnit)}</div>
				</div>
				<button type="button" class="sf-btn" aria-label="Delete {what}" onclick={() => remove(point.atMs)}>Delete</button>
			</div>
		{/each}
	</div>
</PhoneSheet>
