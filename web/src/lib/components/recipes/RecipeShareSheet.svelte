<script lang="ts">
	/**
	 * Share a recipe (recipes-unified §7.3, designs/recipes/model.html screen 2):
	 * pick a format, see what goes in the file, then copy, save or share it.
	 * The formats, what each leaves out and what each holds are the core's; a
	 * format this recipe has no file for is greyed with the reason.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import CoffeeBeanIcon from 'phosphor-svelte/lib/CoffeeBeanIcon';
	import CopyIcon from 'phosphor-svelte/lib/CopyIcon';
	import FunnelIcon from 'phosphor-svelte/lib/FunnelIcon';
	import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
	import MinusCircleIcon from 'phosphor-svelte/lib/MinusCircleIcon';
	import ShareNetworkIcon from 'phosphor-svelte/lib/ShareNetworkIcon';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import { recipeShareFormats, type RecipeDocJson } from '#lib/brew/recipe-doc.js';
	import ProfileSpark from '#lib/components/brew/ProfileSpark.svelte';
	import MethodMark from '#lib/components/brewlog/MethodMark.svelte';
	import ContainerIcon from '#lib/components/containers/ContainerIcon.svelte';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { ContainerShape, ShareItemKind, type ExportPlan, type RecipeShareSheet, type ShareItem } from '#lib/core/crema-core.js';
	import { getProfileStore } from '#lib/profiles/store.svelte.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { downloadBlob } from '#lib/utils/download.js';

	let { doc, onClose }: { doc: RecipeDocJson; onClose: () => void } = $props();

	const uid = $props.id();
	const beans = getBeanStore();
	const profiles = getProfileStore();
	const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

	const made = $derived.by((): { sheet: RecipeShareSheet | null; error: string | null } => {
		try {
			return { sheet: recipeShareFormats(doc), error: null };
		} catch (e) {
			return { sheet: null, error: message(e) };
		}
	});
	let picked = $state('crema');
	const chosen = $derived(made.sheet?.formats.find((f) => f.format === picked) ?? null);
	const file = $derived(chosen?.file ?? null);
	const method = $derived((doc.brew as { method?: string } | null | undefined)?.method ?? 'espresso');

	const asFile = (f: ExportPlan): File => new File([f.text], f.fileName, { type: 'application/json' });
	/** The browser can hand this file to another app. Many refuse a .json. */
	const canShare = $derived(
		file !== null && typeof navigator.share === 'function' && navigator.canShare?.({ files: [asFile(file)] }) === true
	);

	const segments = (item: ShareItem) => (item.id ? profiles.get(item.id)?.segments : undefined) ?? [];
	const shape = (item: ShareItem): ContainerShape => beans.containers.find((c) => c.id === item.id)?.shape ?? ContainerShape.Cup;

	let copied = $state(false);
	async function copy(): Promise<void> {
		if (!file) return;
		const { text } = file;
		try {
			await navigator.clipboard.writeText(text);
			copied = file?.text === text;
		} catch {
			toast.error("Couldn't copy it. Save the file instead.");
		}
	}

	function save(): void {
		if (!file) return;
		downloadBlob(file.fileName, new Blob([file.text], { type: 'application/json' }));
		onClose();
	}

	async function share(): Promise<void> {
		if (!file) return;
		try {
			await navigator.share({ files: [asFile(file)], title: file.fileName });
			onClose();
		} catch (e) {
			// The person closed the system's sheet: stay here.
			if (e instanceof DOMException && e.name === 'AbortError') return;
			toast.error("Couldn't share it. Save the file instead.");
		}
	}
</script>

