/**
 * `#lib/profiles/delete-confirm.js` — what the profile delete confirm counts
 * (bean-profile-pin "Deletion cascade", REVIEW-FINAL-2 N3): deleting a custom
 * profile clears every bag's preference for it, and can't be undone, so the
 * question says how many bags it unlinks. The words are
 * `deleteProfileText` (`#lib/components/shared/confirm-copy.js`, X44).
 */
import type { Bean } from '#lib/bean/model.js';

/** The bags (not deleted) that prefer profile `profileId`. */
export function bagsPreferring(beans: readonly Bean[], profileId: string): number {
	return beans.filter((b) => b.deletedAt == null && b.linkedProfileId === profileId).length;
}
