package coffee.crema.ui

import coffee.crema.core.FirmwareChannel
import coffee.crema.core.FirmwareBuildReport
import coffee.crema.core.FirmwareBuildStatus
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The Settings firmware card copy (web `build-copy.ts` parity). The status
 * comes from the core classifier; these reports mirror what it returns for
 * each build against the 2026-12-31 table (stable 1358; Decent's own app installs 1333).
 */
class FirmwareBuildCopyTest {
    private fun report(
        status: FirmwareBuildStatus,
        installed: Int?,
        channels: List<FirmwareChannel> = emptyList(),
        newest: UInt = 1358u,
        stable: UInt = 1358u,
        preRelease: UInt? = 1359u,
        update: Boolean = false,
    ) = FirmwareBuildReport(
        status = status,
        installed = installed?.toUInt(),
        newestBuild = newest,
        newestPreRelease = preRelease,
        officialUpdate = update,
        stableBuild = stable,
        decentAppBuild = 1333u,
        channels = channels,
        tableRevision = 1u,
        tableVerified = "2026-12-31",
    )

    @Test
    fun build1358IsStableNoUpdateOffered() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.Newest, 1358, listOf(FirmwareChannel.Nightly)), connected = true)
        assertEquals("Build 1358 · stable", c.title)
        assertEquals(
            "Decent’s newest stable build. A newer pre-release, build 1359 (Decenza), is available.",
            c.note,
        )
        assertFalse(c.offerUpdate)
    }

    @Test
    fun aNewerBuildThatIsntStableYetIsNamedNotRecommended() {
        val on1358 = firmwareCardCopy(report(FirmwareBuildStatus.Stable, 1358, newest = 1362u, preRelease = null), connected = true)
        assertEquals("Build 1358 · stable", on1358.title)
        assertEquals("Decent’s newest stable build. Newer: build 1362 (early access).", on1358.note)
        assertFalse(on1358.offerUpdate)
        val on1362 = firmwareCardCopy(report(FirmwareBuildStatus.Newest, 1362, newest = 1362u, preRelease = null), connected = true)
        assertEquals("Build 1362 · Decent’s newest", on1362.title)
        assertEquals("Decent’s stable build is 1358. There is no newer build.", on1362.note)
    }

    @Test
    fun build1333IsAnOlderBuildDecentsAppInstallsAndOffers1358() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.OlderThanStable, 1333, update = true), connected = true)
        assertEquals("Build 1333 · older than stable", c.title)
        assertEquals("An older build that Decent’s own app still installs. Newer: build 1358 (stable).", c.note)
        assertTrue(c.offerUpdate)
        assertFalse("up to date" in (c.title + c.note).lowercase())
    }

    @Test
    fun noCopySaysCremaCannotInstallFirmware() {
        for (s in FirmwareBuildStatus.entries) {
            val c = firmwareCardCopy(report(s, 1333), connected = true)
            assertFalse("can’t install" in c.title + c.note)
        }
    }

    @Test
    fun aBuildBetween1333AndStable() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.OlderThanStable, 1352, update = true), connected = true)
        assertEquals("Build 1352 · older than stable", c.title)
        assertEquals("Newer: build 1358 (stable).", c.note)
        assertTrue(c.offerUpdate)
    }

    @Test
    fun anOldBuild() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.OlderThanStable, 1320, update = true), connected = true)
        assertEquals("Build 1320 · older than stable", c.title)
        assertEquals("Newer: build 1358 (stable).", c.note)
    }

    @Test
    fun build1363IsRolledBackNotNewer() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.RolledBack, 1363, update = true), connected = true)
        assertEquals("Build 1363 · withdrawn", c.title)
        assertEquals(
            "Decent withdrew this build. Its stable build is 1358. Its number is higher, but it isn’t newer than build 1358.",
            c.note,
        )
        assertTrue(c.offerUpdate)
    }

    @Test
    fun build1359IsTheNewestPreRelease() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.VendorBuild, 1359), connected = true)
        assertEquals("Build 1359 · newest, pre-release", c.title)
        assertEquals(
            "Nightly (Decenza): a build Decent made for the Decenza app. Newest on Decent’s own channels: build 1358 (stable).",
            c.note,
        )
        assertFalse(c.offerUpdate)
    }

    @Test
    fun onceDecentHasANewerStableBuild1359GetsThatOne() {
        val r = report(FirmwareBuildStatus.VendorBuild, 1359, newest = 1360u, stable = 1360u, preRelease = null, update = true)
        val c = firmwareCardCopy(r, connected = true)
        assertEquals("Build 1359 · pre-release", c.title)
        assertContains(c.note, "Newer: build 1360 (stable).")
        assertTrue(c.offerUpdate)
    }

    @Test
    fun aBuildAboveTheNewestKnown() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.NewerThanKnown, 1370), connected = true)
        assertEquals("Build 1370 · newer than Crema knows", c.title)
        assertContains(c.note, "2026-12-31")
        assertFalse(c.offerUpdate)
    }

    @Test
    fun connectedBeforeTheBuildIsRead() {
        assertEquals("Build not read yet", firmwareCardCopy(report(FirmwareBuildStatus.Unknown, null), connected = true).title)
    }

    @Test
    fun disconnected() {
        val c = firmwareCardCopy(report(FirmwareBuildStatus.Newest, 1358), connected = false)
        assertEquals("No build info", c.title)
        assertFalse(c.offerUpdate)
    }
}
