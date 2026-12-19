package coffee.crema.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.core.BagGrind
import coffee.crema.core.GrindScale
import coffee.crema.core.Grinder
import coffee.crema.ui.phone.PhoneBeanEditScreen
import coffee.crema.ui.screens.BeanEditScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals

/**
 * #1099 review: the bag editor's Save keeps an rpm typed into a field that
 * still has focus (no Done, no tap elsewhere), as web's blur does: Save
 * commits the focused field before it reads the draft. Both editors.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class BagGrindSettingsSaveTest {

    @Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val store = ViewModelStore()

    @After
    fun tearDown() {
        VmHarness.end(store)
    }

    private val motto = Grinder(
        id = "grinder:motto", name = "Placeholder Motto", scale = GrindScale(0f, 999f, 1f, "μm"),
        presetId = "bookoo-motto-80", updatedAt = 1L,
    )
    private val bag = newBean("Placeholder Blend", null, 6, "2026-11-01", 0L).copy(
        id = "bean:b",
        grinds = listOf(BagGrind(motto.id, motto.name, "450", starred = true)),
    )

    private fun vm(): MainViewModel {
        val library = BeanLibrary(listOf(bag), emptyList(), activeBeanId = null, grinders = listOf(motto))
        File(VmHarness.app().filesDir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), library))
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        return vm
    }

    private fun typeRpmAndSave(vm: MainViewModel, screen: @Composable () -> Unit, save: () -> Unit) {
        vm.startEditBean(bag.id)
        compose.setContent { CremaTheme { screen() } }
        compose.waitForIdle()
        val tag = "${motto.name} grind rpm"
        val field = compose.onNode(hasSetTextAction() and (hasTestTag(tag) or hasAnyAncestor(hasTestTag(tag))))
        field.performScrollTo()
        field.performClick()
        field.performTextInput("1200")
        save()
        compose.waitForIdle()
        VmHarness.idle()
        val row = VmHarness.ownState(vm).beans.single().grinds!!.single()
        assertEquals(1200, row.settings?.jsonObject?.get("grindRpm")?.jsonPrimitive?.int, "$row")
    }

    @Test
    fun `tablet Save keeps the rpm still being typed`() {
        val vm = vm()
        typeRpmAndSave(vm, { BeanEditScreen(vm, onBack = {}) }) { compose.onNodeWithText("Save").performClick() }
    }

    @Test
    fun `phone Save keeps the rpm still being typed`() {
        val vm = vm()
        typeRpmAndSave(vm, { PhoneBeanEditScreen(vm, onBack = {}) }) { compose.onNodeWithText("Save").performClick() }
    }
}
