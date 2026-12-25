/**
 * `#lib/brew/hub-undo` — the one Undo a hub's recipe pick has (#865): the run
 * it armed, and Brew's selection before and after. Any pick made since is
 * newer and ends it (`recipeBootPick`).
 */
import type { PickSelection } from './recipe-picks';

export interface HubUndo {
	runId: string;
	before: PickSelection;
	after: PickSelection;
	/** The profiles its Shot steps run: preparing one stores it as the active one. */
	profiles: readonly string[];
}

export const hubUndo = $state<{ offered: HubUndo | null }>({ offered: null });
