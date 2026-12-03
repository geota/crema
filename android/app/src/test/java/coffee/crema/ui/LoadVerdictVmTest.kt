package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.core.SaveOrigin
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.toEdit
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * One load rule for every entry point (#607), through the real view model and
 * the host build of the core:
 *  - #646: the editor's Save loads only when opened from Brew; a library save
 *    leaves the active profile and offers "Load now";
 *  - #611: a Quick Save copy made during a shot is saved, not made active;
 *  - #650: Profiles "Load", History "Load profile only" and "Load now" are
 *    refused mid-shot with the lock's note, as Brew's picker is.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class LoadVerdictVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() { store.clear(); VmHarness.idle() }

    private val shotNote = "Finish the current shot first"

    private fun vm(): MainViewModel {
        val bag = newBean("a", null, null, null, 0L).copy(id = "a", name = "Bag a", grinderSetting = "4", updatedAt = 1L)
        File(VmHarness.app().filesDir, "beanLibrary.json")
            .writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(listOf(bag), emptyList(), "a")))
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun MainViewModel.builtins() = ui.value.profiles.filter { it.source != "custom" }
    private fun MainViewModel.active() = ui.value.activeProfileId

    private fun startShot(vm: MainViewModel) {
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"ShotStarted"}],"commands":[]}""")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertTrue(vm.ui.value.shotInProgress)
    }

    /** Save as the editor screens do, from the fields they seeded from [p]. */
    private fun MainViewModel.saveAsEditor(p: CremaProfile, name: String = p.name) = saveProfile(
        id = p.id,
        name = name,
        roast = p.roast,
        tags = p.tags.filterNot { it.equals("Built-in", ignoreCase = true) },
        pinned = p.pinned,
        notes = p.notes,
        author = p.author,
        beverageType = p.beverageType,
        dose = p.dose.toDouble().toFloat(),
        yieldOut = p.yieldOut.toDouble().toFloat(),
        brewTemp = p.brewTemp.toDouble().toFloat(),
        maxTotalVolumeMl = p.maxTotalVolumeMl,
        preinfuseStepCount = p.preinfuseStepCount,
        tankTemperatureC = p.tankTemperatureC.toDouble().toFloat(),
        segments = p.segments.map { it.toEdit(p.brewTemp) },
    )

    /** A new profile from [origin], saved as [name]; its id. */
    private fun MainViewModel.saveNew(origin: SaveOrigin, name: String): String {
        startNewProfile(origin)
        VmHarness.idle()
        val draft = assertNotNull(ui.value.draftProfile)
        saveAsEditor(draft, name)
        VmHarness.idle()
        return draft.id
    }

    // ── #646: the editor's Save ─────────────────────────────────────────

    @Test
    fun `a library save leaves the active profile and offers Load now, which loads it`() {
        val vm = vm()
        val a = vm.builtins().first()
        vm.setActiveProfile(a.id); VmHarness.idle()
        val b = vm.saveNew(SaveOrigin.Library, "Library B")
        assertEquals(a.id, vm.active(), "a library save doesn't load")
        val offer = assertNotNull(vm.ui.value.loadNowOffer)
        assertEquals("Saved “Library B”", offer.message)
        assertEquals(b, offer.profileId)

        vm.loadNow(offer.seq); VmHarness.idle()
        assertEquals(b, vm.active(), "Load now loads it")
        assertNull(vm.ui.value.loadNowOffer)
    }

    @Test
    fun `a library duplicate and the editor's own Duplicate don't load`() {
        val vm = vm()
        val a = vm.builtins().first()
        vm.setActiveProfile(a.id); VmHarness.idle()
        vm.duplicateProfile(a.id, SaveOrigin.Library); VmHarness.idle()
        val first = assertNotNull(vm.ui.value.draftProfile)
        vm.duplicateInEditor(first.id); VmHarness.idle()
        val copy = assertNotNull(vm.ui.value.draftProfile)
        vm.saveAsEditor(copy, "Copy of copy"); VmHarness.idle()
        assertEquals(a.id, vm.active(), "the editor's Duplicate keeps the library origin")
        assertNotNull(vm.ui.value.loadNowOffer)
    }

    @Test
    fun `a save from Brew loads it`() {
        val vm = vm()
        val a = vm.builtins().first()
        vm.setActiveProfile(a.id); VmHarness.idle()
        val b = vm.saveNew(SaveOrigin.Brew, "Brew B")
        assertEquals(b, vm.active())
        assertNull(vm.ui.value.loadNowOffer)
    }

    @Test
    fun `a save from Brew during a shot is held back and offers Load now, refused until the shot ends`() {
        val vm = vm()
        val a = vm.builtins().first()
        vm.setActiveProfile(a.id); VmHarness.idle()
        startShot(vm)
        val b = vm.saveNew(SaveOrigin.Brew, "Brew B")
        assertEquals(a.id, vm.active(), "not loaded mid-shot")
        val offer = assertNotNull(vm.ui.value.loadNowOffer)
        assertEquals("Saved “Brew B” · $shotNote", offer.message)
        assertEquals(b, offer.profileId)

        vm.loadNow(offer.seq); VmHarness.idle()
        assertEquals(a.id, vm.active(), "Load now is refused mid-shot")
        assertTrue(shotNote in vm.ui.value.userMessages, "${vm.ui.value.userMessages}")
    }

    /** The stop target the core arms from the active profile it was handed: its yield. */
    private fun MainViewModel.coreYield(): Float? {
        VmHarness.drainCoreLane(this)
        VmHarness.idle()
        return ui.value.stopTargets?.weightConfiguredG
    }

    @Test
    fun `an in-place library edit of the active profile keeps it, offers no Load now, and reaches the core`() {
        val vm = vm()
        val mine = activeCustom(vm)
        assertEquals(mine.yieldOut.toFloat(), vm.coreYield(), "the core holds the active profile's yield")
        val edited = mine.copy(yieldOut = mine.yieldOut + 4)
        vm.startEditProfile(mine.id, SaveOrigin.Library); VmHarness.idle()
        vm.saveAsEditor(edited); VmHarness.idle()
        assertEquals(mine.id, vm.active())
        assertNull(vm.ui.value.loadNowOffer, "it is already loaded")
        assertEquals(edited.yieldOut.toFloat(), vm.coreYield(), "the edited profile reaches the core")
    }

    @Test
    fun `an in-place Brew edit of the active profile during a shot offers no Load now and reaches the core`() {
        val vm = vm()
        val mine = activeCustom(vm)
        startShot(vm)
        val edited = mine.copy(yieldOut = mine.yieldOut + 4)
        vm.startEditProfile(mine.id, SaveOrigin.Brew); VmHarness.idle()
        vm.saveAsEditor(edited); VmHarness.idle()
        assertEquals(mine.id, vm.active())
        assertNull(vm.ui.value.loadNowOffer)
        assertEquals(edited.yieldOut.toFloat(), vm.coreYield())
    }

    // ── #611: Quick Save's copy ─────────────────────────────────────────

    private fun activeCustom(vm: MainViewModel, id: String = "custom-a"): CremaProfile {
        val full = Json(coreJson) { encodeDefaults = true }
        val base = vm.builtins().first()
        val raw = full.encodeToString(CremaProfile.serializer(), base.copy(id = id, name = "Mine", source = "custom"))
        runBlocking { VmHarness.library(vm).adoptCustomProfile(raw) }
        vm.setActiveProfile(id)
        VmHarness.idle()
        return vm.ui.value.profiles.first { it.id == id }
    }

    private fun dialDose(vm: MainViewModel) {
        val p = assertNotNull(vm.ui.value.activeProfile())
        vm.quickAdjustBrew(p.dose + 1.0, p.yieldOut.toDouble(), vm.brewDial()?.anchor ?: p.brewTemp.toDouble(), null)
        VmHarness.idle()
        assertNotNull(vm.ui.value.brewParams)
    }

    @Test
    fun `Save as new during a shot saves the copy and leaves the active profile`() {
        val vm = vm()
        val custom = activeCustom(vm)
        dialDose(vm)
        startShot(vm)
        val plan = vm.ui.value.quickSavePlan()
        assertTrue(plan.offersSaveAsNew)
        assertEquals(false, plan.activateCopy)
        vm.quickSave("Mine stronger", asNew = true); VmHarness.idle()
        val copy = vm.ui.value.profiles.single { it.name == "Mine stronger" }
        assertEquals(custom.id, vm.active(), "the running shot's profile stays")
        val offer = assertNotNull(vm.ui.value.loadNowOffer)
        assertEquals(copy.id, offer.profileId)
        assertEquals("Saved “Mine stronger” · $shotNote", offer.message)
    }

    @Test
    fun `Save as new with nothing running makes the copy active`() {
        val vm = vm()
        activeCustom(vm)
        dialDose(vm)
        assertTrue(vm.ui.value.quickSavePlan().activateCopy)
        vm.quickSave("Mine stronger", asNew = true); VmHarness.idle()
        val copy = vm.ui.value.profiles.single { it.name == "Mine stronger" }
        assertEquals(copy.id, vm.active())
        assertNull(vm.ui.value.loadNowOffer)
    }

    // ── #650: explicit loads ────────────────────────────────────────────

    @Test
    fun `Profiles Load and Load profile only are refused mid-shot with the lock's note`() {
        val vm = vm()
        val (a, b) = vm.builtins().take(2)
        vm.setActiveProfile(a.id); VmHarness.idle()
        startShot(vm)

        assertEquals(false, vm.loadProfile(b.id)); VmHarness.idle()
        assertEquals(a.id, vm.active())
        assertTrue(shotNote in vm.ui.value.userMessages, "${vm.ui.value.userMessages}")

        vm.loadProfileOnBrew(b.name); VmHarness.idle()
        assertEquals(a.id, vm.active())
        assertTrue(vm.ui.value.userMessages.none { it.startsWith("Loaded ") }, "${vm.ui.value.userMessages}")
    }

    @Test
    fun `with nothing running, Profiles Load and Load profile only load`() {
        val vm = vm()
        val (a, b, c) = vm.builtins().take(3)
        vm.setActiveProfile(a.id); VmHarness.idle()
        assertEquals(true, vm.loadProfile(b.id)); VmHarness.idle()
        assertEquals(b.id, vm.active())
        vm.loadProfileOnBrew(c.name); VmHarness.idle()
        assertEquals(c.id, vm.active())
        assertTrue("Loaded “${c.name}” on Brew" in vm.ui.value.userMessages, "${vm.ui.value.userMessages}")
    }

    @Test
    fun `a guided brew refuses a load with its own note`() {
        assertEquals(
            coffee.crema.core.ProfileLoadVerdict(load = false, message = "Finish the current brew first"),
            MainUiState(guidedBrew = MainUiState().guidedBrew.copy(phase = "running")).profileLoadVerdict(),
        )
        assertEquals(coffee.crema.core.ProfileLoadVerdict(load = true), MainUiState().profileLoadVerdict())
        assertEquals(false, MainUiState(shotStarting = true).profileLoadVerdict().load, "a shot's start holds it too")
    }
}
