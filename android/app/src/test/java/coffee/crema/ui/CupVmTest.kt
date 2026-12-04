package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CupField
import coffee.crema.core.Level
import coffee.crema.core.YieldTarget
import coffee.crema.profiles.CremaProfile
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/**
 * This cup on Android (#662), through the real view model and the host build
 * of the core: every value comes from the core's resolved cup, and an edit
 * sets one value, never the whole dial (the #735 review's early stop).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class CupVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun vm(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    /** A custom 1:2 ratio profile at 18 g, made active. */
    private fun activeRatio(vm: MainViewModel): CremaProfile {
        val full = Json(coreJson) { encodeDefaults = true }
        val base = vm.ui.value.profiles.first()
        val body = full.encodeToString(CremaProfile.serializer(), base.copy(id = "ratio-1", name = "Ratio", source = "custom", dose = 18f, yieldOut = 36f))
        val raw = JsonObject(
            full.parseToJsonElement(body).jsonObject + mapOf("yieldMode" to JsonPrimitive("ratio"), "targetRatio" to JsonPrimitive(2.0)),
        ).toString()
        runBlocking { VmHarness.library(vm).adoptCustomProfile(raw) }
        vm.setActiveProfile("ratio-1")
        VmHarness.settleCup(vm)
        return vm.ui.value.profiles.first { it.id == "ratio-1" }
    }

    /** The weight the core will stop at. */
    private fun MainViewModel.stopAt(): Float? {
        VmHarness.settleCup(this)
        return ui.value.stopTargets?.weightConfiguredG
    }

    @Test
    fun `a dose on a 1-2 profile stops at 40 g, not 36`() {
        val vm = vm()
        activeRatio(vm)
        assertEquals(36f, vm.stopAt(), "1:2 × 18 g")
        vm.setCupValue(CupField.Dose, 20.0)
        assertEquals(40f, vm.stopAt(), "1:2 × 20 g: the ratio follows the dose")
        assertEquals(40f, vm.ui.value.resolvedCup?.yieldG?.value)
        assertEquals(40.0, vm.ui.value.effectiveBrew().yieldOut, 0.01, "the grams shown are the core's")
    }

    @Test
    fun `a temperature-only edit pins no yield`() {
        val vm = vm()
        activeRatio(vm)
        vm.setCupValue(CupField.BrewTemp, 91.0)
        VmHarness.settleCup(vm)
        val cup = assertNotNull(vm.ui.value.resolvedCup)
        assertEquals(Level.Cup, cup.brewTemp.from)
        assertEquals(Level.Profile, cup.yieldG.from, "the yield is still the profile's")
        assertIs<YieldTarget.Ratio>(cup.yieldTarget)
        vm.setCupValue(CupField.Dose, 20.0)
        assertEquals(40f, vm.stopAt(), "still a ratio after the temperature edit")
    }

    @Test
    fun `a Save on a ratio profile keeps it a ratio and its grams current`() {
        val vm = vm()
        activeRatio(vm)
        vm.setCupValue(CupField.Dose, 20.0)
        VmHarness.settleCup(vm)
        vm.quickSave()
        VmHarness.settleCup(vm)
        val saved = vm.ui.value.profiles.first { it.id == "ratio-1" }
        assertEquals(20f, saved.dose)
        assertEquals(40f, saved.yieldOut, "the stored grams follow the ratio (with_ratio_yield)")
        vm.setCupValue(CupField.Dose, 21.0)
        assertEquals(42f, vm.stopAt(), "the saved profile is still a ratio")
    }

    @Test
    fun `no_profile_seeds_from_brew_defaults`() {
        val vm = vm()
        vm.ui.value.activeProfileId?.let { vm.archiveBuiltinProfile(it) }
        vm.setBrewDefaults(17f, 2.5f, 92f, 6f)
        VmHarness.settleCup(vm)
        assertNull(vm.ui.value.activeProfileId)
        val cup = assertNotNull(vm.ui.value.resolvedCup)
        assertEquals(17f, cup.dose.value)
        assertEquals(Level.Default, cup.dose.from)
        assertEquals(42.5f, cup.yieldG.value)
        assertEquals(92f, cup.brewTemp.value)
        assertEquals(17.0, vm.ui.value.effectiveBrew().dose, 0.01, "no 18 g of the shell's own")
    }

    @Test
    fun `cup_survives_reload`() {
        val first = vm()
        val p = first.ui.value.profiles.first()
        first.setActiveProfile(p.id)
        VmHarness.settleCup(first)
        first.setCupValue(CupField.Yield, p.yieldOut + 4.0)
        VmHarness.settleCup(first)
        VmHarness.idleUntil("this cup saved") {
            java.io.File(VmHarness.app().filesDir, "cup.json").let { it.exists() && "yield" in it.readText() }
        }
        VmHarness.end(store)

        val second = VmHarness.build(ViewModelStore().also { reopened = it })
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(second)
        VmHarness.awaitStartupLoaded(second)
        VmHarness.idleUntil("this cup seeded") { second.ui.value.resolvedCup?.yieldG?.from == Level.Cup }
        assertEquals(p.yieldOut + 4f, second.ui.value.resolvedCup?.yieldG?.value)
    }

    private var reopened: ViewModelStore? = null

    @After fun endReopened() { reopened?.let { VmHarness.end(it) } }
}
