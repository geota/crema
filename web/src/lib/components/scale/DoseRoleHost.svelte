<script lang="ts">
	import type { CremaApp } from '#lib/state/index.js';
	import { scaleLabel } from '#lib/scale/dose-scale.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import DoseRoleSheet from './DoseRoleSheet.svelte';

	let { app }: { app: CremaApp | null } = $props();
	const snap = $derived(app?.state.current);
	const pending = $derived(app?.scaleIdentification);
</script>

{#if pending && snap}
	{@const isBrew = pending.role === 'scale'}
	<DoseRoleSheet
		role={isBrew ? 'Brew scale' : 'Dose scale'}
		candidateLabel={scaleLabel(pending.candidate.name, null, pending.candidate.id)}
		otherLabel={pending.other ? scaleLabel(pending.other.name, null, pending.other.id) : null}
		candidateWeight={isBrew ? snap.scaleWeight : snap.doseScale.weight}
		otherWeight={isBrew ? (snap.doseScale.state === 'ready' ? snap.doseScale.weight : null) : snap.scaleState === 'ready' ? snap.scaleWeight : null}
		canConfirm={!app?.scaleAssignmentLocked && app?.scalePairing?.stage === 'identifying' && (isBrew ? snap.scaleState : snap.doseScale.state) === 'ready'}
		locked={!!app?.scaleAssignmentLocked || app?.scalePairing?.stage !== 'identifying'}
		weightUnit={getSettingsStore().current.weightUnit}
		onConfirm={() => app?.confirmScaleIdentification()}
		onNotNow={() => void app?.dismissScaleIdentification()}
	/>
{/if}
