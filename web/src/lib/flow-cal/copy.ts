/**
 * `#lib/flow-cal/copy` — flow calibration's words come from the core (#674:
 * `FlowCalView.copy` and each profile's `copy`), so both shells read the same
 * text. The core knows neither profile names nor the time zone, so its texts
 * may hold `{name:ID}` and `{date:MS}`; {@link fill} puts those in.
 */

/** Fill a core text's `{name:ID}` and `{date:MS}` placeholders. */
export function fill(text: string, nameOf: (id: string) => string): string {
	return text
		.replace(/\{name:([^}]*)\}/g, (_m, id: string) => nameOf(id))
		.replace(/\{date:(\d+)\}/g, (_m, ms: string) =>
			new Date(Number(ms)).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })
		);
}

/** Thousandths as `×1.12` for a number the shell shows by itself (a value,
 *  the read-back), `× —` when unknown. */
export function times(milli: number | null | undefined): string {
	if (milli == null || !Number.isFinite(milli) || milli <= 0) return '× —';
	return `×${(Math.round(milli / 10) / 100).toFixed(2)}`;
}
