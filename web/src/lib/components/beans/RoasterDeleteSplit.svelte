<script lang="ts">
	/**
	 * `RoasterDeleteSplit` — the roaster delete control, a compact danger split
	 * button (trash + caret) replacing the old `RoasterDeleteDialog`.
	 *
	 * Roaster delete has two orthogonal axes:
	 *  - **local vs also-remote** — also delete the uploaded Visualizer copies
	 *    (the menu);
	 *  - **detach vs cascade** — keep the linked bags (clear their roaster) or
	 *    delete them too: radios inside the confirm (X44), only when bags link
	 *    here, keeping them by default.
	 *
	 * The primary click is the safe default: local, and the dialog starts on
	 * keep. Self-contained: deletes from the bean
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
	import { confirmActionWith } from '#lib/components/shared/confirm-dialog.svelte.js';
	import { deleteRoasterText } from '#lib/components/shared/confirm-copy.js';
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

	/**
	 * Ask, then delete. The scope (this device, or also Visualizer) comes from
	 * the menu; keep or delete the linked bags is a radio inside the one
	 * dialog (X44), keeping them by default.
	 */
	async function run(remote: boolean): Promise<void> {
		const answer = await confirmActionWith({ type: 'deleteRoaster' }, deleteRoasterText(roasterName, linkedBeanCount, remote));
		if (answer == null) return;
		if (answer.bags === 'delete') cascade(remote);
		else detach(remote);
	}

	function detach(remote: boolean): void {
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
	function cascade(remote: boolean): void {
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

	const items = $derived<Item[]>([
		{
			icon: 'ph-duotone ph-device-mobile',
			title: 'Delete from this device',
			sub:
				linkedBeanCount === 0
					? 'Removes the roaster locally. Any Visualizer copy stays.'
					: `Removes the roaster locally. You choose next whether its ${beansLabel} stay.`,
			onclick: () => run(false)
		},
		{
			icon: 'ph-duotone ph-cloud-slash',
			title: 'Delete here and on Visualizer',
			sub: remoteAvailable
				? 'Also removes the uploaded copy from Visualizer.'
				: 'Unavailable — nothing here is on Visualizer, or signed out.',
			disabled: !remoteAvailable,
			onclick: () => run(true)
		}
	]);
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
	title="Delete from this device"
	caretAriaLabel="Choose delete scope"
	menuHead="Delete roaster"
	onPrimary={() => run(false)}
	{items}
/>
{/if}
