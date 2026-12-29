package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.ui.components.yieldTargetLabel
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/** What the phone's Quick Controls and the tablet's both do (#601): the yield dot, the flush, and when they are there. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class QuickControlsLayoutsTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()
    private lateinit var vm: MainViewModel

    @After fun tearDown() = VmHarness.end(store)

    private fun settle() {
        repeat(2) {
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
        }
        compose.waitForIdle()
    }

    private fun show(phone: Boolean) {
        compose.setContent {
            CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) }
        }
        compose.waitForIdle()
    }

    private fun open(phone: Boolean) {
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        show(phone)
        compose.onNode(if (phone) hasContentDescription("sliders-horizontal") else hasText("Quick Controls")).performClick()
        compose.waitForIdle()
    }

    private fun coreDotOff(): Boolean =
        coreJson.parseToJsonElement(VmHarness.bridge(vm).stopTargetsProjection()).jsonObject.getValue("weightTargetDisabled").jsonPrimitive.boolean

    /** The dot is this profile's; Stop on weight stays as it was, and another profile starts with its target on. */
    private fun dot(phone: Boolean) {
        open(phone)
        assertTrue(vm.ui.value.stopOnWeight)
        compose.onNodeWithContentDescription(yieldTargetLabel(true)).performClick()
        settle()
        assertTrue(coreDotOff())
        assertTrue(vm.ui.value.stopOnWeight, "the setting is as it was")
        compose.onNodeWithContentDescription(yieldTargetLabel(false)).assertExists()

        val ui = vm.ui.value
        vm.setActiveProfile(ui.profiles.first { it.id != ui.activeProfileId }.id)
        VmHarness.idleUntil("another profile's dot") { vm.ui.value.yieldTargetOn() == true }
        assertEquals(false, coreDotOff())

        compose.onNodeWithContentDescription(yieldTargetLabel(true)).performClick()
        settle()
        compose.onNodeWithContentDescription(yieldTargetLabel(false)).performClick()
        settle()
        assertEquals(false, coreDotOff(), "back on by hand")
    }

    @Test @Config(qualifiers = "w1280dp-h800dp") fun `the tablet's yield dot`() = dot(phone = false)
    @Test @Config(qualifiers = "w411dp-h891dp") fun `the phone's yield dot`() = dot(phone = true)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's flush sets the saved time and temperature`() {
        open(phone = true)
        // The Flush cell comes before Steam's and Water's.
        compose.onAllNodesWithText("8")[0].performScrollTo().performClick()
        settle()
        assertEquals(8f, vm.ui.value.qcFlushTimeS)
        compose.onAllNodes(hasText("TEMP") and hasClickAction())[0].performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        compose.onAllNodesWithText("88")[0].performScrollTo().performClick()
        settle()
        assertEquals(8f to 88f, vm.ui.value.run { qcFlushTimeS to qcFlushTempC })
    }

    /** With a recipe armed, its one shot (X91) or a Steam step to come (#1207) has something to set in Quick Controls. */
    private fun armed(phone: Boolean) {
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        val profile = vm.ui.value.profiles.first { it.name == "Default" }.id
        fun store(id: String, more: String) = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(
            """{"v":1,"id":"$id","name":"$id","steps":[{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"$profile","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}$more],"createdAt":1,"updatedAt":1}""",
        ))
        store("recipe:shot", "")
        val second = """,{"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"$profile","name":"Example"},"doseG":18}"""
        store("recipe:shots", second)
        store("recipe:steam", """$second,{"id":"s_steam000","kind":"steam","steamS":40}""")
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), android.os.SystemClock.elapsedRealtime().toULong()))
        show(phone)
        val label = if (phone) "sliders-horizontal" else "Quick Controls"
        fun offered() = compose.onAllNodesWithContentDescription(label).fetchSemanticsNodes().size + compose.onAllNodesWithText(label).fetchSemanticsNodes().size
        assertEquals(1, offered(), "a profile")
        fun arm(id: String, steam: Boolean) {
            VmHarness.onMain("the pick and its arm") { vm.pickRecipe(id); vm.recipeRun.arm(id) }
            VmHarness.idleUntil("$id armed") {
                // The core moves the run on, on a tick.
                VmHarness.advance(250)
                VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(android.os.SystemClock.elapsedRealtime().toULong()))
                settle()
                vm.ui.value.runnerRecipe()?.id == id && (vm.ui.value.cupSteam() != null) == steam
            }
            compose.waitForIdle()
        }
        arm("recipe:shot", steam = false)
        assertEquals(1, offered(), "one shot")
        arm("recipe:shots", steam = false)
        assertEquals(0, offered(), "two shots, no Steam step")
        arm("recipe:steam", steam = true)
        assertEquals(1, offered(), "a Steam step to come")
    }

    @Test @Config(qualifiers = "w1280dp-h800dp") fun `the tablet's Quick Controls with a recipe armed`() = armed(phone = false)
    @Test @Config(qualifiers = "w411dp-h891dp") fun `the phone's Quick Controls with a recipe armed`() = armed(phone = true)
}
