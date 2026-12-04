<script lang="ts">
	/**
	 * `/beans/new` — create a fresh bag of coffee in the full editor.
	 *
	 * Hands a draft {@link Bean} to {@link BeanEditPage} in `isNew` mode;
	 * Save persists + navigates back to `/beans`. The draft is local to
	 * this route (Page component holds it), so abandoning the form
	 * leaves no trace in the library.
	 */
	import { blankBean, getBeanStore } from '#lib/bean/index.js';
	import BeanEditPage from '#lib/components/beans/BeanEditPage.svelte';

	const library = getBeanStore();

	// One-shot draft, the core's blank bag (#621): 250 g, tracked, the roast
	// date blank. Re-mounted whenever the route is re-entered.
	const draft = blankBean();

	const tagSuggestions = (() => {
		const set = new Set<string>();
		for (const b of library.beans) for (const t of b.tags) set.add(t);
		return [...set].sort((a, b) => a.localeCompare(b));
	})();
</script>

<svelte:head>
	<title>Crema — New bean</title>
</svelte:head>

<BeanEditPage bean={draft} isNew tagSuggestions={tagSuggestions} />
