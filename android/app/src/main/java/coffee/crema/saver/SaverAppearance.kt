package coffee.crema.saver

/** Pure appearance policy. Idle time is supplied by the existing idle display
 *  clock; photo frames and wall-clock changes never advance or reset it. */
internal fun dimSaverClock(minute: Int, idleMs: Long, nightStart: Int = 22 * 60, nightEnd: Int = 6 * 60, nightEnabled: Boolean = true): Boolean {
    if (idleMs >= 2 * 60 * 60_000L) return true
    if (!nightEnabled || nightStart == nightEnd) return false
    return if (nightStart < nightEnd) minute in nightStart until nightEnd
    else minute >= nightStart || minute < nightEnd
}

/** 30-minute periods measured from saver entry, not wall-clock minutes. */
internal fun oppositeSaverCorner(visibleMs: Long): Boolean = visibleMs.coerceAtLeast(0) / (30 * 60_000L) % 2 == 1L
