<script lang="ts">
	/**
	 * Add or edit a container (#670, `designs/containers/containers.html` §1):
	 * one column of settings rows. A steady reading fills Empty weight until
	 * it's typed over. A weight close to another container's warns; saving is
	 * allowed. What can't be saved is the core's to say. Delete is in Edit, and
	 * leaves a tombstone.
	 */
	import { untrack } from 'svelte';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import StSegment from '#lib/components/settings/StSegment.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import { addContainer, ContainerShape, UsualScale, type Container, type ContainerDraft } from '#lib/bean/container.js';
	import { ScaleRole } from '#lib/core/crema-core.js';
	import { convertWeight, formatWeight, getSettingsStore, toCanonicalWeight } from '#lib/settings/index.js';
	import type { CremaApp } from '#lib/state/index.js';
	import { closeWarning } from '#lib/scale/vessel.js';

	let { app, container = null, onClose }: { app: CremaApp | null; /** The one to edit; null adds. */ container?: Container | null; onClose: () => void } =
		$props();

	const uid = $props.id();
	const library = getBeanStore();
	const settings = getSettingsStore();
	const unit = $derived(settings.current.weightUnit);
	const snap = $derived(app?.state.current ?? null);

	const SHAPES = [
		[ContainerShape.DoseCup, 'Dosing cup'],
		[ContainerShape.Portafilter, 'Portafilter'],
		[ContainerShape.Jug, 'Jug'],
		[ContainerShape.Mug, 'Mug'],
		[ContainerShape.Cup, 'Cup'],
		[ContainerShape.Glass, 'Glass'],
		[ContainerShape.Server, 'Server'],
		[ContainerShape.Bowl, 'Bowl'],
		[ContainerShape.Other, 'Other']
	] as const;
	const shapeOptions = SHAPES.map(([value, label]) => ({ value, label }));
	/** What it usually holds: each choice is its stored contents, but for 'none' and 'other'. */
	const HOLDS = [
		['none', 'Nothing set'],
		['beverage', 'Coffee'],
		['dose', 'Beans'],
		['milk', 'Milk'],
		['water', 'Water'],
		['other', 'Other…']
	] as const;
	type Holds = (typeof HOLDS)[number][0];
	const holdsOptions = HOLDS.map(([value, label]) => ({ value, label }));
	function holdsOf(contents: string | undefined): Holds {
		if (contents == null) return 'none';
		return contents === 'beverage' || contents === 'dose' || contents === 'milk' || contents === 'water' ? contents : 'other';
	}

	// The fields start from the container as it was when the sheet opened.
	const start = untrack(() => container);
	const typedG = (g: number | undefined): string => (g == null ? '' : convertWeight(g, untrack(() => unit)).value);
	/** What the user typed as the empty weight; null follows the scale. */
	let weightText = $state<string | null>(start ? typedG(start.emptyG) : null);
	let name = $state(start?.name ?? '');
	let shape = $state<ContainerShape>(start?.shape ?? ContainerShape.Cup);
	/** Null: the shape's own default. */
	let usualScale = $state<UsualScale | null>(start?.usualScale ?? null);
	let holds = $state<Holds>(holdsOf(start?.usualContents));
	let otherContents = $state(holdsOf(start?.usualContents) === 'other' ? (start?.usualContents ?? '') : '');
	let capacityText = $state(typedG(start?.capacityG));
	let refused = $state<string | null>(null);

	/** The core's default scale for a shape, read off a container it makes. */
	const defaultScale = $derived.by(() => {
		const made = addContainer({ name: 'x', emptyG: 1, shape });
		return made.kind === 'saved' ? made.details.usualScale : UsualScale.Cup;
	});
	const onScale = $derived(usualScale ?? defaultScale);

	// ── The steady reading ───────────────────────────────────────────────
	const cupUp = $derived(snap?.scaleState === 'ready');
	const doseUp = $derived(snap?.doseScale?.state === 'ready');
	/** The scale it's usually on, or the one that's connected. */
	const source = $derived(
		onScale === UsualScale.Dose ? (doseUp ? ScaleRole.Dose : cupUp ? ScaleRole.Cup : null) : cupUp ? ScaleRole.Cup : doseUp ? ScaleRole.Dose : null
	);
	const steadyG = $derived.by(() => {
		// Each reading moves the snapshot; the core says whether it's steady.
		if (!app || source === null || !snap) return null;
		const g = app.steadyWeightG(source);
		return g != null && g >= 1 ? g : null;
	});
	const sourceName = $derived((source === ScaleRole.Dose ? snap?.doseScale.name : snap?.scaleName) ?? 'the scale');
	const weightSub = $derived(
		steadyG != null
			? `${formatWeight(steadyG, unit)} steady on ${sourceName}. Put it on empty.`
			: source !== null
				? 'Put it on empty, or type it.'
				: 'Type it, or connect a scale and put it on empty.'
	);
	const follows = $derived(weightText === null || weightText.trim() === '');
	const weightShown = $derived(follows ? (steadyG != null ? convertWeight(steadyG, unit).value : '') : (weightText ?? ''));

	/** A typed weight in grams; NaN when it isn't one. */
	function gramsOf(text: string): number {
		return toCanonicalWeight(Number.parseFloat(text.trim().replace(',', '.')), unit);
	}
	const emptyG = $derived.by(() => {
		// Untouched in Edit: the stored grams, not what the unit rounds them to.
		if (start && weightText === typedG(start.emptyG)) return start.emptyG;
		const g = follows ? steadyG : gramsOf(weightText ?? '');
		return g != null && Number.isFinite(g) ? g : 0;
	});
	const capacityG = $derived.by(() => {
		if (start?.capacityG != null && capacityText === typedG(start.capacityG)) return start.capacityG;
		const g = gramsOf(capacityText);
		return Number.isFinite(g) && g > 0 ? g : undefined;
	});
	const usualContents = $derived(
		holds === 'none' ? undefined : holds === 'other' ? otherContents.trim() || undefined : holds
	);

	const draft = $derived<ContainerDraft>({ name, emptyG, capacityG, shape, usualScale: onScale, usualContents });
	const warning = $derived(emptyG > 0 ? closeWarning({ ...draft, id: start?.id ?? '' }, library.allContainers) : null);

	function save(): void {
		// Deleted in another tab since: saved as new, so nothing typed is lost.
		const out = (start ? library.editContainer(start.id, draft) : null) ?? library.addContainer(draft);
		if (out.kind === 'refused') {
			refused = out.details;
			return;
		}
		onClose();
	}
	function remove(): void {
		if (start) library.deleteContainer(start.id);
		onClose();
	}
