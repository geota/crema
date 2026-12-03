package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.performClick
import androidx.lifecycle.ViewModelStore
import coffee.crema.profiles.CremaProfile
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * #650 review: Quick Controls' pinned-profile chips on the tablet follow the
 * pick lock, as Brew's picker does. Mid-shot they are off and a tap changes
 * nothing (the tap goes through the core's load verdict as well); with
 * nothing running a tap loads.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class QuickControlsProfileChipTest {

    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After
    fun tearDown() {
        store.clear()
        VmHarness.idle()
    }

    /** The VM with profile A active and B pinned; the tablet Brew on screen. B's id. */
    private fun setUp(): Pair<MainViewModel, Pair<String, CremaProfile>> {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        val (a, b) = VmHarness.ownState(vm).profiles.filter { it.source != "custom" }.take(2)
        vm.setActiveProfile(a.id)
        if (!b.pinned) vm.togglePinProfile(b.id)
        VmHarness.idle()
        assertTrue(vm.ui.value.profiles.first { it.id == b.id }.pinned)
        return vm to (a.id to b)
    }

    /** Brew on the tablet with Quick Controls open. */
    private fun show(vm: MainViewModel) {
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onNode(hasText("Quick Controls") and hasClickAction()).performClick()
        compose.waitForIdle()
    }

    private fun chip(name: String) = compose.onNode(hasText(name) and hasClickAction(), useUnmergedTree = false)

    private fun startShot(vm: MainViewModel) {
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"ShotStarted"}],"commands":[]}""")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertTrue(vm.ui.value.shotInProgress)
    }

    @Test
    fun `mid-shot a pinned-profile chip is off and a tap leaves the active profile`() {
        val (vm, ids) = setUp()
        val (active, other) = ids
        startShot(vm)
        show(vm)
        chip(other.name).assertIsNotEnabled()
        chip(other.name).performClick()
        compose.waitForIdle()
        VmHarness.idle()
        assertEquals(active, vm.ui.value.activeProfileId)
        // The tap's own path refuses too, with the lock's note.
        vm.loadProfile(other.id)
        VmHarness.idle()
        assertEquals(active, vm.ui.value.activeProfileId)
        assertTrue(vm.ui.value.userMessages.contains("Finish the current shot first"))
    }

    @Test
    fun `with nothing running a pinned-profile chip loads its profile`() {
        val (vm, ids) = setUp()
        val other = ids.second
        show(vm)
        chip(other.name).assertIsEnabled()
        chip(other.name).performClick()
        compose.waitForIdle()
        VmHarness.idle()
        assertEquals(other.id, vm.ui.value.activeProfileId)
    }
}
