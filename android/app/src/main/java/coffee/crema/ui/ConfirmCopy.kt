package coffee.crema.ui

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/*
 * The words of the confirms (X44), from the approved copy table, kept pure so
 * the tablet and phone screens say the same thing as web and the tests pin
 * them. The gate (danger, typed word) is the core's (`confirm_gate`).
 *
 * Every title is a question: verb + kind of object + "?". Every body names the
 * object (“X” in curly quotes; a shot also by date and time) and says "This
 * can't be undone." only when that is true. No body repeats a typed word: the
 * field says it.
 */

/** A confirm's title, body and action label. */
data class ConfirmText(val title: String, val body: String, val confirmLabel: String)

private const val CANT_UNDO = "This can’t be undone."

/** "1 shot" / "2 shots". */
internal fun plural(n: Int, one: String, many: String = "${one}s"): String = "$n ${if (n == 1) one else many}"

/** Settings › Erase all data. */
internal val ERASE_ALL_TEXT = ConfirmText(
    title = "Erase all data on this device?",
    body = "Every bag, roaster, shot, recipe and custom profile, bag photos, all preferences, your paired devices, Bluetooth captures, " +
        "and your Visualizer, Decent and Google Drive sign-ins are deleted from this device. Built-in profiles, " +
        "backups you saved, and your DE1’s own settings stay. $CANT_UNDO",
    confirmLabel = "Erase everything",
)

/** Settings › Reset preferences: the library and history stay. */
internal val RESET_PREFERENCES_TEXT = ConfirmText(
    title = "Reset preferences?",
    body = "Crema’s settings go back to their defaults. Your bags, profiles and shots are kept.",
    confirmLabel = "Reset",
)

/**
 * A shot's date and time as a confirm names it: "Dec 6, 18:33" (the year when
 * it isn't this one), the same on web.
 */
internal fun shotWhen(atMs: Long, nowMs: Long = System.currentTimeMillis(), zone: ZoneId = ZoneId.systemDefault()): String {
    val at = Instant.ofEpochMilli(atMs).atZone(zone)
    val sameYear = at.year == Instant.ofEpochMilli(nowMs).atZone(zone).year
    val date = DateTimeFormatter.ofPattern(if (sameYear) "MMM d" else "MMM d, yyyy", Locale.US).format(at)
    return "$date, ${DateTimeFormatter.ofPattern("HH:mm", Locale.US).format(at)}"
}

/** Delete a shot: named by its profile (or method) and when it was pulled. */
internal fun deleteShotBody(name: String, whenText: String?, pinned: Boolean, remote: Boolean): String =
    "“$name”${whenText?.let { " from $it" } ?: ""} will be removed from this device${if (remote) " and from Visualizer" else ""}. " +
        (if (pinned) "It’s pinned. " else "") + CANT_UNDO

/** Delete a bag. */
internal fun deleteBagBody(name: String, remote: Boolean): String =
    "“$name” will be removed from this device${if (remote) " and from Visualizer" else ""}. $CANT_UNDO"

/** Delete a roaster: with [bagCount] bags, kept (with no roaster) or deleted too. */
internal fun deleteRoasterBody(name: String, bagCount: Int, cascade: Boolean, remote: Boolean): String {
    val where = "from this device${if (remote) " and from Visualizer" else ""}"
    val bags = plural(bagCount, "bag")
    return when {
        bagCount == 0 -> "“$name” will be removed $where. $CANT_UNDO"
        cascade -> "“$name” and its $bags will be removed $where. $CANT_UNDO"
        else -> "“$name” will be removed. Its $bags stay in your library, with no roaster."
    }
}

/** The roaster delete's action label. */
internal fun deleteRoasterLabel(bagCount: Int, cascade: Boolean): String =
    if (cascade && bagCount > 0) "Delete roaster and ${plural(bagCount, "bag")}" else "Delete"

/** Delete a recipe. */
internal fun deleteRecipeBody(name: String): String = "“$name” will be removed. $CANT_UNDO"

