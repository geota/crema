/** `text`, shortened with an ellipsis to `room`; empty when not even that fits. */
export function fitText(text: string, room: number, widthOf: (text: string) => number): string {
	if (widthOf(text) <= room) return text;
	for (let n = text.length - 1; n >= 2; n--) {
		const cut = `${text.slice(0, n).trimEnd()}\u2026`;
		if (widthOf(cut) <= room) return cut;
	}
	return '';
}
