package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.core.ShotBean
import coffee.crema.history.Edit
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import coffee.crema.history.isManualLog
import coffee.crema.history.methodRatioLabel
import coffee.crema.ui.components.shotDoseCaption
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * Shot detail's one save model (X43, amended 2026-12-10), through the real
 * view model and the host build of the core: every field edit waits in the
 * draft, nothing is written, moved or sent before Save, one Save is one row
 * save, one bag re-settle, one PATCH and one Decent re-send, Discard drops it
 * all, and a Save that changes nothing does nothing. The bags follow the
 * row's recorded take: a new bag credits the old one what the row took and
 * debits the new one, a new dose with it re-settles the new bag, and a
 * replay, a mirror copy or a remote moves none.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotEditsVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @After
    fun tearDown() {
        VmHarness.end(store)
        fixture.kill()
    }

    private val weighed = buildJsonObject {
        put("grams", 18f)
        put("atMs", 1_699_999_990_000L)
        put("scale", "Lunar")
    }

    private fun bag(id: String, remaining: Float = 200f, size: Float = 250f) =
        newBean(id, null, null, null, 0L).copy(id = id, name = "Bag $id", remaining = remaining, bagSize = size)

    /** An uploaded machine shot of 18 g that took 18 g from bag "a". */
    private fun shot(id: String = "s", beanId: String? = "a", doseG: Float = 18f, bagDebit: Float? = 18f) = StoredShot(
        id = id,
        completedAtMs = 1_700_000_000_000,
        durationMs = 28_000,
        doseG = doseG,
        yieldG = 36f,
        bagDebitG = bagDebit,
        bean = beanId?.let { ShotBean(beanId = it, name = "Bag $it") },
        doseSource = "scale",
        doseWeighed = weighed,
        rating = 3,
        notes = "Bright",
        barista = "Robin",
        tags = listOf("kenya"),
        grindSetting = "12",
        visualizerId = "viz-$id",
    )

    private fun vmWith(beans: List<coffee.crema.core.Bean>, shots: List<StoredShot>): MainViewModel {
        val library = BeanLibrary(beans, emptyList(), beans.firstOrNull()?.id)
        File(VmHarness.app().filesDir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), library))
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(shots) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun MainViewModel.remaining(id: String) = VmHarness.ownState(this).beans.single { it.id == id }.remaining

    private fun MainViewModel.row(id: String = "s") = VmHarness.rows(this).single { it.id == id }

    /** Saves, PATCHes and Decent re-sends so far. */
    private fun MainViewModel.counts() = shotEditCounts.let { Triple(it.historySaves, it.patches, it.decentResends) }

    /** Rating, notes, tags, grind, barista, privacy and the dose, stepped. */
    private fun MainViewModel.editMany() {
        val row = row()
        editShot("s") { it.copy(rating = 5, notes = "Juicy", privacy = Edit("private"), barista = Edit("Sam")) }
        editShotTags(row, listOf("kenya", "washed"))
        editShotGrind(shotEdits.shown(row), 13.0, coffee.crema.beans.DEFAULT_GRIND_SCALE)
        editShotDose(row, 18.5f)
        editShotDose(row, 20f)
    }

    @Test
    fun `nothing is written, moved or sent before Save`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val before = vm.row()
        val counts = vm.counts()
        vm.editMany()
        VmHarness.idle()
        assertSame(before, vm.row(), "the row waits for Save")
        assertEquals(200f, vm.remaining("a"))
        assertEquals(counts, vm.counts(), "no save, PATCH or re-send")
        assertNull(vm.visualizer.pendingEditFor("s"), "nothing marked for Visualizer")
        assertTrue(vm.shotEdits.unsaved(before))
        // The detail shows what Save would store: the ratio reads the pending dose.
        val shown = vm.shotEdits.shown(before)
        assertEquals(20f, shown.doseG)
        assertEquals("typed", shown.doseSource)
        assertEquals("1:1.8", shown.methodRatioLabel())
    }

    @Test
    fun `one Save is one write, one re-settle, one PATCH and one Decent re-send`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        vm.editMany()
        val (saves, patches, decent) = vm.counts()
        assertTrue(vm.saveShotEdits("s"))
        assertEquals(Triple(saves + 1, patches + 1, decent + 1), vm.counts(), "one of each for seven fields")
        VmHarness.idle()
        val row = vm.row()
        assertEquals(5, row.rating)
        assertEquals("Juicy", row.notes)
        assertEquals("private", row.privacy)
        assertEquals("Sam", row.barista)
        assertEquals(listOf("kenya", "washed"), row.tags)
        assertEquals("13", row.grindSetting)
        assertEquals(20f, row.doseG)
        assertEquals("typed", row.doseSource)
        assertEquals(weighed, row.doseWeighed, "the weighed capture stays")
        assertEquals(198f, vm.remaining("a"), "only the extra 2 g came from the bag")
        assertEquals(20f, row.bagDebitG)
        val marks = vm.visualizer.pendingEditFor("s")!!
        assertTrue(marks.annotations)
        assertTrue(marks.barista)
        assertEquals(listOf("washed"), marks.tags?.add)
        assertNull(vm.shotEdits.draft, "the draft goes with the Save")
    }

    @Test
    fun `Discard reverts every field`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val before = vm.row()
        val gen = vm.shotEdits.generation
        vm.editMany()
        vm.editShotBean(before, null)
        vm.discardShotEdits()
        assertNull(vm.shotEdits.draft)
        assertFalse(vm.shotEdits.unsaved(before))
        assertEquals(gen + 1, vm.shotEdits.generation, "the fields reset")
        // A field flushing as it leaves, for the old generation, is dropped.
        vm.editShot("s", gen) { it.copy(notes = "Late") }
        assertNull(vm.shotEdits.draft)
        assertFalse(vm.saveShotEdits("s"))
        VmHarness.idle()
        assertSame(before, vm.row())
        assertEquals(200f, vm.remaining("a"))
    }

    @Test
    fun `Save is live only while something differs`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val before = vm.row()
        assertFalse(vm.shotEdits.unsaved(before), "Save starts greyed out")
        assertEquals("weighed on Lunar", shotDoseCaption(vm.shotEdits.shown(before), pending = false, weightUnit = "g"))
        vm.editShotDose(before, 18.5f)
        assertTrue(vm.shotEdits.unsaved(before), "a stepped dose lights Save")
        // Under the stepper: where the dose came from, and the ratio Save would leave.
        assertEquals("typed (weighed 18.0 g) · ratio 1:1.9", shotDoseCaption(vm.shotEdits.shown(before), pending = true, weightUnit = "g"))
        vm.editShotDose(before, 18f)
        assertFalse(vm.shotEdits.unsaved(before), "stepped back: greyed out again")
        vm.editShot("s") { it.copy(rating = 4) }
        assertTrue(vm.shotEdits.unsaved(before))
        vm.editShot("s") { it.copy(rating = 3) }
        assertFalse(vm.shotEdits.unsaved(before))
        vm.editShot("s") { it.copy(notes = "Bright, long") }
        assertTrue(vm.shotEdits.unsaved(before), "a changed note counts")
    }

    @Test
    fun `Discard changes puts the saved shot back on screen`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val before = vm.row()
        vm.editMany()
        assertEquals(20f, vm.shotEdits.shown(before).doseG)
        val counts = vm.counts()
        vm.discardShotEdits()
        assertFalse(vm.shotEdits.unsaved(before), "Save and Discard changes grey out")
        assertSame(before, vm.shotEdits.shown(before), "the detail shows the shot as saved")
        assertEquals("weighed on Lunar", shotDoseCaption(vm.shotEdits.shown(before), pending = false, weightUnit = "g"))
        assertEquals(counts, vm.counts(), "Discard writes nothing")
        VmHarness.idle()
        assertSame(before, vm.row())
    }

    @Test
    fun `a Save with no net change writes and sends nothing`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val before = vm.row()
        // Stepped up and back, a tag added and taken away, the rating set to what it was.
        vm.editShotDose(before, 18.5f)
        vm.editShotDose(before, 18f)
        vm.editShotTags(before, listOf("kenya", "washed"))
        vm.editShotTags(before, listOf("kenya"))
        vm.editShot("s") { it.copy(rating = 3, notes = "Bright", barista = Edit(" Robin ")) }
        assertFalse(vm.shotEdits.unsaved(before), "nothing to save")
        val counts = vm.counts()
        assertFalse(vm.saveShotEdits("s"))
        assertEquals(counts, vm.counts())
        VmHarness.idle()
        assertSame(before, vm.row())
        assertEquals("scale", vm.row().doseSource, "an unchanged dose stays weighed")
        assertEquals(200f, vm.remaining("a"))
        assertNull(vm.visualizer.pendingEditFor("s"))
    }

    @Test
    fun `a new bag gives the old one back what the row took and debits the new one`() {
        val vm = vmWith(listOf(bag("a"), bag("b")), listOf(shot()))
        vm.editShotBean(vm.row(), "b")
        val saves = vm.counts().first
        assertTrue(vm.saveShotEdits("s"))
        assertEquals(saves + 1, vm.counts().first)
        VmHarness.idle()
        assertEquals(218f, vm.remaining("a"), "the 18 g it took come back")
        assertEquals(182f, vm.remaining("b"))
        assertEquals("b", vm.row().bean?.beanId)
        assertEquals("Bag b", vm.row().bean?.name, "a fresh snapshot of the new bag")
        assertEquals(18f, vm.row().bagDebitG)
    }

    @Test
    fun `a new bag and a new dose re-settle both bags in one Save`() {
        val vm = vmWith(listOf(bag("a"), bag("b")), listOf(shot()))
        val row = vm.row()
        vm.editShotDose(row, 20f)
        vm.editShotBean(row, "b")
        assertTrue(vm.saveShotEdits("s"))
        VmHarness.idle()
        assertEquals(218f, vm.remaining("a"), "the old bag gets back what the row took, not the new dose")
        assertEquals(180f, vm.remaining("b"), "the new bag gives the new dose")
        assertEquals(20f, vm.row().bagDebitG)
        assertEquals(20f, vm.row().doseG)
    }

    @Test
    fun `a new bag that runs out takes what it held`() {
        val vm = vmWith(listOf(bag("a"), bag("b", remaining = 5f)), listOf(shot()))
        val row = vm.row()
        vm.editShotDose(row, 20f)
        vm.editShotBean(row, "b")
        assertTrue(vm.saveShotEdits("s"))
        VmHarness.idle()
        assertEquals(218f, vm.remaining("a"))
        assertEquals(0f, vm.remaining("b"))
        assertEquals(5f, vm.row().bagDebitG, "it records what it took")
    }

    @Test
    fun `a website tag added while editing stays and the net change is marked once`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val row = vm.row()
        vm.editShotTags(row, listOf("washed"))
        // A tag push lands meanwhile (#626, #942): the website's tag is kept.
        VmHarness.library(vm).addRemoteTags("s", listOf("espresso"))
        VmHarness.idle()
        val patches = vm.counts().second
        assertTrue(vm.saveShotEdits("s"))
        assertEquals(patches + 1, vm.counts().second)
        VmHarness.idle()
        assertEquals(setOf("espresso", "washed"), vm.row().tags.toSet())
        val marks = vm.visualizer.pendingEditFor("s")?.tags
        assertEquals(listOf("washed"), marks?.add)
        assertEquals(listOf("kenya"), marks?.remove)
    }

    private fun assertSaveMovesNoBag(marked: StoredShot) {
        val vm = vmWith(listOf(bag("a"), bag("b")), listOf(marked))
        val row = vm.row()
        vm.editShotDose(row, 20f)
        vm.editShotBean(row, "b")
        assertTrue(vm.saveShotEdits("s"))
        VmHarness.idle()
        assertEquals(200f, vm.remaining("a"), "it took nothing, so nothing comes back")
        assertEquals(200f, vm.remaining("b"), "nor is anything taken")
        assertEquals("b", vm.row().bean?.beanId)
        assertEquals(20f, vm.row().doseG)
    }

    @Test
    fun `a replay's Save moves no bag`() = assertSaveMovesNoBag(shot(bagDebit = 0f).copy(replay = true))

    @Test
    fun `a mirror copy's Save moves no bag`() = assertSaveMovesNoBag(shot(bagDebit = 0f).copy(mirrorCopy = true))

    /** Request 4: on a paired remote the edit stays on its copy, and Save never
     *  moves a bag, for a marked row and for an older one without the mark. */
    @Test
    fun `Save on a remote never moves a bag`() {
        fun mirrorRow(id: String, bagDebit: Float?, marked: Boolean) = StoredShot(
            id = id, completedAtMs = 1_700_000_000_000, durationMs = 28_000, doseG = 18f, bagDebitG = bagDebit,
            bean = ShotBean(beanId = RemoteFixture.BEAN_S, name = "Bag S"), mirrorCopy = marked,
        )
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(listOf(mirrorRow("now", 0f, true), mirrorRow("older", null, false))) }
        val library = BeanLibrary(listOf(bag(RemoteFixture.BEAN_P), bag(RemoteFixture.BEAN_S)), emptyList(), RemoteFixture.BEAN_P)
        val vm = fixture.start(library = library)
        fixture.push()
        VmHarness.idleUntil("the rows") { VmHarness.rows(vm).size == 2 }
        for (id in listOf("now", "older")) {
            val row = vm.row(id)
            vm.editShotDose(row, 21f)
            vm.editShotBean(row, RemoteFixture.BEAN_P)
            vm.editShot(id) { it.copy(rating = 4) }
            assertTrue(vm.saveShotEdits(id))
            VmHarness.idle()
            assertEquals(4, vm.row(id).rating, "$id: the edit stays on this device's copy")
            assertEquals(21f, vm.row(id).doseG)
            assertEquals(200f, vm.remaining(RemoteFixture.BEAN_S), "$id: no coffee comes back that never left")
            assertEquals(200f, vm.remaining(RemoteFixture.BEAN_P), "$id: a remote never debits its own copy")
        }
    }

    @Test
    fun `a logged brew's facts and dose save together and re-settle its bag once`() {
        val brew = shot(bagDebit = 15f, doseG = 15f).copy(
            brewMethod = "v60", doseSource = null, doseWeighed = null, visualizerId = null, waterG = 250f, yieldG = null,
        )
        val vm = vmWith(listOf(bag("a")), listOf(brew))
        val row = vm.row()
        assertTrue(row.isManualLog)
        vm.editShotDose(row, 16f)
        vm.editShot("s") { it.copy(waterG = 260f, brewTempC = 94f, rating = 4) }
        val saves = vm.counts().first
        assertTrue(vm.saveShotEdits("s"))
        assertEquals(saves + 1, vm.counts().first)
        VmHarness.idle()
        assertEquals(16f, vm.row().doseG)
        assertNull(vm.row().doseSource, "a brew's dose isn't the core's typed edit")
        assertEquals(260f, vm.row().waterG)
        assertEquals(94f, vm.row().brewTempC)
        assertEquals(199f, vm.remaining("a"))
        assertEquals(16f, vm.row().bagDebitG)
    }

    @Test
    fun `a future brew date refuses the Save and keeps the draft`() {
        val brew = shot().copy(brewMethod = "v60", doseSource = null, doseWeighed = null, visualizerId = null)
        val vm = vmWith(listOf(bag("a")), listOf(brew))
        val before = vm.row()
        vm.editShot("s") { it.copy(completedAtMs = System.currentTimeMillis() + 86_400_000L, rating = 5) }
        assertFalse(vm.saveShotEdits("s"))
        VmHarness.idle()
        assertSame(before, vm.row())
        assertTrue(vm.shotEdits.unsaved(before), "the edits wait to be corrected")
    }
}
