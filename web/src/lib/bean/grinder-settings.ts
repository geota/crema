/**
 * The bag editor's grinder settings on a saved grind (grind-by-weight GW3):
 * what the fields show, and what an edit makes of the row's settings. The
 * rules are the core's (`bag_grind_settings`); this only crosses the
 * bridge.
 */
import type {
	BagGrindSettingsEdit,
	BagGrindSettingsEdited,
	BagGrindSettingsView,
	GrinderPreset
} from '#lib/core/crema-core.js';
import { bagGrindSettingsViewJson, editBagGrindSettingsJson } from '#lib/wasm/de1_wasm.js';

/** What the fields show for a row's stored `settings`, with the connected grinder's presets. */
export function bagGrindSettingsView(
	settings: unknown,
	presets: readonly GrinderPreset[] | null
): BagGrindSettingsView {
	return JSON.parse(
		bagGrindSettingsViewJson(JSON.stringify(settings ?? null), JSON.stringify(presets))
	) as BagGrindSettingsView;
}

/**
 * What `edit` makes of a row's stored `settings` on a grinder of catalogue
 * entry `presetId`: the settings to store (`undefined`: none) and whether
 * they changed.
 */
export function editBagGrindSettings(
	settings: unknown,
	edit: BagGrindSettingsEdit,
	presetId: string | undefined,
	presets: readonly GrinderPreset[] | null
): { settings: Record<string, unknown> | undefined; changed: boolean } {
	const out = JSON.parse(
		editBagGrindSettingsJson(
			JSON.stringify(settings ?? null),
			JSON.stringify(edit),
			presetId,
			JSON.stringify(presets)
		)
	) as BagGrindSettingsEdited;
	return { settings: (out.settings ?? undefined) as Record<string, unknown> | undefined, changed: out.changed };
}
