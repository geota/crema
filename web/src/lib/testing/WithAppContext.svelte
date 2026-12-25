<script lang="ts">
	/**
	 * Test host: publishes the shell's app context (as `+layout.svelte` does)
	 * around a component under test. NOT used by the app.
	 */
	import type { Component } from 'svelte';
	import { setCremaAppContext } from '#lib/shell/app-context.js';
	import type { CremaApp } from '#lib/state/index.js';

	let {
		app,
		component: Inner,
		props = {},
		onRef
	}: {
		app: CremaApp | null;
		component: Component<any>;
		props?: Record<string, unknown>;
		/** Handed the inner component's exports, as a page's `bind:this` sees them. */
		onRef?: (exports: Record<string, unknown>) => void;
	} = $props();
	let inner = $state<Record<string, unknown>>();
	$effect(() => {
		if (inner) onRef?.(inner);
	});

	setCremaAppContext(() => ({
		app,
		runtime: null,
		services: null,
		loadState: 'ready',
		loadError: ''
	}));
</script>

<Inner bind:this={inner} {...props} />
