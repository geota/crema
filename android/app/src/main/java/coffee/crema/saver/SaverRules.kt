package coffee.crema.saver

import coffee.crema.core.SaverBusyInput
import coffee.crema.core.SaverFrame
import coffee.crema.core.SaverFrameInput
import coffee.crema.ui.coreJson
import kotlinx.serialization.builtins.serializer

/*
 * The saver's rules are the core's (`de1_domain::saver_presence`, #841,
 * #1088), the same ones the web saver reads: the busy guard, the frame
 * (night and long-idle dimming, corner swap, drift, row rotation) and the
 * photo and cache caps. The show / dismiss / tap-wake marks are the core's
 * `SaverPresence` object, held by `PresenceController`.
 */

/** The newest photos a folder slideshow keeps. The count it shows still includes the older ones. */
internal val folderPhotoCap: Int by lazy { coffee.crema.core.saverPhotoCap().toInt() }

/** The size cap of the cache of downscaled photos. */
internal val saverCacheBytes: Long by lazy { coffee.crema.core.saverCacheBytes().toLong() }

/** Whether the idle saver waits: a flash, a shot, a profile upload, a recipe
 *  run, or a machine brewing, steaming, pouring, rinsing, descaling or
 *  cleaning. A failed core call (never expected: the input is this app's own
 *  type) counts as busy, so the saver never interrupts on a guess. */
internal fun saverBusy(input: SaverBusyInput): Boolean = runCatching {
    coreJson.decodeFromString(
        Boolean.serializer(),
        coffee.crema.core.saverBusyJson(coreJson.encodeToString(SaverBusyInput.serializer(), input)),
    )
}.getOrDefault(true)

/**
 * How the saver draws this frame. [idleMs] comes from the display idle
 * clock (frames and clock updates never advance or reset it); [visibleMs] is
 * since the saver showed; [epochMinute] is wall-clock minutes (the drift's
 * step). Negative spans count as none. A failed core call draws the plain
 * frame.
 */
internal fun saverFrame(
    minuteOfDay: Int,
    epochMinute: Long,
    idleMs: Long,
    visibleMs: Long,
    nightOn: Boolean,
    nightStart: Int,
    nightEnd: Int,
): SaverFrame {
    val input = SaverFrameInput(
        minuteOfDay = minuteOfDay.coerceAtLeast(0).toUInt(),
        epochMinute = epochMinute,
        idleMs = idleMs.coerceAtLeast(0),
        visibleMs = visibleMs.coerceAtLeast(0),
        nightOn = nightOn,
        nightStart = nightStart.coerceAtLeast(0).toUInt(),
        nightEnd = nightEnd.coerceAtLeast(0).toUInt(),
    )
    return runCatching {
        coreJson.decodeFromString(
            SaverFrame.serializer(),
            coffee.crema.core.saverFrameJson(coreJson.encodeToString(SaverFrameInput.serializer(), input)),
        )
    }.getOrElse { PLAIN_FRAME }
}

private val PLAIN_FRAME = SaverFrame(dimClock = false, swapCorner = false, driftX = 0, driftY = 0, rotation = 0)
