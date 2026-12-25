package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.core.ShotBean
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import coffee.crema.history.doseProvenanceLine
import coffee.crema.visualizer.storedShotFromBackupJson
import coffee.crema.visualizer.wireShotJson
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonPrimitive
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
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * Shot detail's dose Save on a machine shot (X43, #666): stepped into the
 * shot's draft, then Save, through the real
 * view model and the host build of the core: the core's edit (typed, the
 * weighed capture kept), the bag re-settled from what the row recorded as
 * taken (never a weight difference), and a Save that changes nothing writes
 * nothing.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotDoseVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private val weighed = buildJsonObject {
        put("grams", 18.1f)
        put("atMs", 1_699_999_990_000L)
        put("scale", "Lunar")
    }

    private fun bag(id: String, remaining: Float, size: Float) =
        newBean(id, null, null, null, 0L).copy(id = id, remaining = remaining, bagSize = size)

    /** A machine shot (no method) of [doseG] that took [bagDebit] from bag [beanId]. */
    private fun shot(beanId: String?, doseG: Float, bagDebit: Float?) = StoredShot(
        id = "s",
        completedAtMs = 1_700_000_000_000,
        durationMs = 28_000,
        doseG = doseG,
        yieldG = 36f,
        bagDebitG = bagDebit,
        bean = beanId?.let { ShotBean(beanId = it, name = "House") },
        doseSource = "scale",
        doseWeighed = weighed,
    )

    private fun vmWith(beans: List<coffee.crema.core.Bean>, shots: List<StoredShot>): MainViewModel {
        val dir = VmHarness.app().filesDir
        val library = BeanLibrary(beans, emptyList(), beans.firstOrNull()?.id)
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), library))
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(shots) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    /** Once every shot that takes from a bag has: the row and the bags change as it lands (X70). */
    private fun MainViewModel.landed(): MainViewModel = apply {
        VmHarness.idleUntil("the shots to land") { !VmHarness.library(this).historyStoreForTest.bagsWait() }
        VmHarness.idle()
    }

    private fun MainViewModel.remaining(id: String) = VmHarness.ownState(landed()).beans.single { it.id == id }.remaining

    private fun MainViewModel.row(id: String) = VmHarness.rows(landed()).single { it.id == id }

    /** Step the dose to [doseG] on the shot's detail and Save (X43). */
    private fun MainViewModel.setShotDose(id: String, doseG: Float): Boolean {
        editShotDose(row(id), doseG)
        return VmHarness.onMain("the save") { saveShotEditsNow(id) } == coffee.crema.history.ShotSaveResult.Saved
    }

    @Test
    fun `Save makes the dose typed and keeps the weighed capture`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)), listOf(shot("a", 18.1f, 18.1f)))
        assertTrue(vm.setShotDose("s", 18.4f))
        VmHarness.idle()
        val row = vm.row("s")
        assertEquals(18.4f, row.doseG)
        assertEquals("typed", row.doseSource)
        assertEquals(weighed, row.doseWeighed)
        assertEquals(36f, row.yieldG, "the measured yield never changes")
        assertEquals("18.4 g · typed (weighed 18.1 g)", row.doseProvenanceLine("g"))
    }

    @Test
    fun `a raise debits only the extra`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)), listOf(shot("a", 18f, 18f)))
        vm.setShotDose("s", 20f)
        VmHarness.idle()
        assertEquals(198f, vm.remaining("a"))
        assertEquals(20f, vm.row("s").bagDebitG)
    }

    @Test
    fun `a drop below what the row took credits the difference back`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)), listOf(shot("a", 18f, 18f)))
        vm.setShotDose("s", 15f)
        VmHarness.idle()
        assertEquals(203f, vm.remaining("a"))
        assertEquals(15f, vm.row("s").bagDebitG)
    }

    @Test
    fun `a drop that stays above what the row took moves nothing`() {
        // The shot asked 18 g of a bag holding 10: it took 10 and emptied it.
        val vm = vmWith(listOf(bag("a", 0f, 250f)), listOf(shot("a", 18f, 10f)))
        vm.setShotDose("s", 14f)
        VmHarness.idle()
        assertEquals(0f, vm.remaining("a"))
        assertEquals(10f, vm.row("s").bagDebitG)
        assertEquals(14f, vm.row("s").doseG)
    }

    @Test
    fun `a sizeless bag takes the credit back too`() {
        val vm = vmWith(listOf(bag("a", 50f, 0f)), listOf(shot("a", 18f, 18f)))
        vm.setShotDose("s", 16f)
        VmHarness.idle()
        assertEquals(52f, vm.remaining("a"))
        assertEquals(16f, vm.row("s").bagDebitG)
    }

    @Test
    fun `a Save that changes nothing writes nothing and moves no bag`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)), listOf(shot("a", 18.1f, 18.1f)))
        val before = vm.row("s")
        // Stepped up and back on the stepper: the dose it hands on is the saved one.
        val back = (18.1f.toDouble() + 0.1 - 0.1).let { Math.round(it * 100) / 100.0 }.toFloat()
        assertFalse(vm.setShotDose("s", back))
        VmHarness.idle()
        assertSame(before, vm.row("s"), "the row is untouched")
        assertEquals("scale", vm.row("s").doseSource)
        assertEquals(200f, vm.remaining("a"))
    }

    private fun assertMovesNoBag(marked: StoredShot) {
        val vm = vmWith(listOf(bag("a", 200f, 250f)), listOf(marked))
        assertTrue(vm.setShotDose("s", 20f))
        VmHarness.idle()
        assertEquals(200f, vm.remaining("a"), "it took nothing, so nothing moves")
        assertEquals(0f, vm.row("s").bagDebitG)
        assertEquals(20f, vm.row("s").doseG)
    }

    @Test
    fun `a replay moves no bag`() = assertMovesNoBag(shot("a", 18f, 0f).copy(replay = true))

    @Test
    fun `a remote's copy of the hub's shot moves no bag`() = assertMovesNoBag(shot("a", 18f, 0f).copy(mirrorCopy = true))

    @Test
    fun `a manual log's dose stays its own, never the core's typed edit`() {
        val manual = shot("a", 15f, 15f).copy(brewMethod = "v60", doseSource = null, doseWeighed = null)
        val vm = vmWith(listOf(bag("a", 200f, 250f)), listOf(manual))
        assertTrue(vm.setShotDose("s", 16f))
        VmHarness.idle()
        assertEquals(16f, vm.row("s").doseG)
        assertEquals(null, vm.row("s").doseSource)
        assertEquals(199f, vm.remaining("a"), "re-settled by the net change")
    }

    @Test
    fun `the dose source and capture survive a backup round trip`() {
        val original = shot("a", 18.4f, 18.4f).copy(doseSource = "typed")
        val back = storedShotFromBackupJson(wireShotJson(original, forBackup = true), coreJson)!!
        assertEquals("typed", back.doseSource)
        assertEquals(18.1f, (back.doseWeighed?.get("grams") as JsonPrimitive).content.toFloat())
        assertEquals("18.4 g · typed (weighed 18.1 g)", back.doseProvenanceLine("g"))
    }

    @Test
    fun `the dose line words each source as web does`() {
        val s = shot(null, 18.1f, null)
        assertEquals("18.1 g · weighed on Lunar", s.doseProvenanceLine("g"))
        assertEquals("18.0 g · from profile", s.copy(doseG = 18f, doseSource = "profile", doseWeighed = null).doseProvenanceLine("g"))
        assertEquals("18.0 g", s.copy(doseG = 18f, doseSource = null, doseWeighed = null).doseProvenanceLine("g"))
        assertEquals(null, s.copy(doseG = null).doseProvenanceLine("g"))
        assertEquals("0.64 oz · weighed on Lunar", s.doseProvenanceLine("oz"))
    }
}
