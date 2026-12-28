package coffee.crema.ui

import androidx.activity.ComponentDialog
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.core.app.ApplicationProvider
import coffee.crema.SessionEnd
import coffee.crema.SessionMode
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * The sheets the activity holds over every page (#1494): closing one holds
 * Brew's buttons back a moment, as a page's own does, so the second tap of a
 * double beside it starts nothing.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = SessionTestApp::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class OverlayPressGuardTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val app: SessionTestApp get() = ApplicationProvider.getApplicationContext()
    private lateinit var vm: MainViewModel

    @Before
    fun open() {
        vm = VmHarness.buildWith { app.session(SessionMode.Activity) }
        VmHarness.awaitStartupLoaded(vm)
        Robolectric.buildActivity(MainActivity::class.java).setup()
        VmHarness.idle()
    }

    @After
    fun tearDown() {
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
    }

    private fun holdsBack(close: () -> Unit) {
        VmHarness.advance(5_000)
        compose.waitForIdle()
        assertTrue(vm.pressGuard.takesUncovered("brew-water"))
        close()
        VmHarness.idle()
        compose.waitForIdle()
        assertFalse(vm.pressGuard.takesUncovered("brew-water"))
        VmHarness.advance(1_100)
        assertTrue(vm.pressGuard.takesUncovered("brew-water"))
    }

    @Test
    fun `closing Calibrate steam holds the start buttons back`() {
        vm.steamMilk.openCalibration()
        VmHarness.idleUntil("the sheet") { compose.waitForIdle(); ShadowDialog.getLatestDialog()?.isShowing == true }
        holdsBack { (assertNotNull(ShadowDialog.getLatestDialog()) as ComponentDialog).onBackPressedDispatcher.onBackPressed() }
        assertTrue(vm.ui.value.steamMilk.draft == null)
    }

    @Test
    fun `closing the profile's flow calibration holds the start buttons back`() {
        vm.flowCal.open(vm.ui.value.profiles.first().id)
        val dismiss = SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)
        VmHarness.idleUntil("the sheet") { compose.waitForIdle(); compose.onAllNodes(dismiss).fetchSemanticsNodes().isNotEmpty() }
        holdsBack { compose.onNode(dismiss).performSemanticsAction(SemanticsActions.Dismiss) }
        assertTrue(vm.flowCal.ui.value.sheet == null)
    }
}
