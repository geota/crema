<script lang="ts">
	/**
	 * The one recipe editor (recipes-unified §6.2, R11), on the recipe boot.
	 * One column of settings rows drawn from the core's `RecipeEditorView`:
	 * the hero, Hand brew (only with a hand brew), Steps, Usually with,
	 * Details and the foot. Every change is one `recipe_edit` op on a draft;
	 * nothing autosaves. Save writes the draft; every way out with changes
	 * asks once (`recipe_dirty`). Remove needs no confirmation and offers
	 * Undo (the op's `undo`). A built-in reads only: Duplicate to edit.
	 */
	import ArrowDownIcon from 'phosphor-svelte/lib/ArrowDownIcon';
	import ArrowUpIcon from 'phosphor-svelte/lib/ArrowUpIcon';
	import CaretLeftIcon from 'phosphor-svelte/lib/CaretLeftIcon';
	import CaretRightIcon from 'phosphor-svelte/lib/CaretRightIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import TrashIcon from 'phosphor-svelte/lib/TrashIcon';
	import type { RecipeEditOp, StepField, StepKindInfo, SteamStepTime, StepView } from '#lib/core/crema-core.js';
	import { DeviceRole, IssueCode, StepKindName, YieldMode } from '#lib/core/crema-core.js';
	import {
		editRecipe,
		editorView,
		recipeDirty,
		recipeFacts,
		refusalText,
		suggestionText,
		type RecipeDocJson
	} from '#lib/brew/recipe-doc.js';
	import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
	import { brewMethodPresets, isEspressoMethod, methodLabel } from '#lib/brew/methods.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import { getProfileStore } from '#lib/profiles/store.svelte.js';
	import { coffeeKey } from '#lib/history/search.js';
	import { confirmDiscardChanges, guardUnsavedChanges } from '#lib/beans/unsaved-guard.js';
	import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { confirmText } from '#lib/components/shared/confirm-copy.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import StGroup from '#lib/components/settings/StGroup.svelte';
	import StRow from '#lib/components/settings/StRow.svelte';
	import StStepper from '#lib/components/settings/StStepper.svelte';
	import StSegment from '#lib/components/settings/StSegment.svelte';
	import StSelect from '#lib/components/settings/StSelect.svelte';
	import StToggle from '#lib/components/settings/StToggle.svelte';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { stepEditLine } from '#lib/steam/copy.js';
	import { jugName } from '#lib/steam/jug.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
	import { recipeEditorBounds } from '#lib/core/bounds.js';
	import BagGrindSettings from '#lib/components/beans/BagGrindSettings.svelte';
	import { recipeIcon, recipeIconLabel } from '#lib/brew/recipe-icon.js';
	import RecipeIcon from './RecipeIcon.svelte';
	import RecipeIconSheet from './RecipeIconSheet.svelte';
	import RecipeShareSheet from './RecipeShareSheet.svelte';
	import RecipeStepSheet from './RecipeStepSheet.svelte';
	import { stepIcon } from './step-glyph.js';

	let {
		doc,
		isNew = false,
		backLabel = 'Recipes',
		onSaved,
		onClose
	}: {
		/** The recipe as stored (or as New recipe / Save as recipe made it). */
		doc: RecipeDocJson;
		/** Not stored yet: Save creates it, and there is nothing to delete. */
		isNew?: boolean;
		/** The Back button's word: where closing returns to. */
		backLabel?: string;
		onSaved?: (doc: RecipeDocJson) => void;
		onClose: () => void;
	} = $props();

	// The core's recipe editor table (#1240), as Android's.
	const rb = recipeEditorBounds();

	const recipes = getRecipeStore();
	const beans = getBeanStore();
	const profileStore = getProfileStore();
	/** The app's, for its dose scale; none outside the shell (a test's mount). */
	const appCtx = getCremaAppContext() as ReturnType<typeof getCremaAppContext> | undefined;

	// svelte-ignore state_referenced_locally
	let saved = $state.raw<RecipeDocJson>(doc);
	// svelte-ignore state_referenced_locally
	let draft = $state.raw<RecipeDocJson>(doc);
	const facts = $derived(recipeFacts());
	const view = $derived(editorView(draft, facts));
	/** Something to lose: a new recipe that is still empty has nothing (Android's rule). */
	const hasContent = $derived(view.steps.length > 0 || view.brew != null || view.name.trim() !== '');
	const dirty = $derived((isNew && hasContent) || recipeDirty(saved, draft));

	/** The step whose sheet is open, by id. */
	let openStep = $state<string | null>(null);
	let adding = $state(false);
	const openView = $derived(openStep ? view.steps.find((s) => s.id === openStep) : undefined);

	/** Each Steam step's time on this DE1, by step id (#856); the calibration, the flow and the machine's own time change it. */
	const steam = getSteamMilkStore();
	let steamTimes = $state.raw<Record<string, SteamStepTime | null>>({});
	$effect(() => {
		void [steam.view, steam.points, beans.containers];
		const steps = (draft.steps as { id: string; kind: string }[]).filter((s) => s.kind === 'steam');
		let stale = false;
		void Promise.all(steps.map(async (s) => [s.id, await steam.stepPreview(JSON.stringify(s))] as const)).then((times) => {
			if (!stale) steamTimes = Object.fromEntries(times);
		});
		return () => (stale = true);
	});
	/** A step's second line: a Steam step's milk, jug and time, which the core's words leave to the shell. */
	function secondLine(step: StepView): string | null {
		if (step.detail?.type !== 'steam') return step.secondary ?? null;
		const d = step.detail.content;
		return stepEditLine(d, steamTimes[step.id] ?? null, jugName(d.vesselId), getSettingsStore().current.tempUnit) || null;
	}

	const guard = guardUnsavedChanges(() => dirty);

	const methods = $derived(brewMethodPresets().filter((m) => !isEspressoMethod(m.id)));
	const roasterName = (id: string | null | undefined): string | undefined =>
		id ? beans.allRoasters.find((r) => r.id === id)?.name : undefined;
	const coffees = $derived.by(() => {
		const out = new Map<string, { coffeeKey: string; name: string; roaster?: string }>();
		for (const b of beans.beans.filter((b) => !b.archivedAt && !b.deletedAt)) {
			const roaster = roasterName(b.roasterId);
			const key = coffeeKey(b.name, roaster);
			if (key && !out.has(key)) out.set(key, { coffeeKey: key, name: b.name, roaster });
		}
		return [...out.values()];
	});

	const suggested = $derived(suggestionText(view.suggestedName, (m) => methodLabel(m)));
	const title = $derived(view.name || suggested);
	/**
	 * "Weigh on" (#877): the core offers it only with no step that needs the
	 * machine. Without a dose scale there is nothing to choose, unless the
	 * recipe already uses one.
	 */
	const doseScale = $derived(appCtx?.()?.app?.state.current.doseScale);
	const weighOn = $derived(
		view.weighOn === DeviceRole.DoseScale || (view.weighOn != null && (doseScale?.remembered || doseScale?.state === 'ready')) ? view.weighOn : null
	);
	/**
	 * The Grinder settings group (#861): the core's rows, with the connected
	 * grinder's presets and settings. A single grinder of a model goes by its
	 * own name. A model Crema can't set has no fields: its kept settings show
	 * as a line, with a Clear (X58(3)).
	 */
	const app = $derived(appCtx?.()?.app ?? null);
	/** The connected grinder's reading: the live settings follow it. */
	const grinderReading = $derived(app?.state.current.grinder?.reading ?? null);
	function liveSettings(id: string, _reading: unknown) {
		return app?.grinderSettingsFor(id) ?? null;
	}
	const grinderRows = $derived(
		view.grinders.map((g) => {
			const mine = beans.grinders.filter((m) => m.presetId === g.model);
			const linked = mine.map((m) => ({ id: m.id, live: liveSettings(m.id, grinderReading) })).find((m) => m.live !== null);
			return {
				...g,
				name: mine.length === 1 ? mine[0].name : g.name,
				live: linked?.live ?? null,
				presets: linked ? (app?.grinderPresetsFor(linked.id) ?? null) : null,
				state: !g.settable
					? "Crema can't set this grinder · not sent"
					: linked
						? 'Connected'
						: g.onDevices
							? 'Not connected'
							: 'Not on Devices · sent only to a grinder of this model'
			};
		})
	);
	/** The group says itself that a grinder isn't in Devices; the note stays for a model it doesn't show. */
	const allGrindersShown = $derived(
		((draft.grinderSettings ?? []) as { grinderModel: string }[]).every((s) => view.grinders.some((g) => g.model === s.grinderModel))
	);
	const recipeIssues = $derived(
		view.issues.filter((i) => !i.stepId && !(allGrindersShown && i.code === IssueCode.GrinderSettingsOtherModel))
	);

	/** Apply one op to the draft; a refusal says why and changes nothing. */
	function apply(op: RecipeEditOp): ReturnType<typeof editRecipe> | null {
		try {
			const res = editRecipe(draft, op, facts);
			if (res.refused) {
				toast.error(refusalText(res.refused));
				return null;
			}
			draft = res.doc;
			return res;
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
			return null;
		}
	}

	const field = (id: string) => (f: StepField) => apply({ type: 'setStepField', content: { id, field: f } });

	function remove(step: StepView): void {
		const res = apply({ type: 'removeStep', content: { id: step.id } });
		const undo = res?.undo;
		if (undo) toast.action(`Removed ${step.label}`, 'Undo', () => apply(undo));
	}

	function move(step: StepView, by: number): void {
		apply({ type: 'moveStep', content: { id: step.id, to: step.number - 1 + by } });
	}

	function addStep(k: StepKindInfo): void {
		const active = profileStore.activeId ? profileStore.get(profileStore.activeId) : undefined;
		const fallback = active ?? profileStore.all[0];
		const res = apply({
			type: 'addStep',
			content: {
				kind: k.kind,
				method: k.suggestsHandBrew && !view.brew ? 'pourover' : undefined,
				profile:
					k.kind === StepKindName.Shot && fallback
						? { id: fallback.id, name: fallback.name, beanProfile: false }
						: undefined
			}
		});
		adding = false;
		if (res) openStep = res.view.steps.at(-1)?.id ?? null;
	}

	function save(): void {
		if (view.blocksSave) return;
		if (!recipes.putDoc(draft)) {
			toast.error("Couldn't save the recipe");
			return;
		}
		saved = draft;
		guard.release();
		toast.success(`Saved ${title}`);
		onSaved?.(draft);
		onClose();
	}

	let asking = false;
	async function requestClose(): Promise<void> {
		if (asking) return;
		if (dirty && !view.readOnly) {
			asking = true;
			const discard = await confirmDiscardChanges();
			asking = false;
			if (!discard) return;
		}
		guard.release();
		onClose();
	}

	/** The icon picker is open. */
	let pickingIcon = $state(false);
	const method = $derived(view.brew?.method ?? null);
	/** The Icon row's words: the pick's, or Automatic. A name from a newer Crema draws the plain cup and has none. */
	const iconText = $derived(view.icon ? (recipeIconLabel(recipeIcon(view.icon, null).name) ?? 'Not in this version') : 'Automatic');

	/** The share sheet is open, on the recipe as it is stored. */
	let sharing = $state(false);

	async function remove_recipe(): Promise<void> {
		if (!(await confirmAction({ type: 'deleteRecipe' }, confirmText({ type: 'deleteRecipe', content: title })))) return;
		recipes.remove(saved.id);
		guard.release();
		onClose();
	}

	function duplicate(): void {
		const copy = recipes.duplicate(saved.id)?.id ?? recipes.duplicateDoc(saved.id);
		const copyDoc = copy ? recipes.doc(copy) : null;
		if (!copyDoc) {
			toast.error("Couldn't duplicate it");
			return;
		}
		saved = copyDoc;
		draft = copyDoc;
	}

	const nameText = (e: Event): string => (e.currentTarget as HTMLInputElement | HTMLTextAreaElement).value.trim();

	function onKey(e: KeyboardEvent): void {
		// A sheet on top takes its own Escape first.
		if (e.key !== 'Escape' || e.defaultPrevented || openStep || sharing || pickingIcon) return;
		e.preventDefault();
		if (adding) adding = false;
		else void requestClose();
	}

	const machineLine = $derived(
		view.needs.includes(DeviceRole.De1)
			? 'You press each machine step on the DE1; Crema follows along.'
			: `Nothing: you pour by hand. It runs on the device you start it on, with its ${view.weighOn === DeviceRole.DoseScale ? 'dose' : 'cup'} scale.`
	);
