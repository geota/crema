package coffee.crema.history

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * History's profile pills (X10, #643). Which go in "More…" is the core's
 * `filter_pills` (its conformance vector runs on every shell); this pins the
 * shell's plumbing: counts ride along, and a failed call hides nothing.
 */
class HistoryPillsTest {
    private val byProfile = (1..8).map { "P$it" to (10 - it) }

    @Test fun theCoresSplitKeepsEachCount() {
        val core: (String) -> String = { """{"pills":["P1","P2","P3","P4","P5","P6","P8"],"more":["P7"]}""" }
        val split = profilePills(byProfile, "P8", core)
        assertEquals(listOf("P1" to 9, "P2" to 8, "P3" to 7, "P4" to 6, "P5" to 5, "P6" to 4, "P8" to 2), split.pills)
        assertEquals(listOf("P7" to 3), split.more)
    }

    @Test fun aFailedCoreCallShowsEveryProfile() {
        val split = profilePills(byProfile, "gone") { error("no native library") }
        assertEquals(byProfile + ("gone" to 0), split.pills)
        assertEquals(emptyList<Pair<String, Int>>(), split.more)
    }
}