{#snippet foot()}
	<div class="sh-foot">
		<button type="button" class="st-btn" onclick={() => void copy()} disabled={!file} data-testid="share-copy">
			{#if copied}<CheckIcon aria-hidden="true" />{:else}<CopyIcon aria-hidden="true" />{/if}
			<span aria-live="polite">{copied ? 'Copied' : 'Copy'}</span>
		</button>
		<span class="sh-right">
			<button type="button" class={['st-btn', canShare ? 'st-btn-secondary' : 'st-btn-primary']} onclick={save} disabled={!file} data-testid="share-save">
				Save file
			</button>
			{#if canShare}
				<button type="button" class="st-btn st-btn-primary" onclick={() => void share()} data-testid="share-system">
					<ShareNetworkIcon aria-hidden="true" /> Share…
				</button>
			{/if}
		</span>
	</div>
{/snippet}

<PhoneSheet open {onClose} title={`Share ${String(doc.name || 'recipe')}`} dialog={!phoneLayout.current} {foot}>
	<div class="sh" data-testid="recipe-share-sheet">
		{#if made.sheet}
			<div class="sh-head" id="{uid}-format">Format</div>
			<div class="sh-rows" role="radiogroup" aria-labelledby="{uid}-format">
				{#each made.sheet.formats as f (f.format)}
					<label class="sh-row sh-format" class:is-off={!f.file} data-testid="share-format">
						<input
							type="radio"
							name="{uid}-format"
							value={f.format}
							bind:group={picked}
							onchange={() => (copied = false)}
							disabled={!f.file}
						/>
						<span>
							<span class="sh-title">{f.label}</span>
							<span class="sh-sub">{f.detail}</span>
						</span>
					</label>
				{/each}
			</div>
			{#if chosen && file}
				<div class="sh-head">In the file <span class="sh-file" data-testid="share-file">{file.fileName}</span></div>
				<ul class="sh-rows">
					{#each chosen.contents as item, i (i)}
						<li class={['sh-row sh-item', item.kind === ShareItemKind.LeftOut && 'is-out']} data-testid="share-item">
							<span class="sh-icon">
								{#if item.kind === ShareItemKind.Recipe}
									<MethodMark {method} size={18} />
								{:else if item.kind === ShareItemKind.Profile}
									<span class="sh-spark"><ProfileSpark segments={segments(item)} /></span>
								{:else if item.kind === ShareItemKind.Coffee}
									<CoffeeBeanIcon aria-hidden="true" />
								{:else if item.kind === ShareItemKind.Container}
									<ContainerIcon shape={shape(item)} />
								{:else if item.kind === ShareItemKind.LeftOut}
									<MinusCircleIcon aria-hidden="true" />
								{:else}
									<FunnelIcon aria-hidden="true" />
								{/if}
							</span>
							<span class="sh-name">{item.title}</span>
							<span class="sh-how">{item.detail}</span>
						</li>
					{/each}
				</ul>
			{/if}
			{#if made.sheet.note}
				<p class="sh-note" data-testid="share-note"><InfoIcon aria-hidden="true" /><span>{made.sheet.note}</span></p>
			{/if}
		{:else}
			<p class="sh-error" role="alert">This recipe can't be shared: {made.error}</p>
		{/if}
	</div>
</PhoneSheet>

<style>
	.sh {
		display: flex;
		flex-direction: column;
		gap: 8px;
		font-family: var(--font-sans);
		color: var(--fg-1);
	}
	.sh-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 2px 10px;
		font-size: 13px;
		font-weight: 600;
	}
	.sh-rows + .sh-head {
		margin-top: 8px;
	}
	.sh-file {
		font-family: var(--font-mono);
		font-size: 11px;
		font-weight: 400;
		color: var(--fg-3);
		overflow-wrap: anywhere;
	}
	.sh-rows {
		margin: 0;
		padding: 0;
		list-style: none;
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-md);
		background: rgba(var(--tint-rgb), 0.03);
	}
	.sh-row {
		display: grid;
		align-items: center;
		gap: 12px;
		padding: 11px 16px;
	}
	.sh-row + .sh-row {
		border-top: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.sh-format {
		grid-template-columns: 20px 1fr;
		min-height: 44px;
		box-sizing: border-box;
		cursor: pointer;
	}
	.sh-format.is-off {
		cursor: default;
		color: var(--fg-muted);
	}
	.sh-format input {
		width: 18px;
		height: 18px;
		margin: 0;
		accent-color: var(--copper-500);
	}
	.sh-title,
	.sh-sub {
		display: block;
	}
	.sh-title {
		font-size: 13.5px;
		font-weight: 600;
	}
	.sh-sub {
		margin-top: 2px;
		font-size: 12px;
		line-height: 1.4;
		color: var(--fg-3);
	}
	.is-off .sh-sub {
		color: inherit;
	}
	.sh-item {
		grid-template-columns: 30px 1fr auto;
	}
	.sh-icon {
		display: flex;
		align-items: center;
		justify-content: center;
		font-size: 18px;
		color: var(--fg-2);
	}
	.sh-spark {
		width: 28px;
		height: 15px;
	}
	.sh-name {
		min-width: 0;
		font-size: 13px;
		font-weight: 500;
		overflow-wrap: anywhere;
	}
	.sh-how {
		max-width: 170px;
		font-size: 11.5px;
		text-align: right;
		color: var(--fg-3);
	}
	/* What is left out can be a long list. */
	.sh-item.is-out {
		grid-template-columns: 30px auto 1fr;
	}
	.is-out .sh-how {
		max-width: none;
	}
	.sh-note {
		display: flex;
		gap: 10px;
		margin: 4px 0 0;
		padding: 10px 12px;
		border-radius: 12px;
		font-size: 12.5px;
		line-height: 1.45;
		color: var(--fg-2);
		background: rgba(var(--tint-rgb), 0.05);
	}
	.sh-note :global(svg) {
		flex: none;
		margin-top: 2px;
		color: var(--fg-3);
	}
	.sh-error {
		margin: 0;
		color: var(--danger);
	}
	.sh-foot,
	.sh-right {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.sh-foot {
		justify-content: space-between;
	}
	.sh-foot .st-btn {
		min-height: 40px;
		font-size: 13px;
	}
	.sh-foot .st-btn:not(.st-btn-primary, .st-btn-secondary) {
		background: transparent;
		color: var(--fg-2);
	}
	.sh-foot .st-btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
</style>
