/**
 * `#lib/settings/de1app-import` — import a de1app `settings.tdb` (#656).
 *
 * The core decides what changes (`plan_settings_tdb_import`): it lays the
 * file's fields over the current settings through the same clamps Settings
 * uses and lists each change. This module turns the plan into what the
 * confirm dialog says and, once the user confirms, saves the plan's settings
 * through the store's whole-bundle write, which pushes them to the core (and
 * so the DE1) as a backup restore does. Nothing is saved before that.
 */

import { planSettingsTdbImport } from '#lib/wasm/de1_wasm.js';
import type { SettingsImportPlan } from '#lib/core/crema-core.js';
import { applyCommonToSettings, settingsToCommon, type SettingsStore } from './store.svelte';

/** What the file holds for Crema. */
export type De1appImportReview =
	| { kind: 'invalid'; message: string }
	| { kind: 'nothing'; message: string }
	| { kind: 'changes'; plan: SettingsImportPlan; title: string; message: string; confirmLabel: string };

export const NOT_A_SETTINGS_TDB = 'This isn’t a de1app settings.tdb file.';
export const NOTHING_TO_IMPORT = 'Nothing in this file that Crema can use.';
export const ALREADY_IMPORTED = 'Crema already has every setting in this file.';

/** The plan for `text` over the store's settings, and what the dialog says. */
export function reviewDe1appImport(text: string, store: SettingsStore): De1appImportReview {
	let plan: SettingsImportPlan;
	try {
		plan = JSON.parse(planSettingsTdbImport(text, JSON.stringify(settingsToCommon(store.current))));
	} catch {
		return { kind: 'invalid', message: NOT_A_SETTINGS_TDB };
	}
	if (plan.changes.length === 0) {
		return { kind: 'nothing', message: plan.unchanged.length > 0 ? ALREADY_IMPORTED : NOTHING_TO_IMPORT };
	}
	const lines = plan.changes.map((c) => `${c.label}: ${c.from} → ${c.to}`);
	if (plan.skipped.length > 0) {
		lines.push('', `Not imported, no Crema setting takes them: ${plan.skipped.join(', ')}.`);
	}
	const n = plan.changes.length;
	return {
		kind: 'changes',
		plan,
		title: 'Import de1app settings',
		message: lines.join('\n'),
		confirmLabel: `Import ${n} setting${n === 1 ? '' : 's'}`
	};
}

/**
 * Save a confirmed plan: its settings over the store's, platform extras kept,
 * in one whole-bundle write. Returns the toast text.
 */
export function applyDe1appImport(plan: SettingsImportPlan, store: SettingsStore): string {
	store.replaceAll(applyCommonToSettings(plan.common, store.current));
	const n = plan.changes.length;
	return `Imported ${n} setting${n === 1 ? '' : 's'} from de1app`;
}
