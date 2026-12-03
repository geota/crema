/**
 * The "Steam eco mode" setting's sub-text. Eco mode lowers the idle steam
 * heater after a stretch without steaming; the delay and the temperature are
 * the core's (`STEAM_ECO_DELAY`, `STEAM_ECO_TEMPERATURE_C`), shown in the
 * user's temperature unit. Android's settings say the same.
 */

import type { TempUnit } from './store.svelte';
import {
	celsius_to_fahrenheit as wasmCelsiusToFahrenheit,
	steamEcoDelayMinutes,
	steamEcoTemperatureC
} from '#lib/wasm/de1_wasm.js';

/** The eco idle temperature as a whole number in `unit`: "136 °C" / "277 °F". */
function ecoTemperature(unit: TempUnit): string {
	const c = steamEcoTemperatureC();
	return unit === 'F' ? `${Math.round(wasmCelsiusToFahrenheit(c))} °F` : `${Math.round(c)} °C`;
}

/** What steam eco mode does, for the setting's sub-text. */
export function steamEcoSub(unit: TempUnit): string {
	return (
		`After ${steamEcoDelayMinutes()} minutes without steaming, the steam heater idles at ` +
		`${ecoTemperature(unit)} to save power. Steaming or using Crema brings it back to your ` +
		'steam temperature.'
	);
}
