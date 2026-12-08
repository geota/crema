<script lang="ts">
	/**
	 * `BeanDeleteSplit` — the bag delete control: a compact danger split button
	 * (trash + caret) that carries the local-vs-also-remote choice in its menu,
	 * replacing the old confirm/modal flow. Self-contained: it deletes from the
	 * bean store directly and reports back via `onDeleted` so the host can close a
	 * drawer / navigate.
	 *
	 *  - Primary click → delete from this device only.
	 *  - Caret menu → the same, plus "delete on Visualizer too" when the bag is
	 *    uploaded and Visualizer is connected.
	 *
	 * The remote DELETE runs through the shared `bestEffortRemoteDelete` on the
	 * app runtime (Option 3, T-16) — the store stays pure-local; the free-tier
	 * skip + best-effort warn live in that helper.
	 */
	import { getBeanStore } from '#lib/bean/index.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { bestEffortRemoteDelete } from '#lib/visualizer/index.js';
	import { useVisualizerConnection } from '#lib/visualizer/useVisualizerConnection.svelte.js';
	import SplitButton from '#lib/components/shared/SplitButton.svelte';
	import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
	import PhoneOverflowSheet from '#lib/shell/PhoneOverflowSheet.svelte';

	let {
		beanId,
		beanName,
		size = 'sm',
		label,
		onDeleted,
		sheet
	}: {
		beanId: string;
		beanName: string;
		/** `sm` (default) for card action rows; `md` for the editor footer. */
		size?: 'sm' | 'md';
		/** Optional text label (e.g. "Delete bean"); omit for an icon-only button. */
		label?: string;
		onDeleted?: () => void;
		/**
		 * Offer the scopes as a phone sheet instead of the split button (the ⋮
		 * sheet's Delete row). Stay mounted after it closes: a confirm is still
		 * open then, and it reads these props.
		 */
		sheet?: { open: boolean; onClose: () => void };
	} = $props();

	const library = getBeanStore();
	const appCtx = getCremaAppContext();
	const viz = useVisualizerConnection();

	/** The remote option only shows when the bag is on Visualizer + connected. */
	const remoteAvailable = $derived(
		viz.connected && !!library.getBean(beanId)?.visualizerId
	);

	async function run(remote: boolean): Promise<void> {
		const msg = remote
			? `Delete "${beanName}" from this device and Visualizer? This cannot be undone.`
			: `Delete "${beanName}" from this device? This cannot be undone.`;
		if (!(await confirmAction({ type: 'deleteBag' }, { message: msg, confirmLabel: 'Delete' }))) return;
		// Capture the remote id BEFORE the local delete removes the row.
		const visualizerId = remote ? (library.getBean(beanId)?.visualizerId ?? null) : null;
		library.deleteBean(beanId);
		if (visualizerId) void bestEffortRemoteDelete(appCtx().services, [visualizerId]);
		onDeleted?.();
	}

	const items = $derived([
		{
			icon: 'ph-duotone ph-device-mobile',
			title: 'Delete from this device',
			sub: 'Removes the bag locally. Any uploaded Visualizer copy stays.',
			onclick: () => run(false)
		},
		{
			icon: 'ph-duotone ph-cloud-slash',
			title: 'Delete here and on Visualizer',
			sub: remoteAvailable
				? 'Also removes the uploaded copy from Visualizer.'
				: 'Unavailable — this bag is not on Visualizer, or you are signed out.',
			disabled: !remoteAvailable,
			onclick: () => run(true)
		}
	]);
</script>

{#if sheet}
	<PhoneOverflowSheet
		open={sheet.open}
		title="Delete {beanName}"
		items={items.map((i) => ({ ...i, id: i.title, label: i.title, danger: true }))}
		onClose={sheet.onClose}
	/>
{:else}
<SplitButton
	variant="danger"
	{size}
	icon="ph ph-trash"
	{label}
	primaryAriaLabel="Delete {beanName}"
	title="Delete from this device"
	caretAriaLabel="Choose delete scope"
	menuHead="Delete bag"
	onPrimary={() => run(false)}
	{items}
/>
{/if}
