package coffee.crema.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import coffee.crema.core.FirmwareBuildReport
import coffee.crema.core.FirmwareBuildStatus
import coffee.crema.core.classifyFirmwareBuild
import kotlinx.serialization.json.Json

// The Settings → Machine firmware copy, shared by the tablet hero card and the
// phone Identity row. The classification (what an installed DE1 build *means*)
// lives in the core — `de1_domain::classify_firmware_build`, which compares the
// build with a versioned table of Decent's builds, release page and channels instead of a raw
// "below the latest number" check (the rolled-back 1363 is numerically above
// 1358). This file only maps the core's status key to copy — web parity with
// `$lib/firmware/build-copy.ts`.
//
// `offerUpdate` says whether crema recommends Decent's stable build over the
// installed one; the card then leads with "Update firmware…" (the alpha flow,
// `coffee.crema.firmware`). The flow is available on request either way.

/** What the firmware card shows. */
data class FirmwareCardCopy(
    /** Headline, e.g. "Build 1358 · stable". */
    val title: String,
    /** One short sentence explaining the headline. */
    val note: String,
    /** Decent's stable build is newer than the installed one, or replaces it. */
    val offerUpdate: Boolean,
)

private val firmwareJson = Json { ignoreUnknownKeys = true }

/** Classify an installed build (MMR `0x800010`; null = not read yet) via the core. */
fun firmwareBuildReport(build: UInt?): FirmwareBuildReport? = runCatching {
    firmwareJson.decodeFromString(FirmwareBuildReport.serializer(), classifyFirmwareBuild(build))
}.getOrNull()

/** [firmwareCardCopy] for the live build, memoized against its inputs. */
@Composable
fun rememberFirmwareCardCopy(build: UInt?, connected: Boolean): FirmwareCardCopy? =
    remember(build, connected) { firmwareBuildReport(build)?.let { firmwareCardCopy(it, connected) } }

/** The card copy for a classified build. [connected] = a DE1 is connected. */
fun firmwareCardCopy(r: FirmwareBuildReport, connected: Boolean): FirmwareCardCopy {
    val b = r.installed
    if (!connected) {
        return FirmwareCardCopy("No build info", "Connect your DE1 to see which firmware build it runs.", false)
    }
    if (r.status == FirmwareBuildStatus.Unknown || b == null) {
        return FirmwareCardCopy("Build not read yet", "Waiting for the DE1 to report its firmware build.", false)
    }
    val stable = "build ${r.stableBuild} (stable)"
    // A newer build of Decent's own that isn't stable yet.
    val early = if (r.newestBuild > r.stableBuild) "build ${r.newestBuild} (early access)" else null
    // Decent's newest and the newest pre-release are two answers: say which.
    val preRelease = r.newestPreRelease?.takeIf { it != b }
        ?.let { "A newer pre-release, build $it (Decenza), is available." }
    fun card(title: String, vararg note: String?) =
        FirmwareCardCopy("Build $b · $title", note.filterNotNull().joinToString(" "), r.officialUpdate)
    return when (r.status) {
        FirmwareBuildStatus.Newest -> card(
            if (early != null) "Decent’s newest" else "stable",
            if (early != null) "Decent’s stable build is ${r.stableBuild}." else "Decent’s newest stable build.",
            preRelease ?: "There is no newer build.",
        )
        FirmwareBuildStatus.Stable -> card("stable", "Decent’s newest stable build.", early?.let { "Newer: $it." })
        FirmwareBuildStatus.BetweenStableAndNewest ->
            card("newer than stable", "Newer than Decent’s stable build ${r.stableBuild}.", early?.let { "Decent’s newest: $it." })
        FirmwareBuildStatus.OlderThanStable -> card(
            "older than stable",
            if (r.decentAppBuild == b) "An older build that Decent’s own app still installs." else null,
            "Newer: $stable.",
        )
        FirmwareBuildStatus.RolledBack -> card(
            "withdrawn",
            "Decent withdrew this build. Its stable build is ${r.stableBuild}.",
            if (b > r.newestBuild) "Its number is higher, but it isn’t newer than build ${r.newestBuild}." else null,
        )
        FirmwareBuildStatus.VendorBuild -> card(
            if (r.newestPreRelease == b) "newest, pre-release" else "pre-release",
            "Nightly (Decenza): a build Decent made for the Decenza app.",
            if (r.officialUpdate) "Newer: $stable." else "Newest on Decent’s own channels: ${early ?: stable}.",
            preRelease,
        )
        FirmwareBuildStatus.NewerThanKnown -> card(
            "newer than Crema knows",
            "Newer than build ${r.newestBuild}, Decent’s newest in Crema’s list (checked ${r.tableVerified}).",
        )
        FirmwareBuildStatus.Unknown -> FirmwareCardCopy("Build not read yet", "Waiting for the DE1 to report its firmware build.", false)
    }
}