/** Delete a custom brew method; its recipes stay. */
internal fun deleteBrewMethodBody(name: String, recipeCount: Int): String {
    val recipes = when {
        recipeCount <= 0 -> ""
        recipeCount == 1 -> " Your recipe for it stays and still runs."
        else -> " Your $recipeCount recipes for it stay and still run."
    }
    return "“$name” leaves the method pickers. Past brews keep the name.$recipes"
}

/** Remove (archive) a grinder. */
internal fun removeGrinderBody(name: String): String =
    "“$name” leaves Devices and the pickers. Shots and bags keep it, and you can restore it from Archived."

/** Lower the raw-capture limit: the older captures go now. */
internal fun deleteCapturesText(n: Int) = ConfirmText(
    title = "Delete ${plural(n, "raw capture")}?",
    body = "This deletes the raw captures of ${plural(n, "older shot")} now. They can’t be rebuilt; the shots and their curves stay. Pinned shots keep theirs.",
    confirmLabel = "Delete captures",
)

/** Keep fewer automatic Drive copies: the button names how many go. */
internal fun driveCopiesLabel(next: Int, doomed: Int?): String = when {
    doomed == null -> "Delete older copies"
    doomed > 0 -> "Delete ${plural(doomed, "copy", "copies")}"
    else -> "Keep $next"
}

/** The question a user Disconnect asks while the machine pours (#320; web's `DISCONNECT_WHILE_POURING`). */
internal val DISCONNECT_WHILE_POURING_TEXT = ConfirmText(
    title = "Disconnect while pouring?",
    body = "The machine is pouring. If you disconnect, Crema’s stops won’t run.",
    confirmLabel = "Disconnect",
)

/** Start a descale, cleaning or steam-rinse cycle ("descale", "clean", anything else a rinse). */
internal fun maintenanceText(cycle: String) = when (cycle) {
    "descale" -> ConfirmText(
        "Start the descale cycle?",
        "Have descaling solution in the tank and a container under the group. It takes about 15 minutes.",
        "Start",
    )
    "clean" -> ConfirmText(
        "Start the cleaning cycle?",
        "Fit the blind basket with a cleaning tablet. It pumps water through at high pressure.",
        "Start",
    )
    else -> ConfirmText("Start a steam rinse?", "Clears the steam line. Keep the wand over the drip tray.", "Start")
}

/** Set the heater's mains voltage. */
internal fun mainsVoltageText(volts: Int) = ConfirmText(
    "Set mains voltage to $volts V?",
    "Wrong voltage on your mains can permanently damage your heater. Check your wall outlet matches before you go on.",
    "Set $volts V",
)

/** Set the AC mains frequency. */
internal fun mainsFrequencyText(hz: Int) = ConfirmText(
    "Set mains frequency to $hz Hz?",
    "Wrong AC frequency mis-calibrates the volume integrator (no hardware damage, but shot volumes drift up to 5 %). Check your mains frequency.",
    "Set $hz Hz",
)

/** Write a sensor calibration ("pressure", "flow", "temperature"). */
internal fun calibrateText(sensor: String) = ConfirmText(
    "Calibrate the $sensor sensor?",
    "Calibration changes how the DE1 reads $sensor from now on. Enter what the DE1 showed and what your reference measured.",
    "Apply",
)

/** Set the machine-wide flow multiplier, shown as "1.05". */
internal fun setFlowDefaultText(multiplier: String) = ConfirmText(
    "Set the machine default?",
    "Profiles without their own value pour at this multiplier (×$multiplier). Calibrate only against a known reference.",
    "Apply ×$multiplier",
)

/** Free up space: what goes, what stays, as the question the dialog asks. */
internal fun freeUpQuestion(n: Int, date: String, size: String, pinnedKept: Int): String {
    val kept = if (pinnedKept > 0) " ${plural(pinnedKept, "pinned shot")} older than that ${if (pinnedKept == 1) "stays" else "stay"}." else ""
    return "Delete ${plural(n, "shot")} older than $date from this device, about $size?$kept " +
        "Copies on Visualizer stay there and won’t come back with a sync. Bag weights don’t change. $CANT_UNDO"
}