</script>

{#snippet foot()}
	<!-- Pinned with Save, so neither is under the fold. -->
	{#if warning}<p class="sf-warn" role="status">{warning}</p>{/if}
	<p class="sf-error" role="alert">{refused ?? ''}</p>
	<div class="sf-foot">
		<button type="button" class="sf-btn" onclick={onClose}>Cancel</button>
		<button type="button" class="sf-btn is-filled" onclick={save}>Save</button>
	</div>
{/snippet}

<PhoneSheet open {onClose} title={start ? 'Edit container' : 'Add container'} dialog={!phoneLayout.current} {foot}>
	<div class="sf-rows">
		<div class="sf-row">
			<div>
				<label class="sf-title" for="{uid}-weight">Empty weight</label>
				<div class="sf-sub" id="{uid}-weight-sub">{weightSub}</div>
			</div>
			<span class="sf-num">
				<input
					id="{uid}-weight"
					type="text"
					inputmode="decimal"
					aria-describedby="{uid}-weight-sub"
					value={weightShown}
					oninput={(e) => (weightText = e.currentTarget.value)}
				/>{unit}
			</span>
		</div>
		<div class="sf-row">
			<label class="sf-title" for="{uid}-name">Name</label>
			<input id="{uid}-name" class="sf-text" type="text" autocomplete="off" bind:value={name} />
		</div>
		<div class="sf-row is-stacked">
			<div>
				<div class="sf-title">Shape</div>
				<div class="sf-sub">Only the icon. It never changes what Crema does.</div>
			</div>
			<StSegment label="Shape" value={shape} options={shapeOptions} onChange={(v) => (shape = v as ContainerShape)} />
		</div>
		<div class="sf-row is-stacked">
			<div>
				<div class="sf-title">Usually on</div>
				<div class="sf-sub">Where Crema looks for it.</div>
			</div>
			<StSegment
				label="Usually on"
				value={onScale}
				options={[
					{ value: UsualScale.Dose, label: 'Dose scale' },
					{ value: UsualScale.Cup, label: 'Cup scale' },
					{ value: UsualScale.Any, label: 'Either' }
				]}
				onChange={(v) => (usualScale = v as UsualScale)}
			/>
		</div>
		<div class="sf-row is-stacked">
			<div>
				<div class="sf-title">Usually holds</div>
				<div class="sf-sub">Used only when no recipe step says what you're weighing.</div>
			</div>
			<StSegment
				label="Usually holds"
				value={holds}
				options={holdsOptions}
				onChange={(v) => (holds = v as Holds)}
			/>
			{#if holds === 'other'}
				<input class="sf-text is-wide" type="text" aria-label="What it usually holds" autocomplete="off" bind:value={otherContents} />
			{/if}
		</div>
		<div class="sf-row">
			<div>
				<label class="sf-title" for="{uid}-cap">Holds up to</label>
				<div class="sf-sub" id="{uid}-cap-sub">Optional. Warns when you overfill.</div>
			</div>
			<span class="sf-num">
				<input id="{uid}-cap" type="text" inputmode="decimal" aria-describedby="{uid}-cap-sub" bind:value={capacityText} />{unit}
			</span>
		</div>
		{#if start}
			<div class="sf-row">
				<div>
					<div class="sf-title">Delete {start.name}</div>
					<div class="sf-sub">
						If it's on a scale now, it's cleared. Backups keep a note that it was deleted, so restores don't bring it back.
					</div>
				</div>
				<button type="button" class="sf-btn is-danger" onclick={remove}>Delete</button>
			</div>
		{/if}
	</div>
</PhoneSheet>
