package coffee.crema.ui

import coffee.crema.core.Bean

/* What the library confirms count (#488 batch 7); their words are the core's ([confirmText]). */

/** The bags (not deleted) that prefer profile [profileId]: a profile delete clears their link. */
internal fun List<Bean>.preferringProfileCount(profileId: String): Int =
    count { it.deletedAt == null && it.linkedProfileId == profileId }
