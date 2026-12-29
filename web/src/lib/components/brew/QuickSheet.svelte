<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import BookmarkSimpleIcon from 'phosphor-svelte/lib/BookmarkSimpleIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	/**
	 * `QuickSheet` — the docked Quick Sheet, variant G, ported from the
	 * `variant === 'g'` path of `WebQDashV2` in `web-dashboard-v2.jsx`.
	 *
	 * Header (serif title, Save / Reset / Close — no profile chip; the profile
	 * already sits in the dash header), the unified `FavoritesStrip` (pinned
	 * profiles **and** pinned beans, shared search across both), the one-row
	 * six-card body (Dose|Grind · Yield · Brew Temp · Steam · Hot Water ·
	 * Pre-Infuse|Flush), and the footer (just the two mini-toggles — the big
	 * Start button lives on the dash-foot, which stays visible behind the sheet).
	 *
	 * The brew-control surface drives the real DE1: the steppers edit the live
	 * Quick-Sheet params and the dash-foot Start button runs / stops an actual
	 * shot through the orchestrator (`app.startShot` / `app.stopShot`).
	 */
	import type { BrewParamState } from './brew-params.svelte';
	import type { CremaProfile } from '#lib/profiles/index.js';
	import type { Bean, Roaster } from '#lib/bean/index.js';
	import FavoritesStrip from './FavoritesStrip.svelte';
	import DoseGrindStepper from './DoseGrindStepper.svelte';
	import type { GrindView } from '#lib/brew/grind-view.js';
	import type { DoseAction, DoseStepperView } from '#lib/brew/dose-brew.js';
	import YieldRatioStepper from './YieldRatioStepper.svelte';
	import BrewTempStepper from './BrewTempStepper.svelte';
	import SteamStepper from './SteamStepper.svelte';
	import type { CupSteam } from '#lib/steam/cup-steam.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
	import WaterStepper from './WaterStepper.svelte';
	import PreinfFlushStepper from './PreinfFlushStepper.svelte';
	import RecipeSheetLine from './RecipeSheetLine.svelte';
	import type { RecipeSheet } from './recipe-sheet.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { CHANNEL_GROUPS } from './channel-groups';
	import { restoreFocus, trapTab } from '#lib/a11y/focus.js';

	const settings = getSettingsStore();
	const prefs = $derived(settings.current);

	let {
		params,
		pinnedProfiles,
		selectedProfileId,
		pinnedBeans,
		roasters,
		activeBeanId,
		open,
		onSelectFavorite,
		profileLock = null,
		onSelectBean,
		onClose,
		onToggleAutoTare,
		onToggleStopOnWeight,
		yieldTargetOn,
		onToggleYieldTarget,
		onSave,
		saveEnabled = false,
		saveIncludesGrind = false,
		saveLabel = 'Save',
		grindInfo = null,
		doseInfo = null,
		onDoseAction,
		onSaveAsNew,
		onSaveToProfile,
		onToggleSteamEco,
		steamCup = null,
		recipe = null
	}: {
		/** The shared Quick Sheet parameter store. */
		params: BrewParamState;
		/** The pinned profiles shown as favorite chips. */
		pinnedProfiles: readonly CremaProfile[];
		/** The active profile's id (the highlighted chip), or `null`. */
		selectedProfileId: string | null;
		/** The pinned beans (favourite && !archived) shown as favourite chips. */
		pinnedBeans: readonly Bean[];
		/** The roaster directory — drives each bean chip's mark + tone. */
		roasters: readonly Roaster[];
		/** The active bean's id (the highlighted chip), or `null`. */
		activeBeanId: string | null;
		/** Whether the sheet is docked open; when false it slides away. */
		open: boolean;
		/** Called when a favorite profile chip is picked. */
		onSelectFavorite: (profile: CremaProfile) => void;
		/** The pick lock's note while a shot or guided brew holds the profile: the chips are disabled. */
		profileLock?: string | null;
		/** Called when a favourite bean chip is picked. */
		onSelectBean: (bean: Bean) => void;
		/** Called to dismiss the sheet (Close button or scrim tap). */
		onClose: () => void;
		/**
		 * Toggle the global "auto-tare on shot start" preference. The
		 * parent owns the `settings.set(...)` + `app.applyAutoTare(...)`
		 * pair so the side-effect at the action site is one call from
		 * the parent's POV. The QC pill is purely a view onto
		 * `Settings.autoTareOnShotStart`.
		 */
		onToggleAutoTare: (enabled: boolean) => void;
		/** Toggle the global "stop on weight" preference. Same pattern. */
		onToggleStopOnWeight: (enabled: boolean) => void;
		/**
		 * Whether the per-shot weight target is engaged. The Yield card's
		 * label dot renders lit when `true`. The parent owns the state
		 * (so it can reset on profile change) and pushes to the core when
		 * the user toggles via {@link onToggleYieldTarget}.
		 */
		yieldTargetOn: boolean;
		/** Toggle the per-shot weight target on/off (yield card dot). */
		onToggleYieldTarget: () => void;
		/**
		 * Save the current QC dial values + active profile as a new
		 * custom profile. The parent prompts for a name and clones via
		 * the ProfileStore. `undefined` when no active profile (the
		 * button is hidden in that case).
		 */
		/** Save: each changed part to its owner (`#lib/brew/quick-save.js`). */
		onSave?: () => void;
		/** Save has something to write; off otherwise. */
		saveEnabled?: boolean;
		/** Save would include the grind (#488): a copper dot on the button. */
		saveIncludesGrind?: boolean;
		/** Save's label, naming where it writes (the core's `QuickSavePlan.label`). */
		saveLabel?: string;
		/** The active grinder's scale and the unsaved-grind marker (#488). */
		grindInfo?: GrindView | null;
		/** The dose scale's extras on the Dose stepper (#666). */
		doseInfo?: DoseStepperView | null;
		onDoseAction?: (kind: DoseAction) => void;
		/** "Save as new…": set when Save would update a custom profile in place. */
		onSaveAsNew?: () => void;
		/** The armed recipe's Save, to the profile instead (#1390); absent = not offered. */
		onSaveToProfile?: () => void;
		/**
		 * Toggle steam eco mode. Parent owns the `settings.set` +
		 * `app.applySteamEcoMode` pair so the BLE write fires at the
		 * action site.
		 */
		onToggleSteamEco: (enabled: boolean) => void;
		/** The recipe's Steam step the Steam card sets for this cup (#1207). */
		steamCup?: CupSteam | null;
		/** The recipe on Brew, when the sheet sets its one shot (X91); null for a profile. */
		recipe?: RecipeSheet | null;
	} = $props();

	const showSteam = $derived(!recipe || steamCup !== null);

	const p = $derived(params.current);
	/** Quick Controls makes way for the calibration sheet (#848). */
	function calibrateSteam(): void {
		onClose();
		void getSteamMilkStore().openSheet();
	}

	/*
	 * Dialog behaviour (cohort review 07 #2, #3). While closed the sheet and
	 * its scrim are `inert`: out of the tab order and the accessibility tree,
	 * so Tab can no longer land on an off-screen control and scroll the
	 * dashboard. While open the panel is a modal dialog: focus moves into it,
	 * Tab / Shift+Tab stay inside, Escape closes it, and focus returns to
	 * whatever opened it (the Quick Controls pill).
	 */
	const titleId = $props.id();
	let panelEl = $state<HTMLDivElement>();
	let opener: Element | null = null;

	$effect(() => {
		if (!open) return;
		opener = document.activeElement;
		// The panel itself takes focus (not the first control): on a touch
		// tablet focusing the search field would pop the soft keyboard, and
		// the first header buttons are Save / Reset. Tab reaches them next.
		panelEl?.focus({ preventScroll: true });
		return () => {
			const el = opener;
			opener = null;
			// Only take focus back if it is still inside the (now inert) sheet
			// or was dropped to <body>; never steal it from where the user went.
			const active = document.activeElement;
			if (active == null || active === document.body || panelEl?.contains(active)) {
				restoreFocus(el);
			}
		};
	});

	function onPanelKeydown(e: KeyboardEvent): void {
		if (e.key === 'Escape') {
			e.preventDefault();
			e.stopPropagation();
			onClose();
			return;
		}
		if (panelEl) trapTab(e, panelEl);
	}
