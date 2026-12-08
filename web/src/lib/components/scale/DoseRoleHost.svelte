<script lang="ts">
	/** The role question belongs to the app, not whichever screen paired the new scale. */
	import type { CremaApp } from '#lib/state/index.js';
	import { readLastDevices } from '#lib/ble/launch-reconnect.js';
	import { scaleLabel } from '#lib/scale/dose-scale.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import DoseRoleSheet from './DoseRoleSheet.svelte';

	let { app }: { app: CremaApp | null } = $props();
	const snap = $derived(app?.state.current);
</script>

{#if snap?.doseScale.askRole}
	{@const dose = snap.doseScale}
	{@const remembered = readLastDevices()}
	{@const cupName = snap.scaleName ?? remembered.scale?.name ?? 'Cup scale'}
	{@const doseName = dose.name ?? remembered['dose-scale']?.name ?? 'Dose scale'}
	<DoseRoleSheet
		cupLabel={scaleLabel(cupName, snap.scaleSerial, remembered.scale?.id ?? null)}
		{cupName}
		cupWeight={snap.scaleWeight}
		doseLabel={scaleLabel(doseName, null, dose.deviceId ?? remembered['dose-scale']?.id ?? null)}
		{doseName}
		doseWeight={dose.weight}
		weightUnit={getSettingsStore().current.weightUnit}
		onConfirm={(doseIsNew) => void app?.confirmDoseRole(doseIsNew)}
		onNotNow={() => void app?.dismissDoseRole()}
	/>
{/if}
