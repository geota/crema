import { getBeanLibraryStoreForRecovery, runGrinderMigration } from '#lib/bean/store.svelte.js';
import { loadCore } from '#lib/core/index.js';
import { recipeCapturePending } from '#lib/history-db/recipe-capture.js';
import { bootHistoryDb } from '#lib/history-db/start.js';
import { RecipeCaptureCoordinator } from './recipe-capture.js';

/**
 * Boot recovery at every app start, whatever the page (#1040 review 2): a
 * capture a killed recipe page left in its journal or inbox is delivered
 * before this page takes ordinary writer admission, which the backlog
 * fences. Returns how many inbox entries were delivered (a journal item
 * counts as none); `null` when nothing was pending or no stage-2 history
 * authority is open this boot, in which case the backlog stays fenced.
 *
 * `owner`, on a page that predicted an ordinary boot while the recipe app
 * could run: stage 2 found only now is the recipe app's too, so this page
 * delivers only if it owns the app (#1059). `elsewhere` when another tab
 * does: that tab delivers its own backlog.
 */
export async function recoverRecipeCaptureAtBoot(opts: { owner?: () => Promise<boolean> } = {}): Promise<number | null | 'elsewhere'> {
	if (!(await recipeCapturePending())) return null;
	const core = await loadCore();
	const boot = await bootHistoryDb();
	if (!core.recipeCore || !boot?.client || boot.choice.stage !== 2) return null;
	if (opts.owner && !(await opts.owner())) return 'elsewhere';
	await boot.client.read('writeSeq'); // first owner heartbeat before once-only calls
	// The library singleton without its load migration: that write needs
	// admission, so it runs in the same lease once the backlog is in.
	const library = getBeanLibraryStoreForRecovery();
	const recipe = new RecipeCaptureCoordinator(core.recipeCore, boot.client, library);
	try {
		return await recipe.exclusive(async (lease) => {
			const delivered = await lease.deliverBacklog();
			await lease.exclusiveLibraryEffect(() => { runGrinderMigration(library); });
			return delivered;
		});
	} finally { recipe.dispose(); }
}