</script>

<!-- The scrim dims the dashboard behind the open sheet; tapping it — or the
     header's Close — dismisses the sheet. When closed both slide / fade away
     (the CSS base state) and the dashboard's QuickPill brings it back. -->
<!-- The scrim is a pointer-only dismiss target: keyboard users close with
     Escape or the header's Close, so it stays out of the tab order and the
     accessibility tree (it would otherwise be a full-screen unlabeled stop). -->
<button
	type="button"
	class="qsheet-scrim"
	class:is-open={open}
	tabindex="-1"
	aria-hidden="true"
	inert={!open}
	onclick={onClose}
></button>
<div
	bind:this={panelEl}
	class="qsheet is-v2 is-onerow"
	class:is-open={open}
	role="dialog"
	aria-modal={open}
	aria-labelledby={titleId}
	tabindex="-1"
	inert={!open}
	onkeydown={onPanelKeydown}
>
	<div class="qsheet-v2-head">
		<div class="qsheet-v2-title-block">
			<h2 class="qsheet-v2-title" id={titleId}>Quick Controls</h2>
		</div>
		<div class="qsheet-v2-actions">
			{#if onSaveAsNew}
				<button class="qsheet-cta" onclick={onSaveAsNew}>Save as new…</button>
			{/if}
			{#if onSaveToProfile}
				<button class="qsheet-cta" onclick={onSaveToProfile}>Save to profile instead…</button>
			{/if}
			{#if onSave}
				<button class="qsheet-cta" onclick={onSave} disabled={!saveEnabled}>
					<BookmarkSimpleIcon aria-hidden="true" /> {saveLabel}{#if saveIncludesGrind}<span class="qsave-dot" aria-hidden="true"></span><span class="qsave-sr">, includes the grind</span>{/if}
				</button>
			{/if}
			<button class="qsheet-cta" onclick={() => params.reset()}>
				<ArrowCounterClockwiseIcon aria-hidden="true" /> Reset
			</button>
			<button class="qsheet-cta" onclick={onClose}>
				<XIcon aria-hidden="true" /> Close
			</button>
		</div>
	</div>

	<FavoritesStrip
		profiles={recipe ? null : pinnedProfiles}
		selectedProfileId={selectedProfileId}
		onSelectProfile={onSelectFavorite}
		{profileLock}
		beans={pinnedBeans}
		{roasters}
		{activeBeanId}
		{onSelectBean}
	/>

	<div class={['qsheet-g-grid', !recipe ? 'is-six' : showSteam ? 'is-five' : 'is-four']}>
		<DoseGrindStepper {params} grind={grindInfo} dose={doseInfo} {onDoseAction} shot={recipe?.shot} />
		<YieldRatioStepper {params} dotOn={yieldTargetOn} onDot={recipe ? undefined : onToggleYieldTarget} />
		<BrewTempStepper {params} of={recipe ? 'recipe' : 'profile'} />
		{#if showSteam}<SteamStepper {params} onCalibrate={calibrateSteam} cup={steamCup} />{/if}
		{#if !recipe}<WaterStepper {params} />{/if}
		<PreinfFlushStepper {params} />
	</div>
	{#if recipe}<div class="qsheet-recipe"><RecipeSheetLine {recipe} /></div>{/if}

	<div class="qsheet-foot">
		<!-- "Chart" strip — 4 channel groups, each with its Phosphor icon,
		     channel colour, and primary/secondary checkboxes. Thin vertical
		     hairlines between groups so the eye groups them as pairs. State
		     persists to the Settings bundle. -->
		<div class="qsheet-chart">
			<span class="qsheet-chart-lead">Chart</span>
			{#each CHANNEL_GROUPS as g, idx (g.icon)}
				{@const on1 = prefs[g.primary.key] as boolean}
				{@const on2 = prefs[g.secondary.key] as boolean}
				{#if idx > 0}<span class="qsheet-chart-div" aria-hidden="true"></span>{/if}
				<div class="qsheet-chart-group">
					<Icon
						cls={'ph-duotone ph-' + g.icon}
						style="font-size:14px;color:{g.color}"
						aria-hidden="true"
					 />
					<label class="qsheet-ch-tog">
						<button
							type="button"
							class="qmini-tog"
							class:on={on1}
							style={on1 ? `background:${g.primary.color}` : undefined}
							onclick={() => settings.set(g.primary.key, !on1)}
							aria-pressed={on1}
							aria-label={g.primary.label}
						></button>
						<span>{g.primary.label}</span>
					</label>
					<label class="qsheet-ch-tog">
						<button
							type="button"
							class="qmini-tog"
							class:on={on2}
							style={on2 ? `background:${g.secondary.color}` : undefined}
							onclick={() => settings.set(g.secondary.key, !on2)}
							aria-pressed={on2}
							aria-label={g.secondary.label}
						></button>
						<span>{g.secondary.label}</span>
					</label>
				</div>
			{/each}
		</div>

		<div class="qsheet-toggles">
			<!-- Brew-behaviour toggles — mirror the Settings → Brew defaults
			     → Shot behaviour rows so the user can flip them mid-flow
			     without opening the Settings page. All bound to the same
			     `SettingsStore` fields (single source of truth). -->
			<label class="qsheet-tog">
				<button
					class="qmini-tog"
					class:on={prefs.stopOnWeight}
					onclick={() => onToggleStopOnWeight(!prefs.stopOnWeight)}
					aria-pressed={prefs.stopOnWeight}
					aria-label="Stop on weight"
				></button>
				<span>Stop on weight</span>
			</label>
			<label class="qsheet-tog">
				<button
					class="qmini-tog"
					class:on={prefs.autoTareOnShotStart}
					onclick={() => onToggleAutoTare(!prefs.autoTareOnShotStart)}
					aria-pressed={prefs.autoTareOnShotStart}
					aria-label="Auto-tare"
				></button>
				<span>Auto-tare</span>
			</label>
			<label class="qsheet-tog">
				<button
					class="qmini-tog"
					class:on={prefs.groupFlushBeforeShot}
					onclick={() => settings.set('groupFlushBeforeShot', !prefs.groupFlushBeforeShot)}
					aria-pressed={prefs.groupFlushBeforeShot}
					aria-label="Pre-flush"
				></button>
				<span>Pre-flush</span>
			</label>
			<label class="qsheet-tog">
				<button
					class="qmini-tog"
					class:on={prefs.autoPurgeAfterSteam}
					onclick={() => settings.set('autoPurgeAfterSteam', !prefs.autoPurgeAfterSteam)}
					aria-pressed={prefs.autoPurgeAfterSteam}
					aria-label="Steam purge"
				></button>
				<span>Steam purge</span>
			</label>
			<label class="qsheet-tog">
				<button
					class="qmini-tog"
					class:on={prefs.steamEcoMode}
					onclick={() => onToggleSteamEco(!prefs.steamEcoMode)}
					aria-pressed={prefs.steamEcoMode}
					aria-label="Steam eco"
				></button>
				<span>Steam eco</span>
			</label>
		</div>
	</div>
</div>

<style>
	.qsave-sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		white-space: nowrap;
	}
	.qsave-dot {
		display: inline-block;
		width: 7px;
		height: 7px;
		margin-left: 6px;
		border-radius: 50%;
		background: var(--copper-500, #c7763b);
		vertical-align: middle;
	}
	.qsheet-recipe {
		margin-top: 12px;
	}
	/* "Chart" strip in the foot — 4 channel groups (icon + 2 checkboxes
	   each) with vertical hairline dividers. Sits on the left of the foot
	   row; the existing stop-on-weight / auto-tare toggles sit on the
	   right (already styled by the shared `.qsheet-foot` rules). */
	.qsheet-chart {
		display: inline-flex;
		align-items: center;
		gap: 12px;
		flex-wrap: wrap;
	}
	.qsheet-chart-lead {
		font-family: var(--font-sans);
		font-size: 9px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps, 0.06em);
		text-transform: uppercase;
		color: var(--fg-muted);
	}
	.qsheet-chart-div {
		display: inline-block;
		width: 1px;
		height: 18px;
		background: rgba(var(--tint-rgb), 0.12);
	}
	.qsheet-chart-group {
		display: inline-flex;
		align-items: center;
		gap: 10px;
	}
	/* One channel-toggle row — the pill switch (existing .qmini-tog) plus
	   its label. Mirrors the Stop-on-weight / Auto-tare toggles on the
	   same foot row so the chart toggles read as the same affordance. */
	.qsheet-ch-tog {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-family: var(--font-sans);
		font-size: 11px;
		color: rgba(var(--tint-rgb), 0.72);
		cursor: pointer;
	}
</style>
