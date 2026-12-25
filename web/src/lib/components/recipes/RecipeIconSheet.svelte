<script lang="ts">
	/**
	 * The icon picker (#1378, designs/recipes/icons.html screen 2): Automatic
	 * first, then the core's cups, brewers and glyphs, and a preview at the
	 * sizes it is used at. A pick applies at once; Automatic clears it.
	 */
	import { recipeIconGroups } from '#lib/brew/recipe-icon.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import RecipeIcon from './RecipeIcon.svelte';

	let {
		name,
		icon,
		method,
		onPick,
		onClose
	}: {
		/** The recipe's name, for the sheet's title. */
		name: string;
		/** The picked icon; null = Automatic. */
		icon: string | null;
		/** The hand brew's method, if it has one. */
		method: string | null;
		onPick: (icon: string | null) => void;
		onClose: () => void;
	} = $props();

	const uid = $props.id();
</script>

{#snippet foot()}
	<div class="ip-foot"><button type="button" class="st-btn st-btn-primary" onclick={onClose} data-testid="icon-done">Done</button></div>
{/snippet}

<PhoneSheet open {onClose} title="Icon" subtitle={`for ${name}`} dialog={!phoneLayout.current} {foot}>
	<div class="ip" role="radiogroup" aria-label="Icon" data-testid="recipe-icon-sheet">
		<label class="ip-opt ip-auto">
			<input type="radio" name="{uid}-icon" checked={icon === null} onchange={() => onPick(null)} data-testid="icon-auto" />
			<RecipeIcon {method} size={56} />
			<span>
				<span class="ip-title">Automatic</span>
				<span class="ip-sub">
					{method
						? `From the hand brew's method (${methodLabel(method)}). It follows the method when you change it.`
						: 'A cup. With a hand brew, it follows the method.'}
				</span>
			</span>
		</label>
		{#each recipeIconGroups() as g (g.title)}
			<div class="ip-head"><span class="ip-title">{g.title}</span><span class="ip-sub">{g.sub}</span></div>
			<div class="ip-grid">
				{#each g.icons as c (c.name)}
					<label class="ip-opt">
						<input type="radio" name="{uid}-icon" checked={icon === c.name} onchange={() => onPick(c.name)} data-testid="icon-{c.name}" />
						<RecipeIcon icon={c.name} size={34} />
						<span>{c.label}</span>
					</label>
				{/each}
			</div>
		{/each}
		<div class="ip-preview">
			<span>In the picker <RecipeIcon {icon} {method} size={32} /></span>
			<span>On the strip <RecipeIcon {icon} {method} size={26} /></span>
			<span>In History <RecipeIcon {icon} {method} size={28} /></span>
		</div>
	</div>
</PhoneSheet>

<style>
	.ip {
		display: flex;
		flex-direction: column;
		gap: 12px;
		font-family: var(--font-sans);
		color: var(--fg-1);
	}
	.ip-title,
	.ip-sub {
		display: block;
	}
	.ip-title {
		font-size: 14px;
		font-weight: 600;
	}
	.ip-sub {
		margin-top: 2px;
		font-size: 11.5px;
		line-height: 1.4;
		color: var(--fg-3);
	}
	.ip-head {
		margin-top: 6px;
	}
	.ip-grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(76px, 1fr));
		gap: 8px;
	}
	.ip-opt {
		position: relative;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 6px;
		padding: 10px 4px 8px;
		border: 1px solid rgba(var(--tint-rgb), 0.07);
		border-radius: 14px;
		font-size: 11px;
		line-height: 1.2;
		text-align: center;
		color: var(--fg-3);
		cursor: pointer;
	}
	.ip-auto {
		flex-direction: row;
		gap: 14px;
		padding: 12px 14px;
		border-radius: 16px;
		text-align: left;
		color: inherit;
	}
	/* The radio covers its tile, unseen: the border is its mark. */
	.ip-opt input {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		margin: 0;
		opacity: 0;
		cursor: pointer;
	}
	.ip-opt:has(input:checked) {
		border-color: var(--copper-500);
		box-shadow: inset 0 0 0 1px var(--copper-500);
		color: var(--fg-1);
	}
	.ip-opt:has(input:focus-visible) {
		outline: 2px solid var(--fg-1);
		outline-offset: 2px;
	}
	.ip-preview {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 18px;
		padding: 10px 14px;
		border-radius: 14px;
		font-size: 11px;
		color: var(--fg-3);
		background: rgba(var(--tint-rgb), 0.035);
	}
	.ip-preview span {
		display: inline-flex;
		align-items: center;
		gap: 8px;
	}
	.ip-foot {
		display: flex;
		justify-content: flex-end;
	}
	.ip-foot .st-btn {
		min-height: 40px;
	}
</style>
