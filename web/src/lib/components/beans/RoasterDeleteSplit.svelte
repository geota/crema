<script lang="ts">
	/**
	 * `RoasterDeleteSplit` — the roaster delete control, a compact danger split
	 * button (trash + caret) replacing the old `RoasterDeleteDialog`.
	 *
	 * Roaster delete has two orthogonal axes, both surfaced in the menu:
	 *  - **detach vs cascade** — keep the linked bags (clear their roaster) or
	 *    delete them too (only relevant when bags link here);
	 *  - **local vs also-remote** — also delete the uploaded Visualizer copies.
	 *
	 * The primary click is the safe default: detach + local (or plain local
	 * delete when nothing links here). Self-contained: deletes from the bean
	 * store directly and reports via `onDeleted`. Remote DELETEs run through the
	 * shared `bestEffortRemoteDelete` on the app runtime (Option 3, T-16); the
	 * store stays pure-local, and the free-tier skip + best-effort warn (plus
	 * the bags-before-roaster order) live in that helper.
	 */
	import { getBeanStore } from '#lib/bean/index.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { bestEffortRemoteDelete } from '#lib/visualizer/index.js';
	import { useVisualizerConnection } from '#lib/visualizer/useVisualizerConnection.svelte.js';
	import SplitButton from '#lib/components/shared/SplitButton.svelte';
	import { confirmAction } from '#lib/components/shared/confirm-dialog.svelte.js';
	import PhoneOverflowSheet from '#lib/shell/PhoneOverflowSheet.svelte';

	let {
		roasterId,
		roasterName,
		linkedBeanCount,
		size = 'sm',
		label,
		onDeleted,
		sheet
	}: {
		roasterId: string;
		roasterName: string;
		linkedBeanCount: number;
		size?: 'sm' | 'md';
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

	/**
	 * Remote is meaningful when connected AND something here is on Visualizer —
	 * the roaster itself, or (for the cascade) one of its linked bags.
	 */
	const remoteAvailable = $derived(
		viz.connected &&
			(!!library.getRoaster(roasterId)?.visualizerId ||
				library.beans.some((b) => b.roasterId === roasterId && !!b.visualizerId))
	);

	const beansLabel = $derived(`${linkedBeanCount} bag${linkedBeanCount === 1 ? '' : 's'}`);

	async function detach(remote: boolean): Promise<void> {
		const msg = remote
			? `Delete "${roasterName}" (and its Visualizer copy)? Linked bags are kept and detached.`
			: `Delete "${roasterName}" from this device? Linked bags are kept and detached.`;
		if (!(await confirmAction({ type: 'deleteRoaster' }, { message: msg, confirmLabel: 'Delete' }))) return;
		// Detach deletes only the roaster remotely; bags are kept. The store
		// deletes by the core's plan (`plan_roaster_delete`): a roaster on
		// Visualizer stays as a tombstone, and "from this device only" leaves
		// its bags filed under it, so Visualizer's bags keep their roaster.
		const plan = library.deleteRoaster(roasterId, { localOnly: !remote });
		if (remote && plan) {
			void bestEffortRemoteDelete(appCtx().services, plan.remoteBeanIds, plan.remoteRoasterId ?? null);
		}
		onDeleted?.();
	}
	async function cascade(remote: boolean): Promise<void> {
		const msg = remote
			? `Delete "${roasterName}" and its ${beansLabel}, here and on Visualizer? This cannot be undone.`
			: `Delete "${roasterName}" and its ${beansLabel} from this device? This cannot be undone.`;
		if (!(await confirmAction({ type: 'deleteRoaster' }, { message: msg, confirmLabel: 'Delete' }))) return;
		// The store deletes by the core's plan (`plan_roaster_delete`), taken
		// before the rows go: the roaster's + every synced linked bag's remote
		// id, and the active-bag pointer afterwards. Then the remote DELETEs.
		const plan = library.deleteRoasterAndBeans(roasterId, { localOnly: !remote });
		if (remote && plan) {
			void bestEffortRemoteDelete(appCtx().services, plan.remoteBeanIds, plan.remoteRoasterId ?? null);
		}
		onDeleted?.();
	}

	type Item = {
		icon: string;
		title: string;
		sub: string;
		disabled?: boolean;
		onclick: () => void;
	};

	const items = $derived.by<Item[]>(() => {
		if (linkedBeanCount === 0) {
			// Nothing to cascade — just the local/remote scope choice.
			return [
				{
					icon: 'ph-duotone ph-device-mobile',
					title: 'Delete from this device',
					sub: 'Removes the roaster locally. Any Visualizer copy stays.',
					onclick: () => detach(false)
				},
				{
					icon: 'ph-duotone ph-cloud-slash',
					title: 'Delete here and on Visualizer',
					sub: remoteAvailable
						? 'Also removes the uploaded copy from Visualizer.'
						: 'Unavailable — not on Visualizer, or signed out.',
					disabled: !remoteAvailable,
					onclick: () => detach(true)
				}
			];
		}
		// Linked bags exist — offer detach vs cascade, each in local/remote scope.
		return [
			{
				icon: 'ph-duotone ph-link-break',
				title: `Detach ${beansLabel}, delete roaster`,
				sub: `Keeps the ${beansLabel} (shown as "No roaster"); removes the roaster locally.`,
				onclick: () => detach(false)
			},
			{
				icon: 'ph-duotone ph-cloud-slash',
				title: `Detach ${beansLabel}, delete roaster + Visualizer`,
				sub: remoteAvailable
					? 'Detaches the bags; removes the roaster locally and on Visualizer.'
					: 'Unavailable — not on Visualizer, or signed out.',
				disabled: !remoteAvailable,
				onclick: () => detach(true)
			},
			{
				icon: 'ph-duotone ph-trash',
				title: `Delete roaster + ${beansLabel}`,
				sub: 'Removes the roaster and every linked bag from this device.',
				onclick: () => cascade(false)
			},
			{
				icon: 'ph-duotone ph-cloud-slash',
				title: `Delete roaster + ${beansLabel} + Visualizer`,
				sub: remoteAvailable
					? 'Removes the roaster and its bags here and on Visualizer.'
					: 'Unavailable — nothing here is on Visualizer, or signed out.',
				disabled: !remoteAvailable,
				onclick: () => cascade(true)
			}
		];
	});
</script>

{#if sheet}
	<PhoneOverflowSheet
		open={sheet.open}
		title="Delete {roasterName}"
		items={items.map((i) => ({ ...i, id: i.title, label: i.title, danger: true }))}
		onClose={sheet.onClose}
	/>
{:else}
<SplitButton
	variant="danger"
	{size}
	icon="ph ph-trash"
	{label}
	primaryAriaLabel="Delete {roasterName}"
	title={linkedBeanCount === 0
		? 'Delete from this device'
		: 'Detach bags, delete roaster from this device'}
	caretAriaLabel="Choose delete scope"
	menuHead="Delete roaster"
	onPrimary={() => detach(false)}
	{items}
/>
{/if}
