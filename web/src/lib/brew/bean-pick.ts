/**
 * `#lib/brew/bean-pick.js` — which bag the brew log form opens on, and
 * whether the dose fits it.
 */

import type { Bean } from '#lib/bean/index.js';
import type { LogBrewPrefill } from './methods';

/**
 * The dose would take more than the bag has left — the log form's quiet
 * "more than the N g left in this bag" note. A bag with no remaining
 * weight recorded (0) never warns.
 */
export function beanOverdraws(bean: Bean | null | undefined, doseG: number | null | undefined): boolean {
	return (
		bean != null &&
		doseG != null &&
		doseG > 0 &&
		bean.remaining > 0 &&
		doseG > bean.remaining + 0.05
	);
}

/** The log form's opening bag: the prefill's, when it names one (even
 *  `null` = No bean), else the active bag. */
export function openingBeanId(prefill: LogBrewPrefill | undefined, activeBeanId: string | null): string | null {
	return prefill !== undefined && prefill.beanId !== undefined ? prefill.beanId : activeBeanId;
}
