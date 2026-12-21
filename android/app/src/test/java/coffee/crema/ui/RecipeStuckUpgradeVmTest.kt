package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.*
import coffee.crema.history.*
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.*
import org.junit.*
import org.junit.Assert.*
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.util.zip.ZipInputStream

/**
 * An update over an app #1187 left stuck. The files under `recipe-stuck/`
 * were written by the nightly before the fix (main at b36a8d20e): a recipe
 * ended early, then three shots at the group head, each with its own
 * profile. The refused capture is in the journal and the shots wait in the
 * inbox behind it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeStuckUpgradeVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val stores = mutableListOf<ViewModelStore>()
    private val files get() = VmHarness.app().filesDir

    /** One waiting shot, as main stored it. */
    private data class Waiting(val completedAt: Long, val profile: String, val bean: String)

    @Before fun open() = SafeFile.openAllForTest()
    @After fun close() {
        heal()
        stores.forEach { runCatching { VmHarness.end(it) } }
    }

    private fun heal() {
        RecipeCaptureCut.refuseForTest = { null }
        SafeFile.beforeRename = {}
    }

    private fun plant(name: String): List<Waiting> {
        files.listFiles()?.forEach { it.deleteRecursively() }
        ZipInputStream(checkNotNull(javaClass.getResourceAsStream("/recipe-stuck/$name.zip"))).use { zip ->
            generateSequence { zip.nextEntry }.forEach { e ->
                val f = File(files, e.name)
                if (e.isDirectory) f.mkdirs() else { f.parentFile!!.mkdirs(); f.outputStream().use { zip.copyTo(it) } }
            }
        }
        return RecipeCaptureInbox(File(files, RecipeCaptureInbox.DIR_NAME)).entries()
            .mapNotNull { Json.parseToJsonElement(it.core).jsonObject["shot"] as? JsonObject }
            .map { shot ->
                fun text(o: JsonObject, key: String) = o.getValue(key).jsonPrimitive.content
                Waiting(text(shot, "completedAt").toLong(), text(shot, "profileName"), text(shot.getValue("bean").jsonObject, "beanId"))
            }
    }

    private fun run(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun

    private fun session(): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(ViewModelStore().also { stores += it })
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { run(vm).stopped || VmHarness.library(vm).recipeRouteReadyNow }
        return vm
    }

    private fun feed(vm: MainViewModel, source: NotificationSource, data: ByteArray) {
        val now = SystemClock.elapsedRealtime().toULong()
        VmHarness.bridge(vm).setWallClock(now, System.currentTimeMillis().toULong())
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, data, now))
        VmHarness.drainCoreLane(vm); VmHarness.idle()
    }

    private fun shot(vm: MainViewModel) {
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(4, 5))
        repeat(60) {
            VmHarness.advance(200)
            feed(vm, NotificationSource.DE1_SHOT_SAMPLE, byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()))
        }
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        VmHarness.advance(8_000)
    }

    private fun shown(vm: MainViewModel) = VmHarness.rows(vm)
        .map { Waiting(it.completedAtMs, it.profileName.orEmpty(), it.bean?.beanId.orEmpty()) }

    /** Every waiting shot is in History once, with its own facts, and nothing waits. */
    /** Every waiting shot is in History, and nothing waits in the inbox. */
    private fun allBack(vm: MainViewModel, waiting: List<Waiting>) =
        shown(vm).count { it in waiting } == waiting.size && VmHarness.library(vm).recipeInboxKindsForTest.isEmpty()

    private fun assertAllBack(vm: MainViewModel, waiting: List<Waiting>, at: String) {
        runCatching { VmHarness.idleUntil("every waiting shot, $at") { allBack(vm, waiting) } }
        for (w in waiting) assertEquals("$w, $at: ${shown(vm)}", 1, shown(vm).count { it == w })
        assertEquals("no row twice, $at", VmHarness.rows(vm).size, VmHarness.rows(vm).map { it.id }.distinct().size)
        assertFalse("recipes run, $at", run(vm).stopped)
        assertFalse("the library is open, $at", VmHarness.library(vm).recipeLibraryBlockedForTest)
        assertFalse("the journal is clear, $at", File(files, RecipeCaptureJournal.FILE_NAME).exists())
        // Each took its dose from the bag once.
        assertEquals("the bag, $at", bag(waiting), vm.ui.value.beans.first { it.id == "bean:example-a" }.remaining)
    }

    /** What the bag holds once every shot has taken its 18 g. */
    private fun bag(waiting: List<Waiting>) = 250f - 18f * (waiting.size + landed)
    private var landed = 0

    private fun upgrade(name: String, waitingCount: Int, landedBefore: Int) {
        landed = landedBefore
        val waiting = plant(name)
        assertEquals(waitingCount, waiting.size)
        assertEquals("each its own profile", waitingCount, waiting.distinctBy { it.profile }.size)
        var vm = session()
        assertAllBack(vm, waiting, "after the update")
        val before = VmHarness.rows(vm).size

        // The bags take edits again.
        vm.updateBean("bean:example-a", "") { it.copy(name = "Example bag, renamed") }
        vm.deleteBean("bean:example-c")
        vm.setActiveBean("bean:example-b")
        VmHarness.idleUntil("the bag edits") { vm.ui.value.beans.map { it.name }.toSet() == setOf("Example bag, renamed", "Example bag B") && vm.ui.value.activeBeanId == "bean:example-b" }

        // A recipe starts, and its shot is its own.
        VmHarness.appStart(vm)
        repeat(2) { feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0)) }
        val profile = VmHarness.ownState(vm).profiles.first().id
        vm.recipeRun.recipeDocJson = { """{"v":1,"id":"recipe:example-next","name":"Example","steps":[{"id":"s_wait0000","kind":"wait","durationS":30,"advance":"manual"},{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"$profile","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1}""" }
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm("recipe:example-next") })
        assertTrue(VmHarness.onMain("start") { vm.recipeRun.act(RunActionKind.Start) })
        assertTrue(VmHarness.onMain("next") { vm.recipeRun.act(RunActionKind.Next) })
        shot(vm)
        VmHarness.idleUntil("the recipe's shot") { VmHarness.rows(vm).size == before + 1 }
        assertNotNull(VmHarness.rows(vm).maxBy { it.completedAtMs }.run)

        // And all of it is there after another start.
        VmHarness.end(stores.last())
        vm = session()
        assertEquals(before + 1, VmHarness.rows(vm).size)
        assertEquals(setOf("Example bag, renamed", "Example bag B"), vm.ui.value.beans.map { it.name }.toSet())
        for (w in waiting) assertEquals(1, shown(vm).count { it == w })
    }

    @Test fun `three shots held back behind a stuck capture all come back, and recipes start again`() = upgrade("main-yield-edited", 3, 0)

    @Test fun `without an edited yield the shots held back come back too`() = upgrade("main-yield-unedited", 2, 1)

    /** The app dies at [at]: from then on nothing reaches the disk or the store. */
    private fun killed(at: Int): Boolean {
        landed = 0
        val waiting = plant("main-yield-edited")
        val step = java.util.concurrent.atomic.AtomicInteger()
        val dead = { if (step.incrementAndGet() >= at) throw java.io.IOException("Example kill at $at") }
        SafeFile.beforeRename = { dead() }
        RecipeCaptureCut.refuseForTest = { dead(); null }
        // Until the kill, or, short of it, the update's whole work: every shot back.
        runCatching { session() }.onSuccess { vm ->
            VmHarness.idleUntil("the kill at step $at, or the update's end") { step.get() >= at || allBack(vm, waiting) }
        }
        VmHarness.end(stores.last())
        val reached = step.get() >= at
        heal()
        assertAllBack(session(), waiting, "after a kill at step $at")
        VmHarness.end(stores.last())
        return reached
    }

    @Test fun `an update killed at any step loses nothing and keeps each shot once`() {
        var at = 1
        while (killed(at)) at++
        assertTrue("the kills reached the delivery ($at)", at > 6)
    }
}
