/**
 * The schedule editor's day chips (`de1_domain::wake_schedule`): an empty
 * list is every day, so the last day can't be taken away — that would turn
 * the entry into every day. Turn the entry off instead.
 */

/** Whether `iso` (1 = Monday … 7 = Sunday) is on in `days`. */
export function dayOn(days: readonly number[], iso: number): boolean {
	return days.length === 0 || days.includes(iso);
}

/** Whether toggling `iso` is allowed: never the last day left. */
export function canToggleDay(days: readonly number[], iso: number): boolean {
	return !(days.length === 1 && days[0] === iso);
}

/** `days` with `iso` toggled; all seven reads as every day (empty). The last
 *  day left stays. */
export function toggleDay(days: readonly number[], iso: number): number[] {
	if (!canToggleDay(days, iso)) return [...days];
	const all = days.length === 0 ? [1, 2, 3, 4, 5, 6, 7] : [...days];
	const next = all.includes(iso) ? all.filter((d) => d !== iso) : [...all, iso].sort((a, b) => a - b);
	return next.length === 7 ? [] : next;
}
