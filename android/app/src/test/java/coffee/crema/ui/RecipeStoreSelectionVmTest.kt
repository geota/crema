package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.BrewMode
import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import coffee.crema.core.ProfileSyncOutput
import coffee.crema.core.ProfileSyncStatus
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.WriteTarget
import coffee.crema.history.Stage2Rule
import coffee.crema.machine.CommandOutcome
import coffee.crema.persist.SafeFile
import coffee.crema.settings.ConfigSnapshot
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CountDownLatch
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * The profile on screen and the one on the DE1 stay the same around a recipe
 * (#1396), over a real VM on the recipe boot and the real core: profile A is
 * picked, then a recipe whose shot runs profile B is armed. The core puts B on
 * the DE1 and has the shell store it (`StoreSelection`, recipes-unified §3.6).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeStoreSelectionVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private var store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    // ── The DE1 ──────────────────────────────────────────────────────────

    private fun now() = SystemClock.elapsedRealtime().toULong()

    private fun lane(vm: MainViewModel) = repeat(3) { VmHarness.drainCoreLane(vm); VmHarness.idle() }

    private fun notify(vm: MainViewModel, source: NotificationSource, data: ByteArray, at: ULong = now()) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, data, at))
        lane(vm)
    }

    /** Past the dial's settle, with the core's ticks and every write landed. */
    private fun settle(vm: MainViewModel) {
        repeat(6) {
            VmHarness.advance(700)
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(now()))
            lane(vm)
        }
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        lane(vm)
    }

    /** A session on a DE1 that takes every write and acks every profile. */
    private fun session(role: String? = null): MainViewModel {
        role?.let { VmHarness.persistRole(it) }
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        val write: suspend (WriteTarget, ByteArray, Boolean, () -> UInt?, (() -> Boolean)?, coffee.crema.ble.SettingWriteOrder.Place?) -> Boolean = { target, data, _, _, _, _ ->
            val ack = when (target) {
                WriteTarget.De1ProfileHeader -> NotificationSource.DE1_HEADER_ACK
                WriteTarget.De1ProfileFrame -> NotificationSource.DE1_FRAME_ACK
                else -> null
            }
            ack?.let { VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(it, data, now())) }
            true
        }
        CoreLane::class.java.getDeclaredField("writeDe1").apply { isAccessible = true }.set(VmHarness.coreLane(vm), write)
        VmHarness.appStart(vm)
        connect(vm)
        return vm
    }

    private fun machine(vm: MainViewModel) = MainViewModel::class.java.declaredFields.single { it.type == MachineSessionController::class.java }
        .apply { isAccessible = true }.get(vm) as MachineSessionController

    /** The DE1 gets ready, as the VM's `onDe1Ready` takes it. */
    private fun connect(vm: MainViewModel) {
        notify(vm, NotificationSource.DE1_MMR_READ, ByteArray(20).also { it[1] = 0x80.toByte(); it[3] = 0x0C; it[4] = 1 }) // its model
        notify(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        machine(vm).pushStopTargets()
        lane(vm)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).connectSweep("{}", now()))
        settle(vm)
    }

    private fun reconnect(vm: MainViewModel) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).de1LinkLost())
        lane(vm)
        connect(vm)
    }

    /** A shot pulled at the group head: the profile History names. */
    private fun pull(vm: MainViewModel): String? {
        val t = SystemClock.elapsedRealtime()
        val rows = VmHarness.rows(vm).size
        notify(vm, NotificationSource.DE1_STATE, byteArrayOf(4, 5), t.toULong())
        for (i in 1..48) {
            val sample = intArrayOf(0x12, 0x34, 0x90, 0, 0x28, 0, 0x5C, 0x80, 0, 0x58, 0, 0x5A, 0, 0x5D, 0, 0x60, 0x40, minOf(i, 3), 0x96)
            notify(vm, NotificationSource.DE1_SHOT_SAMPLE, sample.map { it.toByte() }.toByteArray(), (t + 250L * i).toULong())
        }
        notify(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), (t + 12_250).toULong())
        VmHarness.advance(12_300)
        settle(vm)
        VmHarness.idleUntil("the shot") { VmHarness.rows(vm).size > rows }
        return VmHarness.rows(vm).first().profileName
    }

    // ── The profiles and the recipe ──────────────────────────────────────

    private fun state(vm: MainViewModel) = VmHarness.ownState(vm)
    private fun a(vm: MainViewModel) = state(vm).profiles.first { it.source != "custom" }
    private fun b(vm: MainViewModel) = state(vm).profiles.last { it.beverageType == a(vm).beverageType }
    private fun act(vm: MainViewModel, kind: RunActionKind) = assertTrue(VmHarness.onMain("$kind") { vm.recipeRun.act(kind) }, "$kind")

    /** The library's profile [id] with no recipe on it, as the core prints it. */
    private fun fingerprint(vm: MainViewModel, id: String): String? = coreJson.decodeFromString(
        ProfileSyncOutput.serializer(), CremaBridge().setDesiredProfile(VmHarness.library(vm).profileJson(id), null, 0uL),
    ).status.desired

    private fun sync(vm: MainViewModel) = coreJson.decodeFromString(ProfileSyncStatus.serializer(), VmHarness.bridge(vm).profileSyncStatus())

    /** A picked and on the DE1, then the recipe picked and armed. */
    private fun armed(vm: MainViewModel, vararg profiles: String = arrayOf(b(vm).id)): String {
        vm.pickProfile(a(vm).id)
        settle(vm)
        assertEquals(fingerprint(vm, a(vm).id), sync(vm).lastPushed, "A is on the DE1")
        return arm(vm, *profiles)
    }

    private fun arm(vm: MainViewModel, vararg profiles: String): String {
        val shots = profiles.withIndex().joinToString(",") { (i, id) ->
            """{"id":"s_shot000$i","kind":"shot","profile":{"type":"profile","id":"$id","name":"B"},"doseG":17,"yieldTarget":{"mode":"grams","value":41}}"""
        }
        val doc = """{"v":1,"id":"recipe:example","name":"Example","steps":[{"id":"s_cup00000","kind":"instruction","text":"Warm the cup"},$shots],"createdAt":1,"updatedAt":1}"""
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        VmHarness.idle()
        VmHarness.onMain("the pick") { vm.pickRecipe(id) }
        // The core hears of the pick on its lane. After the arm, that alone
        // readies the shot: before the tick or the connect the test is about.
        VmHarness.drainCoreLane(vm)
        assertTrue(VmHarness.onMain("the arm") { vm.recipeRun.arm(id, startOnPour = false) })
        return id
    }

    /** B with the recipe's values, on Brew and on the DE1. */
    private fun assertRecipesProfile(vm: MainViewModel, phase: RunPhase) {
        assertEquals(b(vm).id, state(vm).activeProfileId, "Brew names the recipe's profile")
        assertEquals(41f, state(vm).resolvedCup?.yieldG?.value?.toFloat(), "and shows its yield")
        val sync = sync(vm)
        assertEquals(sync.desired, sync.lastPushed, "the DE1 holds what the core wants")
        assertTrue(sync.desired !in listOf(null, fingerprint(vm, a(vm).id)), "which isn't A")
        assertEquals(phase, state(vm).recipeRun.view?.phase, "the recipe goes on")
    }

    private fun assertA(vm: MainViewModel) {
        assertEquals(a(vm).id, state(vm).activeProfileId)
        assertEquals(fingerprint(vm, a(vm).id), sync(vm).let { if (it.lastPushed == it.desired) it.desired else null }, "A is on the DE1")
    }

    // ── What a person gets ───────────────────────────────────────────────

    @Test fun `an armed recipe's profile is the one on Brew, and a reconnect goes on with the recipe`() {
        val vm = session()
        val id = armed(vm)
        settle(vm)
        assertRecipesProfile(vm, RunPhase.Armed)
        assertEquals(id, state(vm).activeRecipeId)
        reconnect(vm)
        assertRecipesProfile(vm, RunPhase.Armed)

        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        settle(vm)
        reconnect(vm)
        assertRecipesProfile(vm, RunPhase.Running)
        assertEquals(b(vm).name, pull(vm))
    }

    @Test fun `a relaunch goes on with the armed recipe and its profile`() {
        session().let { armed(it); settle(it) }
        VmHarness.end(store)
        store = ViewModelStore()
        val vm = session()
        assertEquals(b(vm).id, state(vm).activeProfileId)
        assertEquals(RunPhase.Armed, state(vm).recipeRun.view?.phase)
        assertTrue(sync(vm).desired != fingerprint(vm, a(vm).id), "A isn't sent")
    }

    @Test fun `Coffee on the recipe's shot step runs the recipe's shot`() {
        val vm = session()
        armed(vm)
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        settle(vm)
        vm.startShot()
        settle(vm)
        assertRecipesProfile(vm, RunPhase.Running)
    }

    @Test fun `after the recipe is made, Brew names the profile the next pull runs`() {
        val vm = session()
        armed(vm)
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        settle(vm)
        assertEquals(b(vm).name, pull(vm))
        assertNotNull(state(vm).recipeRun.finished, "made")
        assertEquals(b(vm).id, state(vm).activeProfileId)
        assertEquals(b(vm).name, pull(vm))
    }

    @Test fun `with the armed recipe deleted, Espresso shows the profile the DE1 holds`() {
        val vm = session()
        val id = armed(vm)
        settle(vm)
        vm.deleteBrewRecipe(id)
        settle(vm)
        assertEquals(BrewMode.Espresso, state(vm).brewView().mode)
        assertEquals(b(vm).id, state(vm).activeProfileId)
        assertEquals(b(vm).name, pull(vm))
    }

    @Test fun `the profile before is one pick away, here and from a remote`() {
        val vm = session("primary")
        fun sent() = coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson()).activeProfileId
        armed(vm)
        settle(vm)
        assertEquals(b(vm).id, sent(), "a remote is told the recipe's profile")
        VmHarness.onMain("the pick") { vm.pickProfile(a(vm).id) }
        settle(vm)
        assertA(vm)

        armed(vm)
        settle(vm)
        assertEquals(CommandOutcome.Accepted, VmHarness.onMain("the remote's pick") {
            VmHarness.proxyController(vm).handleRelayedControl("setActiveProfile", a(vm).id, "remote-1", "Example phone")
        })
        settle(vm)
        assertA(vm)
        assertEquals(a(vm).id, sent())
    }

    @Test fun `once the recipe is ended, the DE1 holds the profile's own yield, and Brew the picked recipe's`() {
        val vm = session()
        armed(vm)
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        settle(vm)
        assertRecipesProfile(vm, RunPhase.Running)
        act(vm, RunActionKind.End)
        settle(vm)
        assertEquals(b(vm).id, state(vm).activeProfileId)
        assertEquals(fingerprint(vm, b(vm).id), sync(vm).lastPushed, "B without the recipe's values is on the DE1")
        assertEquals(b(vm).yieldOut, state(vm).stopTargets?.weightConfiguredG, "the target")
        // The recipe is still picked: this cup is its next one (#1494).
        assertNotNull(state(vm).activeRecipeId)
        assertEquals(41f, state(vm).resolvedCup?.yieldG?.value?.toFloat(), "the recipe's cup")
        vm.pickProfile(b(vm).id)
        settle(vm)
        assertEquals(b(vm).yieldOut, state(vm).resolvedCup?.yieldG?.value?.toFloat(), "the profile's cup")
    }

    // ── Two at once ──────────────────────────────────────────────────────

    /** The core has readied the shot's profile; its word is on the way to Main. */
    private fun readied(vm: MainViewModel) {
        armed(vm)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(now()))
        VmHarness.drainCoreLane(vm)
        assertEquals(a(vm).id, state(vm).activeProfileId, "not stored yet")
    }

    @Test fun `a profile picked before the recipe's is stored stands`() {
        val vm = session()
        readied(vm)
        vm.pickProfile(a(vm).id)
        settle(vm)
        assertA(vm)
        assertEquals(null, state(vm).activeRecipeId)
    }

    @Test fun `a send of the profile before, still waiting, doesn't end the recipe`() {
        val vm = session()
        readied(vm)
        val go = CountDownLatch(1)
        VmHarness.coreLane(vm).post { go.await() }
        machine(vm).pushStopTargets()
        VmHarness.idle()
        assertEquals(b(vm).id, state(vm).activeProfileId, "stored")
        go.countDown()
        settle(vm)
        assertRecipesProfile(vm, RunPhase.Armed)
    }

    @Test fun `a remote is never told the recipe's profile with the cup before it`() {
        val vm = session("primary")
        fun snapshot() = coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson())
        readied(vm)
        assertEquals(a(vm).id, snapshot().activeProfileId)
        VmHarness.idle()
        val told = snapshot()
        assertEquals(b(vm).id, told.activeProfileId)
        val cup = assertNotNull(told.cup?.resolved)
        assertEquals(17f to 41f, cup.dose.value to cup.yieldG.value, "the recipe's dose and yield")
    }

    @Test fun `a recipe armed before the DE1 connects goes on with its profile`() {
        val vm = session()
        vm.pickProfile(a(vm).id)
        settle(vm)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).de1LinkLost())
        lane(vm)
        arm(vm, b(vm).id)
        assertEquals(a(vm).id, state(vm).activeProfileId, "the connect sends A")
        connect(vm)
        assertRecipesProfile(vm, RunPhase.Armed)
    }

    // ── A profile deleted under the recipe ───────────────────────────────

    /** A copy of B in the library, which can be deleted. */
    private fun custom(vm: MainViewModel): String {
        val raw = coreJson.parseToJsonElement(assertNotNull(VmHarness.library(vm).profileJson(b(vm).id))).jsonObject
        val copy = raw + mapOf("id" to JsonPrimitive("profile:example"), "name" to JsonPrimitive("Example copy"), "source" to JsonPrimitive("custom"))
        runBlocking { VmHarness.library(vm).adoptCustomProfile(JsonObject(copy).toString()) }
        VmHarness.idle()
        return "profile:example"
    }

    /** What the DE1 holds and the core wants, which are the same. */
    private fun held(vm: MainViewModel) = sync(vm).let { assertEquals(it.desired, it.lastPushed); assertNotNull(it.desired) }

    @Test fun `deleting the recipe's profile keeps its shot and stop target`() {
        val vm = session()
        val own = custom(vm)
        armed(vm, own)
        settle(vm)
        assertEquals(own, state(vm).activeProfileId)
        val before = held(vm)
        vm.deleteProfile(own)
        settle(vm)
        assertEquals(null, state(vm).activeProfileId, "no profile, never another one")
        assertEquals(before, held(vm), "the DE1 keeps it")
        assertEquals(41f, state(vm).stopTargets?.weightConfiguredG)
        assertEquals(RunPhase.Armed, state(vm).recipeRun.view?.phase)
    }

    @Test fun `a next shot whose profile was deleted shows no profile, not the one before`() {
        val vm = session()
        val own = custom(vm)
        armed(vm, b(vm).id, own)
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        settle(vm)
        assertEquals(b(vm).id, state(vm).activeProfileId)
        vm.deleteProfile(own)
        pull(vm)
        settle(vm)
        assertEquals(null, state(vm).activeProfileId)
        assertTrue(held(vm) != fingerprint(vm, b(vm).id))
        assertEquals(41f, state(vm).stopTargets?.weightConfiguredG)
        assertEquals(RunPhase.Running, state(vm).recipeRun.view?.phase)
    }
}
