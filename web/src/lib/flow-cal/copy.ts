/**
 * `#lib/flow-cal/copy` — flow calibration's words come from the core (#674:
 * `FlowCalView.copy` and each profile's `copy`), so both shells read the same
 * text. The core knows neither profile names nor the time zone, so its texts
 * may hold `{name:ID}` and `{date:MS}`; {@link fill} puts those in.
 */

/**
 * Fill a core text's `{name:ID}` and `{date:MS}` placeholders in one pass, so
 * a filled-in name (an imported profile's title) is never read as a
 * placeholder again. A malformed date keeps its raw token; nothing throws.
 */
export function fill(text: string, nameOf: (id: string) => string): string {
	return text.replace(/\{(name|date):([^}]*)\}/g, (token, kind: string, arg: string) => {
		if (kind === 'name') return nameOf(arg);
		if (!/^\d+$/.test(arg)) return token;
		const ms = Number(arg);
		if (!Number.isFinite(ms)) return token;
		const day = new Date(ms);
		return Number.isNaN(day.getTime())
			? token
			: day.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
	});
}

/** Thousandths as `×1.12` for a number the shell shows by itself (a value,
 *  the read-back), `× —` when unknown. */
export function times(milli: number | null | undefined): string {
	if (milli == null || !Number.isFinite(milli) || milli <= 0) return '× —';
	return `×${(Math.round(milli / 10) / 100).toFixed(2)}`;
}
