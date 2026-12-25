package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CupField
import coffee.crema.core.Level
import coffee.crema.core.YieldTarget
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.toEdit
import kotlinx.coroutines.launch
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
import kotlin.test.assertTrue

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
        vm.quickSave(); VmHarness.settleCup(vm)
        VmHarness.settleCup(vm)
        val saved = vm.ui.value.profiles.first { it.id == "ratio-1" }
        assertEquals(20f, saved.dose)
        assertEquals(40f, saved.yieldOut, "the stored grams follow the ratio (with_ratio_yield)")
        vm.setCupValue(CupField.Dose, 21.0)
        assertEquals(42f, vm.stopAt(), "the saved profile is still a ratio")
    }

    /** Main doesn't wait for the core while a Save reads the cup (#1390). */
    @Test
    fun `a dial turned while a Save is on its way stays this cup's`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        VmHarness.settleCup(vm)
        val hold = java.util.concurrent.CountDownLatch(1)
        kotlinx.coroutines.CoroutineScope(VmHarness.coreLane(vm).dispatcher).launch { hold.await() }
        vm.quickSave()
        vm.setCupValue(CupField.Yield, 41.0)
        VmHarness.idle()
        hold.countDown()
        VmHarness.settleCup(vm); VmHarness.settleCup(vm)
        assertEquals(40f, vm.ui.value.profiles.first { it.id == "grams-1" }.yieldOut)
        assertEquals(41f to Level.Cup, vm.ui.value.resolvedCup?.yieldG?.let { it.value to it.from })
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

    /** A custom grams profile at 18 g / 36 g, made active. */
    private fun activeGrams(vm: MainViewModel, id: String = "grams-1", name: String = "Mine"): CremaProfile {
        val full = Json(coreJson) { encodeDefaults = true }
        val base = vm.ui.value.profiles.first()
        val raw = full.encodeToString(CremaProfile.serializer(), base.copy(id = id, name = name, source = "custom", dose = 18f, yieldOut = 36f))
        runBlocking { VmHarness.library(vm).adoptCustomProfile(raw) }
        vm.setActiveProfile(id)
        VmHarness.settleCup(vm)
        return vm.ui.value.profiles.first { it.id == id }
    }

    @Test
    fun `ratio_toggle_writes_ratio_and_keeps_the_number`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Yield, 37.0)
        VmHarness.settleCup(vm)
        vm.setCupYieldMode(coffee.crema.core.YieldMode.Ratio)
        VmHarness.settleCup(vm)
        val cup = assertNotNull(vm.ui.value.resolvedCup)
        assertIs<YieldTarget.Ratio>(cup.yieldTarget)
        assertEquals(37f, cup.yieldG.value, "the same 37 g")
        vm.setCupValue(CupField.Dose, 20.0)
        assertEquals(41.2f, vm.stopAt(), "37/18 × 20, up to the tenth: the ratio follows the dose")
        vm.setCupYieldMode(coffee.crema.core.YieldMode.Grams)
        VmHarness.settleCup(vm)
        assertEquals(YieldTarget.Grams(41.2f), vm.ui.value.resolvedCup?.yieldTarget)
    }

    @Test
    fun `save_label_names_destination`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Dose, 19.0)
        VmHarness.settleCup(vm)
        assertEquals("Save to Mine", vm.ui.value.quickSavePlan().label)
        val builtin = vm.ui.value.profiles.first { it.source != "custom" }
        vm.setActiveProfile(builtin.id)
        VmHarness.settleCup(vm)
        vm.setCupValue(CupField.Dose, builtin.dose + 1.0)
        VmHarness.settleCup(vm)
        assertEquals("Save copy\u2026", vm.ui.value.quickSavePlan().label)
    }

    @Test
    fun `profile_pick_message_offers_undo_and_restores`() {
        val vm = vm()
        val a = activeGrams(vm, "pick-a", "A")
        activeGrams(vm, "pick-b", "Blooming")
        vm.setActiveProfile(a.id)
        VmHarness.settleCup(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        vm.setCupValue(CupField.BrewTemp, 94.0)
        VmHarness.settleCup(vm)
        vm.setActiveProfile("pick-b")
        VmHarness.settleCup(vm)
        val notice = assertNotNull(vm.ui.value.cupPickUndo, "the pick says what it cleared")
        assertEquals("Blooming \u00b7 this cup\u2019s 40 g, 94 \u00b0C cleared", notice.message)
        assertEquals(36f, vm.ui.value.resolvedCup?.yieldG?.value)
        vm.undoCupPick(notice.seq)
        VmHarness.settleCup(vm)
        assertEquals(a.id, vm.ui.value.activeProfileId, "the profile before the pick")
        assertEquals(40f, vm.ui.value.resolvedCup?.yieldG?.value, "and this cup on it")
        assertEquals(94f, vm.ui.value.resolvedCup?.brewTemp?.value)
        assertNull(vm.ui.value.cupPickUndo)
    }

    @Test
    fun `a pick that cleared nothing has no message`() {
        val vm = vm()
        activeGrams(vm, "pick-a", "A")
        activeGrams(vm, "pick-b", "Blooming")
        assertNull(vm.ui.value.cupPickUndo)
    }

    @Test
    fun `the editor's toggle saves a ratio profile`() {
        val vm = vm()
        val p = activeGrams(vm)
        vm.startEditProfile(p.id, coffee.crema.core.SaveOrigin.Library)
        VmHarness.idle()
        val (ratio, grams) = coffee.crema.ui.screens.switchEditorYield(null, 18.0, 36.0)
        assertEquals(2.0, ratio)
        assertEquals(36.0, grams)
        vm.saveProfile(
            id = p.id, name = p.name, roast = p.roast, tags = p.tags, pinned = p.pinned, notes = p.notes,
            author = p.author, beverageType = p.beverageType, dose = 18f, yieldOut = 36f, brewTemp = p.brewTemp,
            maxTotalVolumeMl = p.maxTotalVolumeMl, preinfuseStepCount = p.preinfuseStepCount,
            tankTemperatureC = p.tankTemperatureC, segments = p.segments.map { it.toEdit(p.brewTemp) },
            targetRatio = ratio?.toFloat(), yieldModeEdited = true,
        )
        VmHarness.settleCup(vm)
        val saved = vm.ui.value.profiles.first { it.id == p.id }
        assertEquals("ratio", saved.yieldMode)
        vm.setCupValue(CupField.Dose, 20.0)
        assertEquals(40f, vm.stopAt(), "a ratio profile: the yield follows the dose")
    }

    private fun bridgeOf(vm: MainViewModel): coffee.crema.core.CremaBridge {
        val field = MainViewModel::class.java.declaredFields.single { it.type == coffee.crema.core.CremaBridge::class.java }
        field.isAccessible = true
        return field.get(vm) as coffee.crema.core.CremaBridge
    }

    @Test
    fun `kept_shot_shows_reset_line_and_clears_italics`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        vm.setCupValue(CupField.BrewTemp, 94.0)
        VmHarness.settleCup(vm)
        val before = assertNotNull(vm.cupView())
        assertEquals("This cup \u00b7 40 g \u00b7 94 \u00b0C", before.chip)
        // A kept shot: Espresso, then Idle 11 s later.
        VmHarness.drainCoreLane(vm)
        val bridge = bridgeOf(vm)
        bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(2, 0), 12_000uL)
        val after = assertNotNull(vm.cupView())
        assertNull(after.chip, "the italics clear")
        val line = after.lines.single()
        assertTrue(line.text.startsWith("Back to 36 g \u00b7 "), line.text)
        assertEquals(coffee.crema.core.CupLineAction.Save, line.action)
    }

    @Test
    fun `aborted_shot_keeps_changes`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        VmHarness.settleCup(vm)
        // 4 s in Espresso: discarded as aborted, so this cup stays.
        VmHarness.drainCoreLane(vm)
        val bridge = bridgeOf(vm)
        bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(2, 0), 5_000uL)
        VmHarness.settleCup(vm)
        assertEquals("This cup \u00b7 40 g", assertNotNull(vm.cupView()).chip)
        assertEquals(40f, vm.ui.value.resolvedCup?.yieldG?.value)
    }

    /** #639: the Scale screen's dose target is the resolved dose Brew shows. */
    @Test
    fun `scale_target_equals_resolved_dose`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Dose, 19.5)
        VmHarness.settleCup(vm)
        assertEquals(19.5f, vm.ui.value.resolvedCup?.dose?.value)
        assertEquals(19.5, vm.ui.value.effectiveBrew().dose, 0.001, "ScaleScreen's target")
    }

    /** #806 review: a pick's Undo goes back to the profile before only when
     *  its cup came back; after a change on the new profile (which closes the
     *  core's Undo) the pick stays. */
    @Test
    fun `a pick's Undo stays when nothing came back`() {
        val vm = vm()
        val a = activeGrams(vm, "pick-a", "A")
        activeGrams(vm, "pick-b", "Blooming")
        vm.setActiveProfile(a.id)
        VmHarness.settleCup(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        VmHarness.settleCup(vm)
        vm.setActiveProfile("pick-b")
        VmHarness.settleCup(vm)
        val notice = assertNotNull(vm.ui.value.cupPickUndo)
        vm.setCupValue(CupField.BrewTemp, 95.0)
        VmHarness.settleCup(vm)
        vm.undoCupPick(notice.seq)
        VmHarness.settleCup(vm)
        VmHarness.idle()
        assertEquals("pick-b", vm.ui.value.activeProfileId, "the pick stays")
        assertEquals(95f, vm.ui.value.resolvedCup?.brewTemp?.value, "and the new change")
    }

    /** #806 review: Undo says whether anything came back, so the ready
     *  card's Save saves nothing later on its own when it didn't. */
    @Test
    fun `undoCupEnd reports whether the cup came back`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        VmHarness.settleCup(vm)
        vm.resetAllCup()
        VmHarness.settleCup(vm)
        var restored: Boolean? = null
        vm.undoCupEnd { restored = it }
        VmHarness.settleCup(vm)
        VmHarness.idleUntil("the answer") { restored != null }
        assertEquals(true, restored)
        vm.resetAllCup()
        VmHarness.settleCup(vm)
        vm.setCupValue(CupField.BrewTemp, 95.0)
        VmHarness.settleCup(vm)
        restored = null
        vm.undoCupEnd { restored = it }
        VmHarness.settleCup(vm)
        VmHarness.idleUntil("the answer") { restored != null }
        assertEquals(false, restored, "a change since closed the Undo")
    }

    /** #806 review: a value's ↺ Undo yields to a newer edit of that value. */
    @Test
    fun `a value's reset Undo keeps a newer edit`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        VmHarness.settleCup(vm)
        vm.resetCupItem(assertNotNull(vm.cupView()).items.first { it.field == CupField.Yield })
        VmHarness.settleCup(vm)
        val notice = assertNotNull(vm.ui.value.cupResetUndo)
        vm.setCupValue(CupField.Yield, 42.0)
        VmHarness.settleCup(vm)
        vm.undoCupReset(notice.seq)
        VmHarness.settleCup(vm)
        assertEquals(42f, vm.ui.value.resolvedCup?.yieldG?.value, "the newer 42 g stays")
    }

    @Test
    fun `the chip's reset of one value has an Undo that sets it back`() {
        val vm = vm()
        activeGrams(vm)
        vm.setCupValue(CupField.Yield, 40.0)
        vm.setCupValue(CupField.BrewTemp, 94.0)
        VmHarness.settleCup(vm)
        val item = assertNotNull(vm.cupView()).items.first { it.field == CupField.Yield }
        vm.resetCupItem(item)
        VmHarness.settleCup(vm)
        assertEquals(36f, vm.ui.value.resolvedCup?.yieldG?.value)
        val notice = assertNotNull(vm.ui.value.cupResetUndo)
        assertEquals("Yield 40 g reset", notice.message)
        vm.undoCupReset(notice.seq)
        VmHarness.settleCup(vm)
        assertEquals(40f, vm.ui.value.resolvedCup?.yieldG?.value)
        // Reset all, and its Undo (the core's).
        vm.resetAllCup()
        VmHarness.settleCup(vm)
        assertEquals(false, vm.ui.value.hasCupChanges())
        vm.undoCupReset(assertNotNull(vm.ui.value.cupResetUndo).seq)
        VmHarness.settleCup(vm)
        assertEquals(40f, vm.ui.value.resolvedCup?.yieldG?.value)
        assertEquals(94f, vm.ui.value.resolvedCup?.brewTemp?.value)
    }

    private var reopened: ViewModelStore? = null

    @After fun endReopened() { reopened?.let { VmHarness.end(it) } }
}
