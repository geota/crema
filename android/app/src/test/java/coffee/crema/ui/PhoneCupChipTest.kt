package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.lifecycle.ViewModelStore
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/** The phone's "This cup" chip has a row of its own: on the strip it hid the profile's name and took its taps. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w411dp-h891dp")
class PhoneCupChipTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    @Test
    fun `the chip sits below the profile strip`() {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        val profile = vm.ui.value.profiles.first()
        vm.pickProfile(profile.id)
        VmHarness.settleCup(vm)
        vm.setCupValue(coffee.crema.core.CupField.Dose, 20.0)
        VmHarness.settleCup(vm)
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        val name = assertNotNull(vm.ui.value.activeProfile()).name
        val strip = compose.onNode(hasText(name) and hasClickAction()).getUnclippedBoundsInRoot()
        val chip = compose.onNode(hasText("This cup", substring = true) and hasClickAction()).getUnclippedBoundsInRoot()
        assertTrue(chip.top >= strip.bottom, "chip $chip, strip $strip")
    }
}
