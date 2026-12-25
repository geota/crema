/**
 * Test helper: run `fn` inside a real Svelte effect, the way an attachment or
 * an `$effect` would, so a test can catch reactive self-loops
 * (`effect_update_depth_exceeded`) that a plain call cannot. Returns the
 * teardown, which also runs `fn`'s cleanup.
 */
import { flushSync } from 'svelte';

export function runInEffect(fn: () => (() => void) | void): () => void {
	const destroy = $effect.root(() => {
		$effect(() => fn());
	});
	flushSync();
	return destroy;
}

/** `$effect.root` of this module graph's own Svelte: a test that resets its
 * modules imports this again, or its effects belong to the one before. */
export function effectRoot(work: () => void): () => void {
	return $effect.root(work);
}
