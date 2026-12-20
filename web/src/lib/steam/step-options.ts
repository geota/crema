/**
 * What a recipe's Steam step offers (#856), from the core
 * (`de1_domain::steam_step_options`): its milks, the milk it starts with and
 * its shortest time. Parsed once, on first read (after the wasm has loaded).
 */
import type { SteamStepOptions } from '#lib/core/crema-core.js';
import { recipeCall } from '#lib/wasm/de1_wasm.js';

let cached: SteamStepOptions | undefined;

export function steamStepOptions(): SteamStepOptions {
	return (cached ??= JSON.parse(recipeCall('steam_step_options', '{}')) as SteamStepOptions);
}
