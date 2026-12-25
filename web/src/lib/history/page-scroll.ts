/**
 * `#lib/history/page-scroll.js` — which element History's page-level scroll
 * memory (`history/page`) reads and restores.
 *
 * On a wide layout `.hi-page` scrolls itself (its detail header is sticky,
 * X43), so the memory follows it, not the window, which no longer moves
 * (PR #1014 review 15). On a phone the list memory already has `.hi-page`;
 * a second memory on the same element would fight it, so this one has none.
 */
export function historyPageScroller<T>(phone: boolean, page: T | null | undefined): T | null {
	return phone ? null : (page ?? null);
}
