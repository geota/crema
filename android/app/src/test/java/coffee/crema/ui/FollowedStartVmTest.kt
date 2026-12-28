package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CountDownLatch
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * A recipe whose shot follows Brew (#1488), over a real VM and the real core:
 * its Start runs what is picked as it is tapped, while the pick itself still
 * waits for the core lane.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class FollowedStartVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    private fun own(vm: MainViewModel) = VmHarness.ownState(vm)

    /** The bag "a" linked to the first profile, on an idle DE1 that takes app starts. */
    private fun session(): MainViewModel {
        java.io.File(VmHarness.app().filesDir, "beanLibrary.json").writeText(
            coreJson.encodeToString(
                coffee.crema.beans.BeanLibrary.serializer(),
                coffee.crema.beans.BeanLibrary(
                    listOf(coffee.crema.beans.newBean("Bag a", null, null, null, 0L).copy(id = "a", updatedAt = 1L)),
                    activeBeanId = "a",
                ),
            ),
        )
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.appStart(vm)
        tell(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), now()))
        link(vm, own(vm).profiles[0].id)
        return vm
    }

    private fun now() = SystemClock.elapsedRealtime().toULong()

    private fun tell(vm: MainViewModel, output: String) {
        VmHarness.deliverCoreOutput(vm, output)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun link(vm: MainViewModel, profileId: String) {
        vm.updateBean("a", "") { it.copy(linkedProfileId = profileId) }
        VmHarness.idle()
    }

    /** A hand step, then a shot on the bean's profile. */
    private fun beanRecipe(vm: MainViewModel, fallback: String = "gone"): String {
        val doc = """{"v":1,"id":"recipe:bean","name":"Example","steps":[{"id":"s_cup00000","kind":"instruction","text":"Warm the cup"},""" +
            """{"id":"s_shot0000","kind":"shot","profile":{"type":"beanProfile","fallbackId":"$fallback","fallbackName":"Example"},"doseG":18}],"createdAt":1,"updatedAt":1}"""
        return assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)).also { VmHarness.idle() }
    }

    /** Recipe [id] picked and armed, on the first profile. */
    private fun arm(vm: MainViewModel, id: String) {
        VmHarness.onMain("the pick") { vm.pickRecipe(id) }
        VmHarness.settleCup(vm)
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm(id, startOnPour = false) })
        VmHarness.settleCup(vm)
        assertEquals(RunPhase.Armed, own(vm).recipeRun.view?.phase)
        assertEquals(own(vm).profiles[0].name, shotName(vm))
    }

    /** The profile the run's shot has in the core now. */
    private fun shotName(vm: MainViewModel): String? =
        coreJson.decodeFromString(coffee.crema.core.RecipeRunView.serializer(), VmHarness.bridge(vm).recipeRunViewJson()!!)
            .steps.first { it.id.startsWith("s_shot") || it.group == coffee.crema.core.StepGroup.Machine }.secondary

    /** [block] while the core lane is taken, so a pick made in it only queues there. */
    private fun whileTheLaneIsBusy(vm: MainViewModel, block: () -> Unit) {
        val free = CountDownLatch(1)
        val taken = CompletableDeferred<Unit>()
        CoroutineScope(VmHarness.coreLane(vm).dispatcher).launch {
            taken.complete(Unit)
            free.await()
        }
        VmHarness.idleUntil("the lane is taken") { taken.isCompleted }
        try {
            block()
        } finally {
            free.countDown()
        }
        VmHarness.settleCup(vm)
    }

    private fun startsOnTheBagJustPicked(id: (MainViewModel) -> String, start: suspend (MainViewModel) -> Boolean) {
        val vm = session()
        arm(vm, id(vm))
        val second = own(vm).profiles[1]
        whileTheLaneIsBusy(vm) {
            link(vm, second.id)
            assertEquals(own(vm).profiles[0].name, shotName(vm), "the pick waits for the lane")
            assertTrue(VmHarness.onMain("the Start") { start(vm) })
            assertEquals(second.name, shotName(vm))
        }
        assertEquals(second.name, shotName(vm))
    }

    @Test fun `a recipe's Start freezes the bag's profile just picked`() =
        startsOnTheBagJustPicked({ beanRecipe(it) }) { vm -> vm.recipeRun.act(RunActionKind.Start) }

    @Test fun `a remote's Start does too, on this hub's own pick`() =
        startsOnTheBagJustPicked({ beanRecipe(it) }) { vm ->
            val v = own(vm).recipeRun.view!!
            vm.recipeRun.relayedTap("recipeStep", "${v.runId},${v.current},start,${now()}") { error(it) }
        }

    @Test fun `a drink's Start runs the bag's profile just picked`() =
        startsOnTheBagJustPicked({ ESPRESSO }) { vm ->
            vm.recipeRun.act(RunActionKind.Start).also { assertTrue(VmHarness.bridge(vm).shotStarting()) }
        }

    @Test fun `the Coffee button's start of an armed drink does too`() =
        startsOnTheBagJustPicked({ ESPRESSO }) { vm ->
            VmHarness.session(vm).applyStartShot(tappedHere = true) == coffee.crema.machine.CommandOutcome.Accepted
        }

    /** A profile of the person's own, linked to the bag, with [id] armed on it; then it is deleted. */
    private fun armedOnADeletedProfile(vm: MainViewModel, id: String) {
        vm.setCupValue(coffee.crema.core.CupField.Dose, 21.0)
        VmHarness.settleCup(vm)
        VmHarness.onMain("a profile of one's own") { vm.quickSave("Own", asNew = true) }
        VmHarness.settleCup(vm)
        val copy = own(vm).profiles.first { it.name == "Own" }.id
        link(vm, copy)
        VmHarness.onMain("the pick") { vm.pickRecipe(id) }
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm(id, startOnPour = false) })
        VmHarness.settleCup(vm)
        assertEquals("Own", shotName(vm))
        vm.deleteProfile(copy)
        VmHarness.settleCup(vm)
    }

    @Test fun `with its profile deleted an armed shot takes the next choice`() {
        val vm = session()
        val second = own(vm).profiles[1]
        armedOnADeletedProfile(vm, beanRecipe(vm, fallback = second.id))
        assertEquals(second.name, shotName(vm))
    }

    @Test fun `with its profile deleted and no other an armed drink says so and doesn't start`() {
        val vm = session()
        armedOnADeletedProfile(vm, ESPRESSO)
        assertEquals("No profile", shotName(vm))
        assertFalse(VmHarness.onMain("the Start") { vm.recipeRun.act(RunActionKind.Start) })
        assertTrue("Pick a profile first: the shot needs one" in vm.ui.value.userMessages, "${vm.ui.value.userMessages}")
        assertFalse(VmHarness.bridge(vm).shotStarting())
        val second = own(vm).profiles[1]
        link(vm, second.id)
        VmHarness.settleCup(vm)
        assertEquals(second.name, shotName(vm))
    }

    /** Save asked before the drink started; it had by the time the copy is picked. */
    @Test fun `a copy a Save made doesn't end a drink that started meanwhile`() {
        val vm = session()
        val id = beanRecipe(vm)
        arm(vm, id)
        assertTrue(VmHarness.onMain("the Start") { vm.recipeRun.act(RunActionKind.Start) && vm.recipeRun.act(RunActionKind.Next) })
        val runId = own(vm).recipeRun.view?.runId
        val save = LibraryController::class.java.getDeclaredField("brewSave").apply { isAccessible = true }
            .get(VmHarness.library(vm)) as BrewSaveCore
        assertEquals("This drink goes on as it was", VmHarness.onMain("the copy's pick") { save.pickCopy(ESPRESSO, "Example", id) })
        assertEquals(id, own(vm).activeRecipeId)
        assertEquals(RunPhase.Running to runId, own(vm).recipeRun.view?.let { it.phase to it.runId })
    }

    private companion object {
        const val ESPRESSO = "builtin:drink-espresso"
    }
}
