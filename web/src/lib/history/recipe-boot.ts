import { getBeanLibraryStoreForRecovery, runGrinderMigration } from '#lib/bean/store.svelte.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { loadCore } from '#lib/core/index.js';
import { recipeCapturePending } from '#lib/history-db/recipe-capture.js';
import { bootHistoryDb } from '#lib/history-db/start.js';
import { RecipeCaptureCoordinator } from './recipe-capture.js';

/**
 * Boot recovery at every app start, whatever the page (#1040 review 2): a
 * capture a killed recipe page left in its inbox (or an older version's
 * journal) is delivered before this page takes ordinary writer admission,
 * which the backlog fences. Returns how many were delivered; `null` when nothing was pending or no stage-2 history
 * authority is open this boot, in which case the backlog stays fenced.
 * The page holds the app's lock by now (#1334), so no other tab delivers it.
 */
export async function recoverRecipeCaptureAtBoot(): Promise<number | null> {
	if (!(await recipeCapturePending())) return null;
	const core = await loadCore();
	const boot = await bootHistoryDb();
	if (!core.recipeCore || !boot?.client || boot.choice.stage !== 2) return null;
	await boot.client.read('writeSeq'); // first owner heartbeat before once-only calls
	// The library singleton without its load migration: that write needs
	// admission, so it runs under the same lock once the backlog is in.
	const library = getBeanLibraryStoreForRecovery();
	const recipe = new RecipeCaptureCoordinator(core.recipeCore, boot.client, library);
	recipe.onRefused = (line) => { toast.error(line); };
	try { return await recipe.deliverBacklog(() => { runGrinderMigration(library); }); }
	finally { await recipe.close(); }
}