</script>

{#snippet favorite(on: boolean, onChange: (on: boolean) => void)}
	<StRow title="Favorite" sub="Favorites lead the picker">
		{#snippet control()}<StToggle {on} label="Favorite" {onChange} />{/snippet}
	</StRow>
{/snippet}

<svelte:window onkeydown={onKey} />

<div class="rde" role="dialog" aria-modal="true" aria-labelledby="rde-title" data-testid="recipe-doc-editor">
	<header class="rde-bar">
		<button class="rde-back" onclick={() => void requestClose()} aria-label="Back"><CaretLeftIcon aria-hidden="true" /> <span>{backLabel}</span></button>
		<div class="rde-bar-title">
			<div id="rde-title" class="rde-bar-name">{title}</div>
			<div class="rde-bar-sub">{isNew ? 'New recipe' : view.readOnly ? 'Built-in · read only' : dirty ? 'Unsaved changes' : 'Saved'}</div>
		</div>
		{#if !view.readOnly}
			<button class="rde-btn rde-cancel" onclick={() => void requestClose()}>Cancel</button>
			<button class="rde-btn rde-primary" onclick={save} disabled={view.blocksSave || !dirty} data-testid="recipe-save">Save</button>
		{/if}
	</header>

	<div class="rde-body">
		<section class="rde-hero">
			<span class="rde-hero-icon">
				<RecipeIcon icon={view.icon} {method} size={72} />
				{#if !view.readOnly}
					<button class="rde-hero-edit" onclick={() => (pickingIcon = true)} aria-label="Change the icon" data-testid="recipe-icon-edit">
						<PencilSimpleIcon aria-hidden="true" />
					</button>
				{/if}
			</span>
			<div class="rde-hero-main">
				<h2 class="rde-hero-name" class:rde-suggested={!view.name}>{title}</h2>
				{#if view.chain.length}
					<div class="rde-chain">{view.chain.map((c) => c.text ?? '').filter(Boolean).join(' · ')}</div>
				{/if}
				<div class="rde-eyebrow">On your machine</div>
				<div class="rde-machine">{machineLine}</div>
			</div>
		</section>

		{#if view.readOnly}
			<div class="rde-readonly">
				A built-in recipe. Duplicate it to make it yours.
				<button class="rde-btn rde-primary" onclick={duplicate}>Duplicate to edit</button>
			</div>
		{/if}

		{#if recipeIssues.length}
			<ul class="rde-issues">
				{#each recipeIssues as issue (issue.code + issue.text)}
					<li data-tier={issue.tier}>{issue.text}</li>
				{/each}
			</ul>
		{/if}

		<fieldset class="rde-fields" disabled={view.readOnly}>
			{#if view.brew}
				{@const b = view.brew}
				<StGroup title="Hand brew" sub="One bed of coffee for every pour">
					<StRow title="Method">
						{#snippet control()}
							<StSelect
								value={b.method}
								options={methods.some((m) => m.id === b.method) ? methods.map((m) => ({ value: m.id, label: m.label })) : [{ value: b.method, label: methodLabel(b.method) }, ...methods.map((m) => ({ value: m.id, label: m.label }))]}
								onChange={(method) => apply({ type: 'setBrew', content: { change: { type: 'method', content: { method } } } })}
							/>
						{/snippet}
					</StRow>
					<StRow title="Coffee" sub="This recipe's. This cup's dose, weighed or typed, beats it.">
						{#snippet control()}
							<StStepper value={b.doseG} unit="g" step={rb.brewDoseG.step} decimals={1} min={rb.brewDoseG.min} max={rb.brewDoseG.max} label="Coffee" onCommit={(g) => apply({ type: 'setBrew', content: { change: { type: 'doseG', content: { g } } } })} />
						{/snippet}
					</StRow>
					<StRow title="Water" sub={b.water.mode === 'ratio' ? `${Math.round(b.waterG)} g for this dose` : `1:${(b.waterG / b.doseG).toFixed(1)}`}>
						{#snippet control()}
							<div class="rde-pair">
								<StSegment
									value={b.water.mode}
									options={[
										{ value: YieldMode.Grams, label: 'g' },
										{ value: YieldMode.Ratio, label: '1:x' }
									]}
									onChange={(mode) => apply({ type: 'setBrew', content: { change: { type: 'waterMode', content: { mode: mode as YieldMode } } } })}
								/>
								{#if b.water.mode === 'grams'}
									<StStepper value={b.water.value} unit="g" step={rb.brewWaterG.step} min={rb.brewWaterG.min} max={rb.brewWaterG.max} label="Water" onCommit={(value) => apply({ type: 'setBrew', content: { change: { type: 'water', content: { water: { mode: 'grams', value } } } } })} />
								{:else}
									<StStepper value={b.water.value} unit="×" step={rb.brewRatio.step} decimals={1} min={rb.brewRatio.min} max={rb.brewRatio.max} label="Ratio" onCommit={(value) => apply({ type: 'setBrew', content: { change: { type: 'water', content: { water: { mode: 'ratio', value } } } } })} />
								{/if}
							</div>
						{/snippet}
					</StRow>
					<StRow title="Temperature" sub="The kettle: for the record, Crema doesn't heat it">
						{#snippet control()}
							<StStepper value={b.tempC ?? 94} unit="°C" step={rb.brewTempC.step} min={rb.brewTempC.min} max={rb.brewTempC.max} label="Temperature" onCommit={(c) => apply({ type: 'setBrew', content: { change: { type: 'tempC', content: { c } } } })} />
						{/snippet}
					</StRow>
					<StRow title="Remove hand brew" sub="The steps stay; their weights stop following a dose">
						{#snippet control()}
							<button class="rde-link" onclick={() => apply({ type: 'removeHandBrew' })}>Remove</button>
						{/snippet}
					</StRow>
				</StGroup>
			{/if}

			<StGroup title="Steps" sub="White numbers belong to this recipe; grey ones say where they come from">
				{#if weighOn}
					<StRow title="Weigh on" sub="For every weight in these steps">
						{#snippet control()}
							<StSegment
								value={weighOn}
								options={[
									{ value: DeviceRole.CupScale, label: 'Brew scale' },
									{ value: DeviceRole.DoseScale, label: 'Dose scale' }
								]}
								onChange={(on) => apply({ type: 'setWeighOn', content: { on: on as DeviceRole } })}
							/>
						{/snippet}
					</StRow>
				{/if}
				<ol class="rde-steps">
					{#each view.steps as step, i (step.id)}
						{@const Icon = stepIcon(step.kind)}
						{@const second = secondLine(step)}
						<li class="rde-step" data-testid="recipe-step">
							<button class="rde-step-main" onclick={() => (openStep = step.id)} aria-label={`Edit ${step.label}`}>
								<span class="rde-tile" data-group={step.group}><Icon aria-hidden="true" /><span class="rde-n">{step.number}</span></span>
								<span class="rde-step-text">
									<span class="rde-step-label" class:rde-suggested={step.labelIsDefault}>{step.label}</span>
									{#if step.primary}<span class="rde-step-primary">{step.primary}</span>{/if}
									{#if second}<span class="rde-step-secondary">{second}</span>{/if}
									{#if step.prep}<span class="rde-step-secondary">Before: {step.prep}</span>{/if}
									{#each step.issues as issue (issue.code + issue.text)}
										<span class="rde-step-issue" data-tier={issue.tier}>{issue.text}</span>
									{/each}
								</span>
								<CaretRightIcon aria-hidden="true" />
							</button>
							<span class="rde-step-tools">
								<button aria-label={`Move ${step.label} up`} disabled={i === 0} onclick={() => move(step, -1)}><ArrowUpIcon aria-hidden="true" /></button>
								<button aria-label={`Move ${step.label} down`} disabled={i === view.steps.length - 1} onclick={() => move(step, 1)}><ArrowDownIcon aria-hidden="true" /></button>
								<button aria-label={`Remove ${step.label}`} onclick={() => remove(step)} data-testid="recipe-step-remove"><TrashIcon aria-hidden="true" /></button>
							</span>
						</li>
					{/each}
				</ol>
				<button class="rde-add" onclick={() => (adding = true)} disabled={!view.addStep.enabled} data-testid="recipe-add-step">
					<PlusIcon aria-hidden="true" /> Add a step
				</button>
				{#if view.addStep.note}<p class="rde-note">{view.addStep.note}</p>{/if}
			</StGroup>

			<StGroup title="Usually with" sub="Loads when you pick this recipe if it can. Never required.">
				<StRow title="Coffee">
					{#snippet control()}
						<StSelect
							value={view.usually.coffeeKey ?? ''}
							options={[
								{ value: '', label: 'Any coffee' },
								...(view.usually.coffeeKey && !coffees.some((c) => c.coffeeKey === view.usually.coffeeKey) ? [{ value: view.usually.coffeeKey, label: view.usually.coffeeName ?? 'A finished coffee' }] : []),
								...coffees.map((c) => ({ value: c.coffeeKey, label: c.roaster ? `${c.name} · ${c.roaster}` : c.name }))
							]}
							onChange={(key) =>
								apply({
									type: 'setUsually',
									content: { coffee: key ? (coffees.find((c) => c.coffeeKey === key) ?? undefined) : undefined, grinderId: view.usually.grinderId }
								})}
						/>
					{/snippet}
				</StRow>
				<StRow title="Grinder">
					{#snippet control()}
						<StSelect
							value={view.usually.grinderId ?? ''}
							options={[{ value: '', label: 'Any grinder' }, ...beans.grinders.map((g) => ({ value: g.id, label: g.name }))]}
							onChange={(id) =>
								apply({
									type: 'setUsually',
									content: {
										coffee: view.usually.coffeeKey ? { coffeeKey: view.usually.coffeeKey, name: view.usually.coffeeName ?? '', roaster: view.usually.roaster } : undefined,
										grinderId: id || undefined
									}
								})}
						/>
					{/snippet}
				</StRow>
			</StGroup>

			{#if grinderRows.length}
				<StGroup title="Grinder settings" sub="Sent to the grinder when you pick this recipe. An empty field uses the bag's.">
					{#each grinderRows as g (g.model)}
						<div class="rde-gs" data-testid="recipe-grinder-settings">
							<div class="rde-gs-text"><span class="st-row-title">{g.name}</span><span class="st-row-sub">{g.state}</span></div>
							{#if g.settable}
								<BagGrindSettings
									settings={g.settings ?? undefined}
									settable={g.settable}
									presetId={g.model}
									presets={g.presets}
									live={g.live}
									label={g.name}
									onChange={(next) => apply({ type: 'setGrinderSettings', content: { model: g.model, settingsJson: next ? JSON.stringify(next) : undefined } })}
								/>
							{:else}
								<div class="rde-gs-kept">
									<span>{g.summary}</span>
									<button class="rde-link" onclick={() => apply({ type: 'setGrinderSettings', content: { model: g.model } })} aria-label={`Clear the settings for ${g.name}`}>Clear</button>
								</div>
							{/if}
						</div>
					{/each}
				</StGroup>
			{/if}

			<StGroup title="Details">
				<StRow title="Name">
					{#snippet control()}
						<input class="rde-in" value={view.name} placeholder={suggested} onchange={(e) => apply({ type: 'setName', content: { name: nameText(e) } })} data-testid="recipe-name" />
					{/snippet}
				</StRow>
				<StRow title="Icon" sub="Shown in the picker, on the strip and in History">
					{#snippet control()}
						<button class="rde-icon-row" onclick={() => (pickingIcon = true)} data-testid="recipe-icon">
							<RecipeIcon icon={view.icon} {method} size={28} />
							{iconText}
							<CaretRightIcon aria-hidden="true" />
						</button>
					{/snippet}
				</StRow>
				<StRow title="For" sub="Who usually drinks it">
					{#snippet control()}
						<input class="rde-in" value={view.details.drinker ?? ''} placeholder="Anyone" onchange={(e) => apply({ type: 'setDetails', content: { drinker: nameText(e) || undefined, notes: view.details.notes } })} />
					{/snippet}
				</StRow>
				{#if !view.readOnly}
					{@render favorite(view.details.pinRank != null, (on) => apply({ type: 'setPinned', content: { rank: on ? recipes.nextPinRank() : undefined } }))}
				{/if}
				<StRow title="Notes">
					{#snippet control()}
						<textarea class="rde-in" rows="3" value={view.details.notes ?? ''} onchange={(e) => apply({ type: 'setDetails', content: { drinker: view.details.drinker, notes: nameText(e) || undefined } })}></textarea>
					{/snippet}
				</StRow>
				{#if view.details.credit}
					<StRow title="Credit" sub={view.details.sourceUrl ?? undefined}>
						{#snippet control()}<span class="rde-ro">{view.details.credit}</span>{/snippet}
					</StRow>
				{/if}
			</StGroup>
		</fieldset>
		{#if view.readOnly}
			<!-- Outside the disabled fields: a built-in can be a favorite without a copy (X108). -->
			<StGroup>
				{@render favorite(recipes.isFavorite(view.id), (on) => recipes.setFavorite(view.id, on))}
			</StGroup>
		{/if}

		<footer class="rde-foot">
			{#if !isNew}
				<button class="rde-btn" onclick={() => (sharing = true)} data-testid="recipe-share">Share…</button>
			{/if}
			{#if !isNew && !view.readOnly}
				<button class="rde-btn rde-danger" onclick={() => void remove_recipe()}>Delete</button>
			{/if}
		</footer>
	</div>
</div>

{#if adding}
	<div class="rde-scrim" onclick={() => (adding = false)} onkeydown={(e) => e.key === 'Escape' && (adding = false)} role="button" tabindex="-1" aria-label="Close"></div>
	<div class="rde-sheet" role="dialog" aria-modal="true" aria-label="Add a step" data-testid="recipe-add-sheet">
		<h3>Add a step</h3>
		<div class="rde-eyebrow">The machine</div>
		<div class="rde-kinds">
			{#each view.addStep.machine as k (k.kind)}
				{@const Icon = stepIcon(k.kind)}
				<button class="rde-kind" onclick={() => addStep(k)}><Icon aria-hidden="true" /> {k.defaultLabel}</button>
			{/each}
		</div>
		<div class="rde-eyebrow">By hand</div>
		<div class="rde-kinds">
			{#each view.addStep.hand as k (k.kind)}
				{@const Icon = stepIcon(k.kind)}
				<button class="rde-kind" onclick={() => addStep(k)}><Icon aria-hidden="true" /> {k.defaultLabel}</button>
			{/each}
		</div>
	</div>
{/if}

{#if openView}
	<RecipeStepSheet
		step={openView}
		profiles={profileStore.all}
		jugs={beans.containers}
		steamTime={steamTimes[openView.id] ?? null}
		readOnly={view.readOnly}
		onField={field(openView.id)}
		onLabel={(label) => openView && apply({ type: 'setStepLabel', content: { id: openView.id, label } })}
		onClose={() => (openStep = null)}
	/>
{/if}

{#if pickingIcon}
	<RecipeIconSheet
		name={title}
		icon={view.icon ?? null}
		{method}
		onPick={(glyph) => apply({ type: 'setIcon', content: { glyph: glyph ?? undefined } })}
		onClose={() => (pickingIcon = false)}
	/>
{/if}

{#if sharing}
	<RecipeShareSheet doc={saved} onClose={() => (sharing = false)} />
{/if}

<style>
	.rde {
		position: fixed;
		inset: 0;
		z-index: 73;
		background: var(--bg-page);
		display: flex;
		flex-direction: column;
	}
	.rde-bar {
		flex: none;
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 10px 16px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.1);
	}
	/* A phone keeps Back and Save: Back asks the same as Cancel. */
	@media (max-width: 560px) {
		.rde-back span,
		.rde-cancel {
			display: none;
		}
	}
	.rde-back {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		background: transparent;
		border: 0;
		color: var(--fg-2);
		cursor: pointer;
		font: inherit;
	}
	.rde-bar-title {
		flex: 1;
		min-width: 0;
		text-align: center;
	}
	.rde-bar-name {
		font-family: var(--font-serif);
		font-size: 18px;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.rde-bar-sub {
		font-size: 11px;
		color: var(--fg-3);
	}
	.rde-btn {
		font: inherit;
		font-size: 14px;
		padding: 8px 16px;
		border-radius: 999px;
		border: 1px solid rgba(var(--tint-rgb), 0.18);
		background: transparent;
		color: var(--fg-1);
		cursor: pointer;
	}
	.rde-btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.rde-primary {
		background: var(--copper-500);
		border-color: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.rde-danger {
		color: var(--danger);
	}
	.rde-body {
		flex: 1;
		overflow-y: auto;
		padding: 16px 16px 96px;
		width: 100%;
		max-width: 720px;
		margin: 0 auto;
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		gap: 18px;
	}
	.rde-hero {
		display: flex;
		gap: 16px;
		padding: 18px;
		border-radius: var(--radius-lg);
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.rde-hero-icon {
		position: relative;
		flex: none;
		align-self: flex-start;
	}
	.rde-hero-edit {
		position: absolute;
		right: -8px;
		bottom: -8px;
		display: grid;
		place-items: center;
		width: 32px;
		height: 32px;
		padding: 0;
		border-radius: 50%;
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		background: var(--bg-surface-2);
		color: var(--fg-1);
		cursor: pointer;
	}
	.rde-icon-row {
		display: inline-flex;
		align-items: center;
		gap: 10px;
		min-height: 40px;
		background: transparent;
		border: 0;
		color: var(--fg-1);
		font: inherit;
		font-size: 14px;
		cursor: pointer;
	}
	.rde-hero-main {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.rde-hero-name {
		margin: 0;
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 26px;
	}
	.rde-suggested {
		color: var(--fg-3);
	}
	.rde-chain {
		font-family: var(--font-mono);
		font-size: 12px;
		color: var(--fg-2);
	}
	.rde-eyebrow {
		margin-top: 8px;
		font-size: 10px;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--fg-3);
	}
	.rde-machine {
		font-size: 13px;
		color: var(--fg-2);
	}
	.rde-readonly {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		padding: 12px 14px;
		border-radius: var(--radius-md, 12px);
		background: rgba(var(--tint-rgb), 0.05);
		font-size: 14px;
	}
	.rde-issues {
		margin: 0;
		padding: 0 0 0 18px;
		font-size: 13px;
		color: var(--warning);
	}
	.rde-issues [data-tier='blocksSave'],
	.rde-step-issue[data-tier='blocksSave'] {
		color: var(--danger);
	}
	.rde-issues [data-tier='info'],
	.rde-step-issue[data-tier='info'] {
		color: var(--fg-3);
	}
	.rde-fields {
		border: 0;
		margin: 0;
		padding: 0;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 18px;
	}
	.rde-pair {
		display: flex;
		align-items: center;
		gap: 8px;
		flex-wrap: wrap;
		justify-content: flex-end;
	}
	.rde-link {
		background: transparent;
		border: 0;
		color: var(--danger);
		cursor: pointer;
		font: inherit;
	}
	.rde-steps {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.rde-step {
		display: flex;
		align-items: center;
		gap: 4px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.rde-step-main {
		flex: 1;
		min-width: 0;
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 12px 6px;
		background: transparent;
		border: 0;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.rde-tile {
		position: relative;
		flex: none;
		display: grid;
		place-items: center;
		width: 38px;
		height: 38px;
		border-radius: var(--radius-sm);
		background: rgba(var(--tint-rgb), 0.08);
		font-size: 19px;
	}
	.rde-tile[data-group='machine'] {
		background: rgba(var(--copper-rgb), 0.16);
	}
	.rde-n {
		position: absolute;
		right: -4px;
		bottom: -4px;
		font-size: 10px;
		min-width: 14px;
		text-align: center;
		border-radius: 7px;
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.2);
	}
	.rde-step-text {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.rde-step-label {
		font-weight: 600;
	}
	.rde-step-primary {
		font-family: var(--font-mono);
		font-size: 13px;
	}
	.rde-step-secondary {
		font-size: 12px;
		color: var(--fg-3);
	}
	.rde-step-issue {
		font-size: 12px;
		color: var(--warning);
	}
	.rde-step-tools {
		display: flex;
		gap: 2px;
	}
	.rde-step-tools button {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		padding: 6px;
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	.rde-step-tools button:disabled {
		opacity: 0.3;
	}
	.rde-add {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		margin: 10px 4px;
		background: transparent;
		border: 1px dashed rgba(var(--tint-rgb), 0.25);
		border-radius: var(--radius-sm);
		color: var(--fg-1);
		padding: 8px 14px;
		cursor: pointer;
		font: inherit;
	}
	.rde-note {
		margin: 0 4px;
		font-size: 12px;
		color: var(--fg-3);
	}
	.rde-gs {
		display: flex;
		flex-wrap: wrap;
		gap: 10px;
		padding: 14px 18px;
	}
	.rde-gs + .rde-gs {
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.rde-gs-text {
		display: flex;
		flex-direction: column;
		gap: 3px;
		flex: 1 1 100%;
	}
	.rde-gs :global(.bgs) {
		padding: 0;
	}
	.rde-gs-kept {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		flex: 1 1 100%;
		color: var(--fg-2);
	}
	.rde-in {
		font: inherit;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-sm);
		padding: 8px 10px;
		width: min(320px, 100%);
		box-sizing: border-box;
	}
	.rde-ro {
		color: var(--fg-2);
	}
	.rde-foot {
		display: flex;
		gap: 10px;
		flex-wrap: wrap;
	}
	.rde-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.55);
		z-index: 76;
	}
	.rde-sheet {
		position: fixed;
		left: 50%;
		bottom: 0;
		transform: translateX(-50%);
		width: min(560px, 100vw);
		box-sizing: border-box;
		padding: 16px 18px 24px;
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-lg) var(--radius-lg) 0 0;
		z-index: 77;
	}
	.rde-sheet h3 {
		margin: 0 0 4px;
		font-size: 17px;
	}
	.rde-kinds {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		margin-top: 6px;
	}
	.rde-kind {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 8px 12px;
		border-radius: var(--radius-sm);
		border: 1px solid rgba(var(--tint-rgb), 0.16);
		background: rgba(var(--tint-rgb), 0.04);
		color: var(--fg-1);
		font: inherit;
		font-size: 14px;
		cursor: pointer;
	}
</style>
