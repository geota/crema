/**
 * `#lib/core/setting-copy` — setting rows whose words state a limit of the
 * core's rules, from the core (`de1_domain::setting_copy`, #782), so web and
 * Android say the same. Parsed once per setting on first read (after the
 * wasm has loaded).
 */

import type { SettingCopy } from '#lib/core/crema-core.js';
import { settingCopyJson } from '#lib/wasm/de1_wasm.js';

const cache = new Map<string, SettingCopy>();

/** The core's words for `setting` (its `CommonSettings` JSON key). */
export function settingCopy(setting: 'flowEstimateStop' | 'wakeMachineWithSaver' | 'steamNotCalibrated' | 'steamCalibrationMilk' | 'steamOneFlow' | 'scaleOffOnSleep'): SettingCopy {
	let copy = cache.get(setting);
	if (!copy) {
		copy = JSON.parse(settingCopyJson(JSON.stringify({ setting }))) as SettingCopy;
		cache.set(setting, copy);
	}
	return copy;
}
