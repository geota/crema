package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.DeviceRole
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Each row of recipes-unified §3.4's table on this device (#1226), over a real
 * VM on the recipe boot and the real core: what a pick does to a run that is
 * armed or between steps, and that none is made while something is being made.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipePicksVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    /** Bags "a" (active) and "b" in this device's library, before the VM loads it. */
    private fun writeTwoBags() =
        java.io.File(VmHarness.app().filesDir, "beanLibrary.json").writeText(
            coreJson.encodeToString(
                coffee.crema.beans.BeanLibrary.serializer(),
                coffee.crema.beans.BeanLibrary(
                    listOf(
                        coffee.crema.beans.newBean("Bag a", null, null, null, 0L).copy(id = "a", updatedAt = 1L),
                        coffee.crema.beans.newBean("Bag b", null, null, null, 0L).copy(id = "b", updatedAt = 1L),
                    ),
                    activeBeanId = "a",
                    grinders = listOf(coffee.crema.core.Grinder(id = "g", name = "Example grinder", scale = coffee.crema.core.GrindScale(0f, 50f, 1f, ""), updatedAt = 1L)),
                ),
            ),
        )

    private fun session(): MainViewModel {
        writeTwoBags()
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        de1(vm, 2)
        return vm
    }

    private fun de1(vm: MainViewModel, state: Int) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(
            NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), 0), SystemClock.elapsedRealtime().toULong(),
        ))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private val instruction = """{"id":"s_cup00000","kind":"instruction","text":"Warm the cup"}"""

    private fun shot(vm: MainViewModel) = VmHarness.ownState(vm).profiles.first().let {
        """{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"${it.id}","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
    }

    private fun store(vm: MainViewModel, slug: String, vararg steps: String): String {
        val doc = """{"v":1,"id":"recipe:$slug","name":"Example $slug","steps":[${steps.joinToString(",")}],"createdAt":1,"updatedAt":1}"""
        return assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)).also { VmHarness.idle() }
    }

    private fun state(vm: MainViewModel) = VmHarness.ownState(vm)
    private fun run(vm: MainViewModel) = state(vm).recipeRun.view
    private fun act(vm: MainViewModel, kind: RunActionKind) =
        assertTrue(VmHarness.onMain("$kind") { vm.recipeRun.act(kind) }, "$kind")

    /** An arm once the route takes input: what a run just ended may still be landing (a busy refusal). */
    private fun arm(vm: MainViewModel, id: String, startOnPour: Boolean = true): Boolean {
        VmHarness.idleUntil("the route takes input") { VmHarness.library(vm).recipeInputSettled }
        return VmHarness.onMain("arm") { vm.recipeRun.arm(id, startOnPour) }
    }

    /** A pick, as a person makes it: after what the last action changed is written, so no write begins under it. */
    private fun <T> tap(vm: MainViewModel, block: suspend () -> T): T {
        VmHarness.idleUntil("nothing waits to be written") {
            VmHarness.library(vm).recipeInputSettled && VmHarness.bridge(vm).recipeWaiting() == 0u
        }
        return VmHarness.onMain("the pick") { block() }.also { VmHarness.drainCoreLane(vm); VmHarness.idle() }
    }

    /** Recipe "first" picked and armed: a hand step, then a shot. */
    private fun armed(vm: MainViewModel, vararg more: String): String = store(vm, "first", instruction, shot(vm), *more).also { id ->
        tap(vm) { vm.pickRecipe(id) }
        assertTrue(arm(vm, id, startOnPour = false))
        VmHarness.idle()
        assertEquals(RunPhase.Armed, run(vm)?.phase)
    }

    /** "first" between its steps: the hand step done, the shot not started. */
    private fun between(vm: MainViewModel): String = armed(vm).also {
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals("s_shot0000", run(vm)?.current)
        assertNull(state(vm).brewPickLock(), "the pickers are open")
    }

    private fun otherProfile(vm: MainViewModel) = state(vm).let { s -> s.profiles.last { it.id != s.activeProfileId }.id }

    private fun awaitEnded(vm: MainViewModel, runId: String) {
        VmHarness.idleUntil("the pick's message") { state(vm).recipePickUndo != null }
        assertFalse(state(vm).recipeRun.armedOrLive, "ended")
        VmHarness.idleUntil("the run's record") { status(vm, runId) != null }
    }

    private fun status(vm: MainViewModel, runId: String): String? =
        VmHarness.onMain("the run") { VmHarness.library(vm).runJson(runId) }
            ?.let { Json.parseToJsonElement(it).jsonObject["status"]?.jsonPrimitive?.content }

    private fun undo(vm: MainViewModel) = tap(vm) { vm.undoRecipePick(assertNotNull(state(vm).recipePickUndo).seq) }

    /** Nothing was asked of the machine, and no run is armed or in progress. */
    private fun assertAtRest(vm: MainViewModel) {
        assertFalse(state(vm).recipeRun.armedOrLive, "no run")
        assertFalse(state(vm).shotStarting || state(vm).flowStarting, "nothing was started")
    }

    // ── Between steps ────────────────────────────────────────────────────

    @Test fun `between steps, a recipe ends the run as Partial and is picked, and Undo puts the selection back alone`() {
        val vm = session()
        val second = store(vm, "second", shot(vm))
        val first = between(vm)
        val runId = run(vm)!!.runId!!
        assertTrue(tap(vm) { vm.pickRecipe(second) })
        awaitEnded(vm, runId)
        assertEquals(second, state(vm).activeRecipeId)
        assertEquals("partial", status(vm, runId))
        assertEquals("Ended “Example first”", state(vm).recipePickUndo?.message)
        assertAtRest(vm)

        undo(vm)
        assertEquals(first, state(vm).activeRecipeId)
        assertNull(state(vm).recipePickUndo)
        assertEquals("partial", status(vm, runId), "the run stays ended")
        assertAtRest(vm)
    }

    @Test fun `between steps, a profile ends the run and leaves Manual, and Undo brings back the recipe and its profile`() {
        val vm = session()
        val first = between(vm)
        val runId = run(vm)!!.runId!!
        val before = state(vm).activeProfileId
        val other = otherProfile(vm)
        tap(vm) { vm.pickProfile(other) }
        awaitEnded(vm, runId)
        assertEquals(null to other, state(vm).let { it.activeRecipeId to it.activeProfileId })
        assertEquals("partial", status(vm, runId))

        undo(vm)
        assertEquals(first to before, state(vm).let { it.activeRecipeId to it.activeProfileId })
        assertAtRest(vm)
    }

    @Test fun `between steps, a profile loaded from the library ends the run, and Undo brings back the one before`() {
        val vm = session()
        val first = between(vm)
        val runId = run(vm)!!.runId!!
        val before = state(vm).activeProfileId
        val other = otherProfile(vm)
        assertTrue(tap(vm) { vm.loadProfile(other) })
        awaitEnded(vm, runId)
        assertEquals(first to other, state(vm).let { it.activeRecipeId to it.activeProfileId }, "a load leaves Manual on")

        undo(vm)
        assertEquals(first to before, state(vm).let { it.activeRecipeId to it.activeProfileId })
        assertAtRest(vm)
    }

    @Test fun `between steps, Make again ends the run as a pick does`() {
        val vm = session()
        val second = store(vm, "second", shot(vm))
        between(vm)
        val runId = run(vm)!!.runId!!
        assertTrue(tap(vm) { vm.mayMakeAgain(second) })
        assertTrue(state(vm).recipeRun.live, "asking ends nothing")
        assertTrue(tap(vm) { vm.makeAgain(second) })
        awaitEnded(vm, runId)
        assertEquals(second, state(vm).activeRecipeId)
    }

    @Test fun `the running recipe picked again goes on`() {
        val vm = session()
        val first = between(vm)
        val runId = run(vm)?.runId
        assertTrue(tap(vm) { vm.pickRecipe(first) })
        assertEquals(runId to true, run(vm)?.runId to state(vm).recipeRun.live)
        assertNull(state(vm).recipePickUndo)
    }

    @Test fun `Undo leaves alone what was picked since, and waits for a flow`() {
        val vm = session()
        val second = store(vm, "second", shot(vm))
        val third = store(vm, "third", shot(vm))
        between(vm)
        tap(vm) { vm.pickRecipe(second) }
        VmHarness.idleUntil("the pick's message") { state(vm).recipePickUndo != null }
        tap(vm) { vm.pickRecipe(third) }
        undo(vm)
        assertEquals(third, state(vm).activeRecipeId)

        assertTrue(arm(vm, third, startOnPour = false))
        tap(vm) { vm.pickRecipe(second) }
        de1(vm, 5)
        undo(vm)
        assertEquals(second, state(vm).activeRecipeId)
        assertEquals("Finish steaming first", vm.ui.value.userMessages.last())
    }

    // ── Armed ────────────────────────────────────────────────────────────

    @Test fun `armed, a recipe is picked with Undo, and the left one no longer starts on a pour`() {
        val vm = session()
        val (left, other) = state(vm).builtinRecipes.filter { (it.steps?.size ?: 0) >= 2 }.map { it.id }
        fun pour() = listOf(0f, 5f, 8f, 12f).forEach { g -> VmHarness.feedRecipe(vm, DeviceRole.CupScale, g) }
        tap(vm) { vm.pickRecipe(left) }
        assertTrue(arm(vm, left))
        assertTrue(tap(vm) { vm.pickRecipe(other) })
        assertEquals(other, state(vm).activeRecipeId)
        assertNotNull(state(vm).recipePickUndo)
        assertFalse(state(vm).recipeRun.armedOrLive, "ended at once")
        pour()
        assertFalse(state(vm).recipeRun.live, "the left recipe stays still")

        undo(vm)
        assertEquals(left, state(vm).activeRecipeId)
        pour()
        assertAtRest(vm)
    }

    @Test fun `armed, a profile or a library load ends the run, with Undo`() {
        val vm = session()
        for (load in listOf(false, true)) {
            val first = armed(vm)
            val before = state(vm).activeProfileId
            val other = otherProfile(vm)
            tap(vm) { if (load) vm.loadProfile(other) else vm.pickProfile(other) }
            assertEquals(other, state(vm).activeProfileId)
            assertFalse(state(vm).recipeRun.armedOrLive, "ended at once")
            undo(vm)
            assertEquals(first to before, state(vm).let { it.activeRecipeId to it.activeProfileId })
            assertAtRest(vm)
        }
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        assertTrue(VmHarness.rows(vm).isEmpty(), "nothing was made")
    }

    /** The profile the armed step runs, picked: the recipe is left all the same. */
    @Test fun `armed, a pick of the recipe's own profile leaves it`() {
        val vm = session()
        armed(vm)
        tap(vm) { vm.pickProfile(state(vm).profiles.first().id) }
        assertNull(state(vm).activeRecipeId)
        assertAtRest(vm)
    }

    @Test fun `a pick over a recipe the DE1's sleep parked offers no Undo`() {
        val vm = session()
        val second = store(vm, "second", shot(vm))
        armed(vm)
        de1(vm, 0)
        assertEquals(RunPhase.Parked, run(vm)?.phase)
        assertTrue(tap(vm) { vm.pickRecipe(second) })
        assertEquals(second, state(vm).activeRecipeId)
        assertNull(state(vm).recipePickUndo)
    }

    // ── A Save, and "Start from this shot" ───────────────────────────────

    private fun saveCopy(vm: MainViewModel, name: String): String {
        tap(vm) { vm.setCupValue(coffee.crema.core.CupField.Dose, 21.0) }
        VmHarness.settleCup(vm)
        tap(vm) { vm.quickSave(name, asNew = true) }
        return assertNotNull(state(vm).profiles.firstOrNull { it.name == name }, "saved").id
    }

    @Test fun `armed, a saved copy that loads ends the run with Undo`() {
        val vm = session()
        // Two shots: with one, its values are never saved to a profile (#1494).
        val first = armed(vm, shot(vm).replace("s_shot0000", "s_shot0001"))
        // The core readies the shot's profile on its next tick; a cup value set after it is the shot's.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(SystemClock.elapsedRealtime().toULong()))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        val before = state(vm).activeProfileId
        val copy = saveCopy(vm, "Example copy")
        assertEquals(copy, state(vm).activeProfileId)
        assertAtRest(vm)
        undo(vm)
        assertEquals(first to before, state(vm).let { it.activeRecipeId to it.activeProfileId })
    }

    @Test fun `a saved copy the core won't load is kept, with its words and Load now`() {
        val vm = session()
        val before = state(vm).activeProfileId
        de1(vm, 5)
        val copy = saveCopy(vm, "Example copy")
        assertEquals(before, state(vm).activeProfileId)
        val offer = assertNotNull(state(vm).loadNowOffer)
        assertEquals(copy to "Saved “Example copy” · Finish steaming first", offer.profileId to offer.message)
    }

    /** A logged shot on bag "b", stored before the VM loads History; the profile it names. */
    private fun logged(grinderId: String? = null): String {
        val profile = coreJson.decodeFromString(
            kotlinx.serialization.builtins.ListSerializer(coffee.crema.profiles.CremaProfile.serializer()), coffee.crema.core.builtinCremaProfiles(),
        ).last()
        val shot = coffee.crema.history.StoredShot(
            id = "shot-1", completedAtMs = 1_000L, durationMs = 30_000, doseG = 18.5f, grindSetting = "14.5", grinderId = grinderId,
            profileName = profile.name, bean = coffee.crema.core.ShotBean(beanId = "b", name = "Bag b"),
        )
        kotlinx.coroutines.runBlocking { assertTrue(coffee.crema.history.HistoryStore(VmHarness.app(), coreJson).save(listOf(shot))) }
        return profile.id
    }

    @Test fun `Start from this shot leaves an armed recipe, and is refused whole while the machine runs`() {
        val target = logged()
        val vm = session()
        assertNotEquals(target, state(vm).activeProfileId)
        armed(vm)
        fun now() = state(vm).let { listOf(it.activeProfileId, it.activeBeanId, it.qcGrind, it.recipeRun.view?.runId, it.recipeRun.view?.phase) }
        val before = now()
        de1(vm, 5)
        tap(vm) { vm.startFromShot("shot-1") }
        assertEquals(before, now())
        assertEquals("Finish steaming first", vm.ui.value.userMessages.last())
        de1(vm, 2)
        val runId = run(vm)?.runId
        tap(vm) { vm.startFromShot("shot-1") }
        assertNotNull(runId)
        assertEquals(listOf<Any?>(target, "b", "14.5"), state(vm).let { listOf(it.activeProfileId, it.activeBeanId, it.qcGrind) })
        assertAtRest(vm)
        // Every part it picked goes back in one Undo.
        undo(vm)
        assertEquals(listOf<Any?>("a", before[0]), state(vm).let { listOf(it.activeBeanId, it.activeProfileId) })
    }

    /** What "Start from this shot" set up, of the parts a pick may be asked for. */
    private fun setUp(vm: MainViewModel) = state(vm).let { listOf(it.activeProfileId, it.activeBeanId, it.activeGrinderId, it.qcGrind) }

    @Test fun `Start from this shot is made whole when what the pick ended is taken in at once`() {
        val target = logged(grinderId = "g")
        val vm = session()
        armed(vm)
        // Intake that is done before its caller suspends goes on in the pick's own turn.
        VmHarness.library(vm).recipeIntakeContext = kotlin.coroutines.EmptyCoroutineContext
        tap(vm) { vm.startFromShot("shot-1") }
        assertEquals(listOf<Any?>(target, "b", "g", "14.5"), setUp(vm))
        assertAtRest(vm)
    }

    @Test fun `a bag pick is never refused by the write its own commit asks for`() {
        val vm = session()
        VmHarness.library(vm).recipeIntakeContext = kotlin.coroutines.EmptyCoroutineContext
        tap(vm) { vm.setActiveBean("b") }
        assertEquals("b", state(vm).activeBeanId)
    }

    @Test fun `Start from this shot is made whole when the machine starts something halfway`() {
        val target = logged(grinderId = "g")
        val vm = session()
        armed(vm)
        // The DE1's news reaches the core on its own thread, between two parts of the plan.
        val steam = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Unconfined).launch {
            vm.ui.first { it.activeBeanId == "b" }
            VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(5, 0), SystemClock.elapsedRealtime().toULong())
        }
        tap(vm) { vm.startFromShot("shot-1") }
        assertTrue(steam.isCompleted)
        assertEquals(listOf<Any?>(target, "b", "g", "14.5"), setUp(vm))
    }

    // ── A bag or a grinder ───────────────────────────────────────────────

    /** Two bags with different linked profiles; the first is Brew's. */
    private fun bags(vm: MainViewModel): String {
        vm.updateBean("b", "") { it.copy(linkedProfileId = otherProfile(vm)) }
        VmHarness.idle()
        assertEquals("a", state(vm).activeBeanId)
        return "b"
    }

    @Test fun `a bag or a grinder leaves the run as it is, before the first step and after it`() {
        val vm = session()
        val b = bags(vm)
        val grinder = assertNotNull(vm.addGrinder("Example grinder")).id
        vm.updateBean(b, "") { it.copy(grinds = listOf(coffee.crema.core.BagGrind(grinder, "Example grinder", "14", starred = true))) }
        val id = armed(vm)
        val runId = run(vm)?.runId
        val profile = state(vm).activeProfileId
        val linked = state(vm).profiles.first { it.id == otherProfile(vm) }.name
        val said = vm.ui.value.userMessages.size
        tap(vm) { vm.setActiveBean(b) }
        // #1307: the bag, its grinder and grind; the armed recipe and its profile stay.
        assertEquals(Triple(b, grinder, "14"), state(vm).let { Triple(it.activeBeanId, it.activeGrinderId, it.brewGrindView().value) })
        assertEquals(Triple(id, profile, runId), state(vm).let { Triple(it.activeRecipeId, it.activeProfileId, run(vm)?.runId) })
        assertEquals(RunPhase.Armed, run(vm)?.phase)
        assertEquals(listOf("Recipe keeps its profile \u2014 \u201c$linked\u201d not loaded"), vm.ui.value.userMessages.drop(said))
        assertNull(state(vm).recipePickUndo)

        tap(vm) { vm.setActiveBean("a") }
        assertEquals(runId to RunPhase.Armed, run(vm)?.let { it.runId to it.phase })
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        val live = run(vm)?.runId
        tap(vm) { vm.setActiveBean(b) }
        tap(vm) { vm.setActiveGrinder(grinder) }
        assertEquals(b to grinder, state(vm).let { it.activeBeanId to it.activeGrinderId })
        assertEquals(live to true, run(vm)?.runId to state(vm).recipeRun.live, "the shot has its own profile")
        assertNull(state(vm).recipePickUndo)
    }

    @Test fun `a bag that changes a waiting bean's profile shot ends the run, and Undo picks the bag before`() {
        val vm = session()
        val b = bags(vm)
        val id = store(vm, "house", instruction,
            """{"id":"s_shot0000","kind":"shot","profile":{"type":"beanProfile","fallbackId":"${state(vm).profiles.first().id}","fallbackName":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}""")
        tap(vm) { vm.pickRecipe(id) }
        assertTrue(arm(vm, id, startOnPour = false))
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        val runId = run(vm)!!.runId!!
        val before = state(vm).activeProfileId
        // The run's end and the new bag are one step: nothing comes between them.
        val left = tap(vm) { vm.setActiveBean(b); state(vm).let { it.activeBeanId to it.recipeRun.armedOrLive } }
        assertEquals(b to false, left)
        awaitEnded(vm, runId)
        assertEquals(b, state(vm).activeBeanId)
        undo(vm)
        assertEquals(Triple("a", before, id), state(vm).let { Triple(it.activeBeanId, it.activeProfileId, it.activeRecipeId) })
        assertAtRest(vm)
    }

    private fun startsOnTheBeansProfile(bag: String?, linked: Boolean, fallback: Boolean) {
        val vm = session()
        val (forBag, kept, onBrew) = state(vm).profiles
        if (linked) vm.updateBean("a", "") { it.copy(linkedProfileId = forBag.id) }
        VmHarness.idle()
        tap(vm) { vm.setActiveBean(bag) }
        val from = if (fallback) kept.id else "profile:gone"
        val id = store(vm, "house",
            """{"id":"s_shot0000","kind":"shot","profile":{"type":"beanProfile","fallbackId":"$from","fallbackName":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}""")
        tap(vm) { vm.pickProfile(onBrew.id) }
        tap(vm) { vm.pickRecipe(id) }
        assertEquals(bag to onBrew.id, state(vm).let { it.activeBeanId to it.activeProfileId })
        assertTrue(arm(vm, id, startOnPour = false))
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(SystemClock.elapsedRealtime().toULong()))
        val want = if (linked) forBag else if (fallback) kept else onBrew
        VmHarness.idleUntil("the shot's profile is the one Brew has") { state(vm).activeProfileId == want.id }
        act(vm, RunActionKind.Start)
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        assertFalse(state(vm).recipeRun.stopped)
    }

    /** The profile the run's card names, and the one the core would start its shot on. */
    private fun shotOn(vm: MainViewModel, id: String): Pair<String?, String?> {
        val step = run(vm)!!.steps.first { it.detail is coffee.crema.core.StepDetail.Shot }
        val request = """{"doc":${vm.recipeDocJson(id)},"defaults":{"doseG":18,"ratio":2,"brewTempC":93,"preinfusionS":8}}"""
        val next = Json.parseToJsonElement(VmHarness.bridge(vm).recipeShotPreviewJson(request)).jsonObject["profile"]
        return step.secondary to next?.jsonObject?.get("name")?.jsonPrimitive?.content
    }

    private fun tick(vm: MainViewModel) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(SystemClock.elapsedRealtime().toULong()))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** #1488: armed and not started, a shot on the bag's profile follows another bag: what the card names is what starts. */
    private fun followsTheBag(recipe: (MainViewModel) -> String) {
        val vm = session()
        val (onBrew, forBag) = state(vm).profiles
        vm.updateBean("b", "") { it.copy(linkedProfileId = forBag.id) }
        tap(vm) { vm.pickProfile(onBrew.id) }
        val id = recipe(vm)
        tap(vm) { vm.pickRecipe(id) }
        assertTrue(arm(vm, id, startOnPour = false))
        tick(vm)
        assertEquals(onBrew.name to onBrew.name, shotOn(vm, id))
        val runId = run(vm)?.runId
        tap(vm) { vm.setActiveBean("b") }
        tick(vm)
        assertEquals(forBag.name to forBag.name, shotOn(vm, id))
        VmHarness.idleUntil("Brew has the bag's profile") { state(vm).activeProfileId == forBag.id }
        assertEquals(runId to id, run(vm)?.runId to state(vm).activeRecipeId, "the same run")
        act(vm, RunActionKind.Start)
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        assertEquals(forBag.name to forBag.name, shotOn(vm, id))
        assertFalse(state(vm).recipeRun.stopped)
    }

    @Test fun `an armed drink follows a bag picked before its Start`() = followsTheBag { "builtin:drink-espresso" }

    @Test fun `an armed shot on the bean's profile follows a bag picked before its Start`() = followsTheBag { vm ->
        store(vm, "house",
            """{"id":"s_shot0000","kind":"shot","profile":{"type":"beanProfile","fallbackId":"profile:gone","fallbackName":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}""")
    }

    @Test fun `with no profile to use Start is refused in words`() {
        val vm = session()
        vm.archiveBuiltinProfile(assertNotNull(state(vm).activeProfileId))
        VmHarness.idle()
        assertNull(state(vm).activeProfileId, "none on Brew")
        tap(vm) { vm.pickRecipe("builtin:drink-espresso") }
        val said = vm.ui.value.userMessages.size
        assertFalse(arm(vm, "builtin:drink-espresso", startOnPour = false))
        assertTrue(vm.ui.value.userMessages.drop(said).any { "Pick a profile first" in it }, vm.ui.value.userMessages.toString())
        assertAtRest(vm)
    }

    /** A copy saved while the drink isn't finished is stored; the drink goes on, and stays on Brew. */
    @Test fun `a drink's copy saved during it leaves it running`() {
        val vm = session()
        val drink = "builtin:drink-iced-latte"
        tap(vm) { vm.pickProfile(state(vm).profiles.first().id) }
        tap(vm) { vm.pickRecipe(drink) }
        assertTrue(arm(vm, drink, startOnPour = false))
        tick(vm)
        act(vm, RunActionKind.Start)
        val runId = run(vm)!!.runId
        vm.setCupValue(coffee.crema.core.CupField.Yield, 41.0)
        VmHarness.settleCup(vm)
        val said = vm.ui.value.userMessages.size
        VmHarness.onMain("the save") { vm.quickSave("Example copy", toProfile = false) }
        VmHarness.settleCup(vm)
        // The store writes it off Main, and says so once it's in.
        VmHarness.idleUntil("the copy") {
            state(vm).brewLibrary.ownDocRecipes.any { it.name == "Example copy" } &&
                vm.ui.value.userMessages.drop(said).any { it.startsWith("Saved “Example copy”") }
        }
        val copy = state(vm).brewLibrary.ownDocRecipes.single { it.name == "Example copy" }
        assertTrue("41" in assertNotNull(vm.recipeDocJson(copy.id)))
        assertEquals(Triple(drink, runId, RunPhase.Running), Triple(state(vm).activeRecipeId, run(vm)?.runId, run(vm)?.phase))
        assertNull(vm.ui.value.loadNowOffer)
        assertTrue(vm.ui.value.userMessages.drop(said).any { it.startsWith("Saved “Example copy”") }, vm.ui.value.userMessages.toString())
    }

    /** #1488: these armed with no profile, and Start was refused. */
    @Test fun `a shot on the bean's profile starts on the bag's linked one`() = startsOnTheBeansProfile("a", linked = true, fallback = true)

    @Test fun `with an unlinked bag it starts on its fallback`() = startsOnTheBeansProfile("a", linked = false, fallback = true)

    @Test fun `with no bag it starts on its fallback`() = startsOnTheBeansProfile(null, linked = false, fallback = true)

    @Test fun `with an unlinked bag and its fallback gone it starts on Brew's`() = startsOnTheBeansProfile("a", linked = false, fallback = false)

    @Test fun `with no bag and its fallback gone it starts on Brew's`() = startsOnTheBeansProfile(null, linked = false, fallback = false)

    // ── While something is being made ────────────────────────────────────

    /** Every pick is refused with [message], and the selection and the run stay. */
    private fun assertAllRefused(vm: MainViewModel, message: String, other: String, bag: String, grinder: String) {
        val profile = otherProfile(vm)
        fun now() = state(vm).let { listOf(it.activeRecipeId, it.activeProfileId, it.activeBeanId, it.activeGrinderId, it.recipeRun.view?.runId) }
        val before = now()
        val picks = listOf<Pair<String, () -> Any?>>(
            "a recipe" to { vm.pickRecipe(other) },
            "a profile" to { vm.pickProfile(profile) },
            "a library load" to { vm.loadProfile(profile) },
            "Make again" to { vm.makeAgain(other) },
            "a bag" to { vm.setActiveBean(bag) },
            "a grinder" to { vm.setActiveGrinder(grinder) },
        )
        for ((what, pick) in picks) {
            val said = vm.ui.value.userMessages.size
            tap(vm) { pick() }
            assertEquals(before, now(), "$what during $message")
            assertEquals(listOf(message), vm.ui.value.userMessages.drop(said), what)
        }
        assertEquals(message to true, state(vm).brewPickLock()?.let { it.note to it.recipesLocked }, "the rows say it")
        assertNull(state(vm).recipePickUndo)
    }

    @Test fun `while the machine runs every pick is refused, between the steps of a recipe too`() {
        val vm = session()
        val bag = bags(vm)
        val grinder = assertNotNull(vm.addGrinder("Example grinder")).id
        val second = store(vm, "second", shot(vm))
        between(vm)
        for ((flow, message) in listOf(5 to "Finish steaming first", 6 to "Finish the hot water first", 4 to "Finish the current shot first")) {
            de1(vm, flow)
            assertAllRefused(vm, message, second, bag, grinder)
            if (flow != 4) de1(vm, 2)
        }
    }

    @Test fun `while the hand clock runs or is paused every pick is refused`() {
        val vm = session()
        val bag = bags(vm)
        val grinder = assertNotNull(vm.addGrinder("Example grinder")).id
        val second = store(vm, "second", shot(vm))
        armed(vm)
        act(vm, RunActionKind.Start)
        assertAllRefused(vm, "Finish the current brew first", second, bag, grinder)
        act(vm, RunActionKind.Pause)
        assertEquals(RunPhase.Paused, run(vm)?.phase)
        assertAllRefused(vm, "Finish the current brew first", second, bag, grinder)
    }

    // ── The recipe's grinder settings (#861) ─────────────────────────────

    /** Recipe [slug], a shot with grinder settings for a Motto 80. */
    private fun withGrinderSettings(vm: MainViewModel, slug: String): String {
        val doc = """{"v":1,"id":"recipe:$slug","name":"Example $slug","steps":[${shot(vm)}],""" +
            """"grinderSettings":[{"grinderModel":"bookoo-motto-80","settings":{"grindRpm":1200}}],"createdAt":1,"updatedAt":1}"""
        return assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)).also { VmHarness.idle() }
    }

    private fun motto(vm: MainViewModel) {
        val g = assertNotNull(vm.addGrinder("", "bookoo-motto-80"))
        VmHarness.onMain("the grinder") { vm.setActiveGrinder(g.id) }
        VmHarness.idle()
    }

    @Test fun `a pick that ends a run sets the grinder once it has ended, and a select-only pick sends nothing`() {
        val vm = session()
        motto(vm)
        val second = withGrinderSettings(vm, "second")
        // Select only (a save, a duplicate, arming a session): nothing goes.
        assertTrue(tap(vm) { vm.pickRecipe(second, origin = null) })
        assertEquals(second, state(vm).activeRecipeId)
        assertNull(state(vm).grinderApplyFor, "nothing submitted")
        assertNull(state(vm).recipeGrinderNote())

        between(vm)
        val runId = run(vm)!!.runId!!
        assertTrue(tap(vm) { vm.pickRecipe(second) })
        awaitEnded(vm, runId)
        VmHarness.drainCoreLane(vm)
        VmHarness.idleUntil("the grinder message") { state(vm).recipeGrinderNote() != null }
        assertEquals(second, state(vm).grinderApplyFor?.recipeId)
        assertEquals("BOOKOO Motto 80 isn't connected. It's set when it connects.", state(vm).recipeGrinderNote()?.message)
    }

    /** Hold [g] on the dose scale for 1.2 s from [at], on the core's clock. */
    private fun weighBeans(vm: MainViewModel, g: Double, at: Long) = repeat(13) { i ->
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(
            NotificationSource.DOSE_SCALE_WEIGHT, bookooFrame(g), (at + i * 100).toULong(),
        ))
    }.also { VmHarness.drainCoreLane(vm); VmHarness.idle() }

    private fun bookooFrame(g: Double) = ByteArray(20).also { b ->
        val cg = (g * 100).toInt()
        b[0] = 0x03; b[1] = 0x0B; b[6] = '+'.code.toByte()
        b[7] = (cg shr 16).toByte(); b[8] = (cg shr 8).toByte(); b[9] = cg.toByte()
        b[19] = b.take(19).fold(0) { x, y -> x xor y.toInt() }.toByte()
    }

    /** #1216: a picked recipe's hand brew sets how much the dose scale takes, and only for as long as it is picked. */
    @Test
    fun aPickedHandBrewTakesItsOwnWeightOfBeans() {
        val vm = session()
        val doc = """{"v":1,"id":"recipe:two","name":"Example two","steps":[{"id":"s_pour0000","kind":"pour","advance":"manual","target":{"mode":"total","g":560,"on":"cupScale"}}],"brew":{"method":"pourover","doseG":35,"water":{"mode":"ratio","value":16}},"createdAt":1,"updatedAt":1}"""
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)).also { VmHarness.idle() }
        VmHarness.bridge(vm).connectDoseScale("BOOKOO_SC", emptyList())
        val at = SystemClock.elapsedRealtime()
        fun ready() = assertNotNull(vm.recipeReadyView(id)?.brew).doseG

        weighBeans(vm, 34.0, at)
        assertEquals(35f, ready(), "over 30 g with a profile picked: a cup that wasn't tared")
        tap(vm) { vm.pickRecipe(id) }
        weighBeans(vm, 0.0, at + 2_000)
        weighBeans(vm, 34.0, at + 4_000)
        assertEquals(34f, ready())
        assertNull(state(vm).resolvedCup?.dose?.note, "no shot's dose")

        tap(vm) { vm.pickProfile(otherProfile(vm)) }
        assertEquals(35f, ready(), "left: its beans go")
    }

    // ── A scale button while a recipe is picked (#700) ───────────────────

    private val picked = "A recipe is picked \u00b7 Pick a profile to start a shot"

    /** Press the button mapped to Start / stop shot at [at]; the pill's words. */
    private fun pressStart(vm: MainViewModel, at: Long): String? {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(
            NotificationSource.SCALE_BUTTON, byteArrayOf(2), at.toULong(),
        ))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        return state(vm).scaleButtonPill?.title
    }

    private fun startButton(vm: MainViewModel) {
        VmHarness.bridge(vm).connectScale("Skale", emptyList())
        vm.setScaleButtonAction(
            "Skale II", 2, false, coffee.crema.core.ButtonContext.Any, coffee.crema.core.ButtonAction.StartStopShot,
        )
        VmHarness.idle()
    }

    private fun storeRecipe(vm: MainViewModel): String {
        val doc = """{"v":1,"id":"recipe:two","name":"Example two","steps":[{"id":"s_pour0000","kind":"pour","advance":"manual","target":{"mode":"total","g":240,"on":"cupScale"}}],"brew":{"method":"pourover","doseG":15,"water":{"mode":"ratio","value":16}},"createdAt":1,"updatedAt":1}"""
        return assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)).also { VmHarness.idle() }
    }

    /** With [then] done to a picked recipe that isn't armed, the button's words before and after. */
    private fun pickedThen(then: suspend (MainViewModel, String) -> Unit): Pair<String?, String?> {
        val vm = session()
        startButton(vm)
        val id = storeRecipe(vm)
        tap(vm) { vm.pickRecipe(id) }
        assertTrue(state(vm).inManualMode())
        assertFalse(state(vm).recipeRun.armedOrLive, "picked, not armed")
        val at = SystemClock.elapsedRealtime()
        val before = pressStart(vm, at)
        tap(vm) { then(vm, id) }
        assertFalse(state(vm).inManualMode(), "Brew shows the profile")
        // Past the button's debounce.
        return before to pressStart(vm, maxOf(at, SystemClock.elapsedRealtime()) + 1_000)
    }

    @Test
    fun aPickedRecipeStartsNoShotFromAScaleButtonUntilAProfileIsPicked() =
        assertEquals(picked to "Shot started", pickedThen { vm, _ -> vm.pickProfile(otherProfile(vm)) })

    /** Brew goes back to the profile when its recipe goes, and the button with it. */
    @Test
    fun aDeletedPickedRecipeFreesTheScaleButton() =
        assertEquals(picked to "Shot started", pickedThen { vm, id -> vm.deleteBrewRecipe(id) })

    @Test
    fun aPickedRecipeGoneInARestoreFreesTheScaleButton() =
        assertEquals(picked to "Shot started", pickedThen { vm, _ ->
            // Not runBlocking: the pick's own write may hold the store's lock, and needs Main to let go.
            VmHarness.guidedBrew(vm).restoreRecipes(emptyList(), emptyList(), null, null)
        })
}
