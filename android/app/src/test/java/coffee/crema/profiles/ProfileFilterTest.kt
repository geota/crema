package coffee.crema.profiles

import coffee.crema.core.ProfileStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The profile library and pickers are the core's (#623; the rules' vectors
 * run in ConformanceTest). This checks what Android maps: its profile model
 * and last-use stamps to the core's rows, the stored selections, and the
 * view back to the screens.
 */
class ProfileFilterTest {
    private val profiles = listOf(
        CremaProfile(id = "v-light", name = "Bloom", roast = "light", pinned = true),
        CremaProfile(id = "v-dark", name = "Classic", roast = "dark"),
        CremaProfile(id = "v-pour", name = "Pour", beverageType = "pourover", tags = listOf("tea")),
        CremaProfile(id = "h-light", name = "Gentle", roast = "light"),
    )
    private val hidden = setOf("h-light")

    private fun view(
        status: String = "all",
        facet: String? = null,
        sort: String = profileSortKeys.defaultKey,
        desc: Boolean = profileSortKeys.defaultDescending,
        lastUsed: Map<String, Long> = emptyMap(),
        activeId: String? = null,
    ) = profileLibraryView(profiles, hidden, lastUsed, "", status, facet, sort, desc, activeId)

    @Test
    fun `the library opens on Recent, newest first, by the last-load stamps`() {
        assertEquals("recent", profileSortKeys.defaultKey)
        assertTrue(profileSortKeys.defaultDescending)
        val v = view(lastUsed = mapOf("v-dark" to 20L, "v-pour" to 30L))
        // Pinned first, then the most recently loaded, then never loaded.
        assertEquals(listOf("v-light", "v-pour", "v-dark"), v.resolve(profiles).map { it.id })
    }

    @Test
    fun `beverage and tag chips are offered, as on web`() {
        val ids = view().facetChips.map { it.id }
        assertTrue("b:pourover" in ids)
        assertTrue("t:tea" in ids)
        assertEquals(listOf("v-pour"), view(facet = "t:tea").ids)
    }

    @Test
    fun `Hidden draws the hidden built-ins and falls back once none are hidden`() {
        assertEquals(listOf("h-light"), view(status = "hidden").ids)
        val none = profileLibraryView(profiles, emptySet(), emptyMap(), "", "hidden", null, "name", false, null)
        assertEquals(ProfileStatus.All, none.status)
        assertEquals("all", none.statusKey)
        assertFalse(none.statusChips.any { it.id == "hidden" })
    }

    @Test
    fun `an old stored sort key opens on the default`() {
        assertEquals(coffee.crema.core.ProfileSort.Recent, profileSortOf("pinned"))
        assertEquals(coffee.crema.core.ProfileSort.Name, profileSortOf("name"))
    }

    @Test
    fun `the picker ranks the loaded profile, then pinned, then store order`() {
        assertEquals(
            listOf("v-dark", "v-light", "v-pour", "h-light"),
            rankProfilesForPicker(profiles, "v-dark").map { it.id },
        )
    }
}
