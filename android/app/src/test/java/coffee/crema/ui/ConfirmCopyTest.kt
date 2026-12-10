package coffee.crema.ui

import java.time.LocalDateTime
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** The confirms' words (X44): the approved table's, the same as web's `confirm-copy.ts`. Names are invented. */
class ConfirmCopyTest {
    private val zone = ZoneId.of("America/Los_Angeles")
    private fun at(y: Int, mo: Int, d: Int, h: Int, mi: Int) = LocalDateTime.of(y, mo, d, h, mi).atZone(zone).toInstant().toEpochMilli()

    @Test fun aShotIsNamedByDateAndTimeWithTheYearOnlyWhenItIsntThisOne() {
        val now = at(2026, 12, 10, 9, 0)
        assertEquals("Dec 6, 18:33", shotWhen(at(2026, 12, 6, 18, 33), now, zone))
        assertEquals("Jan 2, 2025, 07:05", shotWhen(at(2025, 1, 2, 7, 5), now, zone))
    }

    @Test fun deleteShotNamesTheShotAndFollowsTheVisualizerChoice() {
        assertEquals(
            "“Placeholder Bloom” from Dec 6, 18:33 will be removed from this device. This can’t be undone.",
            deleteShotBody("Placeholder Bloom", "Dec 6, 18:33", pinned = false, remote = false),
        )
        assertEquals(
            "“Placeholder Bloom” from Dec 6, 18:33 will be removed from this device and from Visualizer. It’s pinned. This can’t be undone.",
            deleteShotBody("Placeholder Bloom", "Dec 6, 18:33", pinned = true, remote = true),
        )
    }

    @Test fun deleteBagAndRoasterSayBagAndNameTheObject() {
        assertEquals("“Synthetic Espresso” will be removed from this device. This can’t be undone.", deleteBagBody("Synthetic Espresso", false))
        assertEquals("“Test Roastery” will be removed. Its 2 bags stay in your library, with no roaster.", deleteRoasterBody("Test Roastery", 2, cascade = false, remote = false))
        assertEquals(
            "“Test Roastery” and its 1 bag will be removed from this device and from Visualizer. This can’t be undone.",
            deleteRoasterBody("Test Roastery", 1, cascade = true, remote = true),
        )
        assertEquals("Delete roaster and 2 bags", deleteRoasterLabel(2, cascade = true))
        assertEquals("Delete", deleteRoasterLabel(2, cascade = false))
    }

    @Test fun noBodyRepeatsATypedWord() {
        val bodies = listOf(
            ERASE_ALL_TEXT.body, mainsVoltageText(230).body, mainsFrequencyText(50).body,
            calibrateText("pressure").body, setFlowDefaultText("1.05").body,
        )
        for (b in bodies) assertTrue("Type" !in b && "type “" !in b, b)
    }

    @Test fun resetPreferencesKeepsTheLibraryAndSaysBag() {
        assertEquals("Reset preferences?", RESET_PREFERENCES_TEXT.title)
        assertTrue("bags" in RESET_PREFERENCES_TEXT.body && "beans" !in RESET_PREFERENCES_TEXT.body)
    }

    @Test fun everyTitleIsAQuestion() {
        val titles = listOf(
            ERASE_ALL_TEXT, RESET_PREFERENCES_TEXT, DISCONNECT_WHILE_POURING_TEXT, deleteCapturesText(3),
            maintenanceText("descale"), maintenanceText("clean"), maintenanceText("rinse"),
            mainsVoltageText(120), mainsFrequencyText(60), calibrateText("flow"), setFlowDefaultText("1.00"),
        ).map { it.title } + listOf(FORGET_REMOTE_TITLE, FORGET_HUB_TITLE, RESET_KEY_TITLE)
        for (t in titles) assertTrue(t.endsWith("?"), t)
    }

    @Test fun freeUpAsksWithTheTableWords() {
        assertEquals(
            "Delete 3 shots older than Jan 1, 2026 from this device, about 3.0 MB? 1 pinned shot older than that stays. " +
                "Copies on Visualizer stay there and won’t come back with a sync. Bag weights don’t change. This can’t be undone.",
            freeUpQuestion(3, "Jan 1, 2026", "3.0 MB", 1),
        )
    }
}
