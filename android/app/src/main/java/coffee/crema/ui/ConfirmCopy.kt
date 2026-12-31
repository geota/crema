package coffee.crema.ui

import coffee.crema.brew.CoreJson
import coffee.crema.core.ConfirmQuestion
import coffee.crema.core.ConfirmQuestionDeleteBagInner
import coffee.crema.core.ConfirmQuestionDeleteDriveCopiesInner
import coffee.crema.core.ConfirmQuestionDeleteProfileInner
import coffee.crema.core.ConfirmQuestionDeleteShotInner
import coffee.crema.core.ConfirmQuestionStartDescaleInner
import coffee.crema.core.ConfirmText
import coffee.crema.core.DescaleBoiler
import coffee.crema.core.MaintenanceCycle
import coffee.crema.core.confirmTextJson
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/*
 * Android's side of the confirm words (X44): the core's table (`confirm_text`)
 * gives every title, body and button, so the tablet, the phone and web say
 * the same thing (#602). The gate (danger, typed word) is `confirmGate`.
 */

/** The core's words for [question]. */
internal fun confirmText(question: ConfirmQuestion): ConfirmText =
    CoreJson.decodeFromString(
        ConfirmText.serializer(),
        confirmTextJson(CoreJson.encodeToString(ConfirmQuestion.serializer(), question)),
    )

/** "1 shot" / "2 shots", grouped as the core's words are ("1,234 shots"). */
internal fun plural(n: Int, one: String, many: String = "${one}s"): String = "${String.format(Locale.US, "%,d", n)} ${if (n == 1) one else many}"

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
internal fun deleteShotText(name: String, whenText: String?, pinned: Boolean, remote: Boolean): ConfirmText =
    confirmText(ConfirmQuestion.DeleteShot(ConfirmQuestionDeleteShotInner(name, whenText, pinned, remote)))

/** Delete a bag. */
internal fun deleteBagText(name: String, remote: Boolean): ConfirmText =
    confirmText(ConfirmQuestion.DeleteBag(ConfirmQuestionDeleteBagInner(name, remote)))

/** Delete a custom profile: the [linkedBags] bags that prefer it lose that link. */
internal fun deleteProfileText(name: String, linkedBags: Int): ConfirmText =
    confirmText(ConfirmQuestion.DeleteProfile(ConfirmQuestionDeleteProfileInner(name, linkedBags.toUInt())))

/** Keep [next] automatic Drive copies; [doomed] is how many go (null when Drive couldn't be listed). */
internal fun driveCopiesText(next: Int, doomed: Int?): ConfirmText =
    confirmText(ConfirmQuestion.DeleteDriveCopies(ConfirmQuestionDeleteDriveCopiesInner(next.toUInt(), doomed?.toUInt())))

/**
 * Start a descale, cleaning or steam-rinse cycle ("descale", "clean", anything
 * else a rinse). A descale also says how long to wait for the steam [boiler] to cool.
 */
internal fun maintenanceText(cycle: String, boiler: DescaleBoiler, fahrenheit: Boolean): ConfirmText = confirmText(
    when (cycle) {
        "descale" -> ConfirmQuestion.StartDescale(ConfirmQuestionStartDescaleInner(boiler, fahrenheit))
        "clean" -> ConfirmQuestion.StartMaintenance(MaintenanceCycle.Clean)
        else -> ConfirmQuestion.StartMaintenance(MaintenanceCycle.SteamRinse)
    },
)
