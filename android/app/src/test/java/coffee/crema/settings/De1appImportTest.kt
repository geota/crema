package coffee.crema.settings

import coffee.crema.core.HotWaterMode
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue

/**
 * Import de1app settings (#656) through the core (host build): the shared
 * fixture `settings.tdb` is planned over the prefs, and a confirmed plan
 * applied through the common-settings mapping. The plan's rules are pinned by
 * the core tests in `settings_import_plan.rs`.
 */
class De1appImportTest {
    private val fixture = File("../../core/de1-domain/tests/fixtures/de1app/settings.tdb").readText()

    @Test
    fun `the fixture plans every matched field and applies through the common mapping`() {
        val prefs = AppPrefs(idleSleepMin = 30)
        val review = assertIs<De1appImportReview.Changes>(prefs.reviewDe1appImport(fixture))
        assertEquals(
            listOf(
                "machineSchedule", "idleSleepMin", "usbChargingMode", "defaultDoseG", "qcSteamTempC",
                "qcSteamTimeS", "qcHotWaterTempC", "qcHotWaterMode", "qcHotWaterVolumeMl", "qcFlushTimeS",
            ),
            review.plan.changes.map { it.key },
        )
        assertTrue("Steam temperature: 148 °C → 160 °C" in review.body, review.body)
        assertTrue(
            "Not imported, no Crema setting takes them: Yield, Grinder model, Grinder setting, Flush flow, Keep scale on, Bluetooth addresses." in review.body,
            review.body,
        )
        assertEquals("Import 10 settings", review.confirmLabel)

        val after = prefs.withDe1appImport(review.plan)
        val schedule = after.machineSchedule!!
        assertTrue(schedule.enabled)
        assertTrue(schedule.sleeps.isNullOrEmpty(), "no daily sleep from scheduler_sleep")
        val wake = schedule.wakes!!.single()
        assertEquals(listOf(7, 5), listOf(wake.hour.toInt(), wake.minute.toInt()))
        assertEquals(listOf(720u, 720u, 720u), listOf(wake.keepAwakeMin, wake.sleepAfterUseMin, wake.sleepCapMin))
        assertEquals(60, after.idleSleepMin)
        assertEquals("smartHigh", after.usbChargingMode)
        assertEquals(18.5f, after.defaultDoseG)
        assertEquals(160f, after.qcSteamTempC)
        assertEquals(45f, after.qcSteamTimeS)
        assertEquals(85f, after.qcHotWaterTempC)
        assertEquals(HotWaterMode.Volume, after.qcHotWaterMode)
        assertEquals(200f, after.qcHotWaterVolumeMl)
        assertEquals(6f, after.qcFlushTimeS)
        // Everything else stays as it was.
        assertEquals(prefs.themeMode, after.themeMode)
        assertEquals(prefs.defaultRatio, after.defaultRatio)
        assertEquals("Imported 10 settings from de1app", de1appImportedMessage(review.plan))

        // The same file again changes nothing.
        assertEquals(De1appImportReview.Note(ALREADY_IMPORTED), after.reviewDe1appImport(fixture))
    }

    @Test
    fun `a file with nothing to use and one that is not a settings tdb say so`() {
        assertEquals(De1appImportReview.Note(NOTHING_TO_IMPORT), AppPrefs().reviewDe1appImport(""))
        assertEquals(De1appImportReview.Note(NOT_A_SETTINGS_TDB), AppPrefs().reviewDe1appImport("one {two"))
    }
}
