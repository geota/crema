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

    private fun MainViewModel.remaining(id: String): Float? {
        VmHarness.settleBags(this)
        return VmHarness.ownState(this).beans.single { it.id == id }.remaining
    }

    private fun MainViewModel.row(id: String = "s"): coffee.crema.history.ShotRow {
        VmHarness.settleBags(this)
        return VmHarness.rows(this).single { it.id == id }
    }

    /** Shot detail's Save, awaited: whether it wrote. */
    private fun MainViewModel.save(id: String = "s") = saveResult(id) == coffee.crema.history.ShotSaveResult.Saved

    private fun MainViewModel.saveResult(id: String = "s") = VmHarness.onMain("the save") { saveShotEditsNow(id) }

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
        assertTrue(vm.save("s"))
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
        vm.discardShotEdits("s")
        assertNull(vm.shotEdits.draft)
        assertFalse(vm.shotEdits.unsaved(before))
        assertEquals(gen + 1, vm.shotEdits.generation, "the fields reset")
        // A field flushing as it leaves, for the old generation, is dropped.
        vm.editShot("s", gen) { it.copy(notes = "Late") }
        assertNull(vm.shotEdits.draft)
        assertFalse(vm.save("s"))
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

    /** #1082 review: a slow Save of shot A ends after the user discarded A
     * and typed notes on shot B. A's Save and a Discard of A leave B's draft. */
    @Test
    fun `a slow Save of one shot keeps the next shot's draft`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot("s"), shot("t", beanId = null, bagDebit = null)))
        vm.editShot("s") { it.copy(notes = "Example note A") }
        val saving = kotlin.test.assertNotNull(vm.shotEdits.draftFor("s"), "the draft A's Save took")
        // While A's Save waits on the history writer: Discard A, then type on B.
        vm.discardShotEdits("s")
        vm.editShot("t") { it.copy(notes = "Example note B") }
        val gen = vm.shotEdits.generation
        // A's Save ends.
        vm.shotEdits.saved(saving, vm.row("s"))
        assertEquals("Example note B", vm.shotEdits.draftFor("t")?.notes, "B's notes stay")
        assertEquals(gen, vm.shotEdits.generation, "B's fields aren't reset")
        vm.shotEdits.saved(saving, null)
        vm.discardShotEdits("s")
        assertEquals("Example note B", vm.shotEdits.draftFor("t")?.notes, "a Discard of A leaves B's notes")
        assertEquals(gen, vm.shotEdits.generation)
        assertTrue(vm.save("t"))
        VmHarness.idle()
        assertEquals("Example note B", vm.row("t").notes)
        assertNull(vm.shotEdits.draft)
    }

    @Test
    fun `Discard changes puts the saved shot back on screen`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val before = vm.row()
        vm.editMany()
        assertEquals(20f, vm.shotEdits.shown(before).doseG)
        val counts = vm.counts()
        vm.discardShotEdits("s")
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
        assertFalse(vm.save("s"))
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
        assertTrue(vm.save("s"))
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
        assertTrue(vm.save("s"))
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
        assertTrue(vm.save("s"))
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
        assertTrue(vm.save("s"))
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
        assertTrue(vm.save("s"))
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
            assertTrue(vm.save(id))
            VmHarness.idle()
            assertEquals(4, vm.row(id).rating, "$id: the edit stays on this device's copy")
            assertEquals(21f, vm.row(id).doseG)
            assertEquals(200f, vm.remaining(RemoteFixture.BEAN_S), "$id: no coffee comes back that never left")
            assertEquals(200f, vm.remaining(RemoteFixture.BEAN_P), "$id: a remote never debits its own copy")
        }
    }

    /** The copy was never paid for, so it stays one once its bag is changed: an edit after the device stops being a remote takes nothing either. */
    @Test
    fun `an old mirror copy moved on a remote is still a copy when the device isn't one`() {
        val row0 = StoredShot(
            id = "older", completedAtMs = 1_700_000_000_000, durationMs = 28_000, doseG = 18f,
            bean = ShotBean(beanId = RemoteFixture.BEAN_S, name = "Bag S"),
        )
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(listOf(row0)) }
        val bags = listOf(bag(RemoteFixture.BEAN_P), bag(RemoteFixture.BEAN_S))
        val vm = fixture.start(library = BeanLibrary(bags, emptyList(), RemoteFixture.BEAN_P))
        fixture.push()
        VmHarness.idleUntil("the row") { VmHarness.rows(vm).size == 1 }
        vm.editShotBean(vm.row("older"), RemoteFixture.BEAN_P)
        assertTrue(vm.save("older"))
        VmHarness.settleBags(vm)
        val moved = VmHarness.whole(vm, "older")
        assertEquals(RemoteFixture.BEAN_P, moved.bean?.beanId)
        // This device on its own again.
        VmHarness.end(store)
        fixture.kill()
        VmHarness.persistRole("normal")
        runBlocking { HistoryStore(VmHarness.app(), coreJson).erase() }
        val own = vmWith(bags, listOf(moved))
        own.editShotDose(own.row("older"), 21f)
        assertTrue(own.save("older"))
        VmHarness.settleBags(own)
        for (b in bags) assertEquals(200f, own.remaining(b.id), b.id)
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
        assertTrue(vm.save("s"))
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
        assertFalse(vm.save("s"))
        VmHarness.idle()
        assertSame(before, vm.row())
        assertTrue(vm.shotEdits.unsaved(before), "the edits wait to be corrected")
    }

    // ── PR #1014 review fixes ─────────────────────────────────────────

    /** A change made elsewhere (another device's sync, a Visualizer pull) to the stored row. */
    private fun MainViewModel.changedElsewhere(change: (coffee.crema.history.ShotRow) -> coffee.crema.history.ShotRow) {
        VmHarness.library(this).historyStoreForTest.update("s", change)
        VmHarness.onMain("the change saved") { VmHarness.library(this).historyStoreForTest.flush() }
    }

    @Test
    fun `review 3 - a recorded zero take on a remote still settles a new dose`() {
        // Recorded here with 0 taken (the bag was empty then, since refilled);
        // the device is a remote now. Not a legacy mirror row: the core and
        // web settle the change (web's shot-edits test has the same numbers).
        val row0 = StoredShot(
            id = "zero", completedAtMs = 1_700_000_000_000, durationMs = 28_000, doseG = 18f, bagDebitG = 0f,
            bean = ShotBean(beanId = RemoteFixture.BEAN_S, name = "Bag S"),
        )
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(listOf(row0)) }
        val library = BeanLibrary(listOf(bag(RemoteFixture.BEAN_P), bag(RemoteFixture.BEAN_S)), emptyList(), RemoteFixture.BEAN_P)
        val vm = fixture.start(library = library)
        fixture.push()
        VmHarness.idleUntil("the row") { VmHarness.rows(vm).any { it.id == "zero" } }
        vm.editShotDose(vm.row("zero"), 21f)
        assertTrue(vm.save("zero"))
        VmHarness.idle()
        assertEquals(197f, vm.remaining(RemoteFixture.BEAN_S), "the 3 g more come from the bag")
        assertEquals(3f, vm.row("zero").bagDebitG)
    }

    @Test
    fun `review 7 - a replay with a recorded take moves no bag`() = assertSaveMovesNoBag(shot(bagDebit = 18f).copy(replay = true))

    @Test
    fun `review 7 - a mirror copy with a recorded take moves no bag`() = assertSaveMovesNoBag(shot(bagDebit = 18f).copy(mirrorCopy = true))

    @Test
    fun `review 7 - a replay with a recorded take moved to another bag records none taken`() {
        val vm = vmWith(listOf(bag("a"), bag("b")), listOf(shot(bagDebit = 18f).copy(replay = true)))
        vm.editShotBean(vm.row(), "b")
        assertTrue(vm.save())
        VmHarness.idle()
        assertEquals(200f, vm.remaining("a"))
        assertEquals(200f, vm.remaining("b"))
        assertEquals(0f, vm.row().bagDebitG, "the new bag gave nothing")
    }

    @Test
    fun `review 6 - a field stepped away and back leaves the draft`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val row = vm.row()
        vm.editShotDose(row, 20f)
        vm.editShotDose(row, 18f)
        vm.editShot("s") { it.copy(rating = 5) }
        vm.editShot("s") { it.copy(rating = 3) }
        assertNull(vm.shotEdits.draft?.dose, "the dose is no edit")
        assertNull(vm.shotEdits.draft?.rating, "nor is the rating")
        // Another device sets the dose to 19 g; this detail edits only the notes.
        vm.changedElsewhere { it.copy(doseG = 19f) }
        vm.editShot("s") { it.copy(notes = "Juicy") }
        assertTrue(vm.save())
        VmHarness.idle()
        assertEquals(19f, vm.row().doseG, "the newer dose stays")
        assertEquals("Juicy", vm.row().notes)
        assertEquals(200f, vm.remaining("a"), "no bag moves for a dose nobody here changed")
    }

    @Test
    fun `review 6 - a Save over a field changed elsewhere writes nothing, says so, and keeps the draft`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        vm.editShotDose(vm.row(), 20f)
        vm.editShot("s") { it.copy(notes = "Juicy") }
        vm.changedElsewhere { it.copy(doseG = 19f) }
        val result = vm.saveResult()
        assertEquals(listOf("dose"), (result as coffee.crema.history.ShotSaveResult.Conflict).fields)
        VmHarness.idle()
        assertEquals(19f, vm.row().doseG, "nothing written over it")
        assertEquals("Bright", vm.row().notes, "nor anything else")
        assertEquals(200f, vm.remaining("a"))
        assertTrue(VmHarness.ownState(vm).userMessages.any { it.startsWith("Not saved: the dose changed elsewhere") })
        assertTrue(vm.shotEdits.unsaved(vm.row()), "the edits stay")
        // A second Save writes the user's dose over it on purpose.
        assertTrue(vm.save())
        VmHarness.idle()
        assertEquals(20f, vm.row().doseG)
        assertEquals("Juicy", vm.row().notes)
        assertEquals(199f, vm.remaining("a"), "the 1 g more from 19 g")
    }

    @Test
    fun `review 8 - a tag typed before Done counts as unsaved and Save keeps it`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        val row = vm.row()
        vm.editShotTagsTyped(row, "washed")
        assertTrue(vm.shotEdits.unsaved(row), "the leave guard asks")
        assertEquals(listOf("kenya"), vm.shotEdits.shown(row).tags, "no chip while it's typed")
        assertTrue(vm.save())
        VmHarness.idle()
        assertEquals(listOf("kenya", "washed"), vm.row().tags)
        vm.editShotTagsTyped(vm.row(), "  ")
        assertFalse(vm.shotEdits.unsaved(vm.row()), "blank is nothing")
    }

    @Test
    fun `review 11 - a refused date turns Save off and keeps the draft`() {
        val brew = shot().copy(brewMethod = "v60", doseSource = null, doseWeighed = null, visualizerId = null)
        val vm = vmWith(listOf(bag("a")), listOf(brew))
        val before = vm.row()
        // A good new date, then a refused one in the field.
        vm.editShot("s") { it.copy(completedAtMs = before.completedAtMs - 3_600_000L, rating = 5) }
        vm.editShotDateRefused(before, true)
        assertFalse(vm.shotEdits.saveable(before), "Save is off")
        assertTrue(vm.shotEdits.unsaved(before))
        assertEquals(coffee.crema.history.ShotSaveResult.Refused, vm.saveResult())
        VmHarness.idle()
        assertSame(before, vm.row(), "the earlier good date isn't saved")
        assertTrue(vm.shotEdits.unsaved(before), "the draft stays")
        // Corrected: Save is back.
        vm.editShotDateRefused(before, false)
        assertTrue(vm.shotEdits.saveable(before))
    }

    @Test
    fun `review 12 - the bag-empty prompt reads the final balance`() {
        // Moved to a bag holding 18 g with the dose cut to 16 g: 2 g left, no prompt.
        val vm = vmWith(listOf(bag("a"), bag("b", remaining = 18f)), listOf(shot()))
        vm.editShotBean(vm.row(), "b")
        vm.editShotDose(vm.row(), 16f)
        assertTrue(vm.save())
        VmHarness.idle()
        assertEquals(2f, vm.remaining("b"))
        assertNull(VmHarness.ownState(vm).bagEmptyPrompt, "not empty")
    }

    @Test
    fun `review 12 - a dose alone that empties the bag prompts`() {
        val vm = vmWith(listOf(bag("a", remaining = 2f)), listOf(shot()))
        vm.editShotDose(vm.row(), 20f)
        assertTrue(vm.save())
        VmHarness.idle()
        assertEquals(0f, vm.remaining("a"))
        assertEquals("a", VmHarness.ownState(vm).bagEmptyPrompt?.beanId)
    }

    @Test
    fun `review 13 - saving another shot keeps the first shot's PATCH`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot("s"), shot("t", doseG = 18f)))
        vm.editShot("s") { it.copy(rating = 5) }
        assertTrue(vm.save("s"))
        vm.editShot("t") { it.copy(rating = 4) }
        assertTrue(vm.save("t"))
        VmHarness.advance(2_000)
        assertEquals(setOf("s", "t"), vm.shotEditCounts.patched.toSet(), "one PATCH each")
    }

    @Test
    fun `review 14 - Save runs off the main thread`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        vm.editShot("s") { it.copy(rating = 5) }
        assertTrue(vm.save())
        val main = Thread.currentThread().name.substringBefore(" @")
        val ran = vm.shotEditCounts.saveThread
        assertTrue(ran != null && ran != main, "ran on $ran, Main is $main")
    }

    @Test
    fun `review 10 - a website tag that arrives mid-draft can be taken away before Save`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        vm.editShotTags(vm.row(), listOf("kenya", "washed"))
        VmHarness.library(vm).addRemoteTags("s", listOf("espresso"))
        VmHarness.idle()
        val shown = vm.shotEdits.shown(vm.row()).tags
        assertTrue("espresso" in shown)
        vm.editShotTags(vm.row(), shown - "espresso")
        assertTrue(vm.save())
        VmHarness.idle()
        assertEquals(setOf("kenya", "washed"), vm.row().tags.toSet())
    }

    @Test
    fun `review 6 - text typed into a field stays as typed`() {
        val vm = vmWith(listOf(bag("a")), listOf(shot()))
        // A space in the blank plan isn't taken back from under the cursor.
        vm.editShot("s") { it.copy(nextPlan = " ") }
        assertEquals(" ", vm.shotEdits.draft?.nextPlan)
        vm.editShot("s") { it.copy(nextPlan = "") }
        assertNull(vm.shotEdits.draft?.nextPlan, "back to the stored text")
    }
}
