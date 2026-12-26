package coffee.crema.ui

import coffee.crema.ble.proxy.TEST_PEER
import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.proxy.CodecFrameLink
import coffee.crema.ble.proxy.Frame
import coffee.crema.ble.proxy.FrameCodec
import coffee.crema.ble.proxy.Golden
import coffee.crema.ble.proxy.PROXY_PROTOCOL_VERSION
import coffee.crema.ble.proxy.RelayHub
import coffee.crema.ble.proxy.RemoteClient
import coffee.crema.core.HotWaterMode
import coffee.crema.core.HotWaterTarget
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * The primary's half of the relayed-verb wire: a real [MainViewModel] built in
 * the persisted primary role, its own [RelayHub] (the one ProxyController
 * built), its pairing prompt, the machine command codec and the VM's verb
 * bodies, fed each golden `control` text over an in-memory codec link. Every
 * fixture must be answered as expected (`ControlOk`, or a `ControlErr` with
 * the primary's reason), and every accepted config verb must land in the
 * primary's UI state. That pins the dispatcher side of the wire.
 *
 * Everything runs on the Robolectric main looper, so the test is
 * deterministic: no socket, no sleeps. (In production the hub runs on the
 * relay server's threads and the dispatcher moves each command onto Main.)
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RelayedVerbPrimaryDispatchTest {

    private val store = ViewModelStore()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private lateinit var vm: MainViewModel
    private lateinit var client: CodecFrameLink
    private val replies = CopyOnWriteArrayList<Frame>()

    /** How a config verb shows on the primary: [prime] first moves the state
     *  away from the sample's value (so the check can't pass vacuously), then
     *  [applied] must hold once the relayed verb ran. */
    private class Effect(val prime: (MainViewModel) -> Unit = {}, val applied: (MainUiState) -> Boolean)

    private val effects: Map<String, Effect> = mapOf(
        "setActiveProfile" to Effect(prime = { vm ->
            // The startShot fixture left a start pending, which locks a
            // peer's profile pick (brew-modes §4; its own test is below).
            vm.stopShot()
            VmHarness.idleUntil("the pending start cancelled") { !vm.ui.value.shotStarting && !vm.ui.value.shotInProgress }
            vm.setActiveProfile(vm.ui.value.profiles.first { it.id != SAMPLE_PROFILE_ID }.id)
        }) {
            it.activeProfileId == SAMPLE_PROFILE_ID
        },
        "setActiveBean.none" to Effect(prime = { it.setActiveBean("bean-2") }) { it.activeBeanId == null },
        "setStopOnWeight" to Effect(prime = { it.setStopOnWeight(false) }) { it.stopOnWeight },
        "setAutoTare" to Effect(prime = { it.setAutoTare(true) }) { !it.autoTare },
        "setQcGrind" to Effect { it.qcGrind == "14.5" },
        "setQcGrind.text" to Effect { it.qcGrind == "2.1.3" },
        // This cup is the core's (#662): a relayed change lands in it (#663).
        "adjustCup.grams" to Effect { it.resolvedCup?.let { c -> c.dose.value == 18f && c.yieldG.value == 36f && c.brewTemp.value == 93f && c.preinf.value == 8f } == true },
        "adjustCup.noPreinf" to Effect(prime = { it.resetCup(); VmHarness.settleCup(it) }) { it.resolvedCup?.let { c -> c.dose.value == 18f && c.yieldG.value == 36f && c.brewTemp.value == 93f } == true },
        "adjustCup.ratio" to Effect(prime = { it.resetCup(); VmHarness.settleCup(it) }) {
            it.resolvedCup?.let { c -> (c.yieldTarget as? coffee.crema.core.YieldTarget.Ratio)?.value == 2.5f && c.yieldG.from == coffee.crema.core.Level.Cup } == true
        },
        "adjustCup.doseOnly" to Effect(prime = { it.resetCup(); VmHarness.settleCup(it) }) {
            it.resolvedCup?.let { c -> c.dose.value == 18.5f && c.dose.from == coffee.crema.core.Level.Cup && c.yieldG.from != coffee.crema.core.Level.Cup } == true
        },
        "resetCup.yield" to Effect(prime = { it.setCupValue(coffee.crema.core.CupField.Yield, 41.0); it.setCupValue(coffee.crema.core.CupField.BrewTemp, 95.0); VmHarness.settleCup(it) }) {
            it.resolvedCup?.let { c -> c.yieldG.from != coffee.crema.core.Level.Cup && c.brewTemp.from == coffee.crema.core.Level.Cup } == true
        },
        "resetCup" to Effect(prime = { it.setCupValue(coffee.crema.core.CupField.BrewTemp, 95.0); VmHarness.settleCup(it) }) { !it.hasCupChanges() },
        // #488: a grinder this primary owns.
        "setActiveGrinder" to Effect(prime = { vm -> vm.addGrinder(SAMPLE_GRINDER_NAME); vm.setActiveGrinder(null) }) {
            it.activeGrinderId == SAMPLE_GRINDER_ID
        },
        "setActiveGrinder.none" to Effect(prime = { it.setActiveGrinder(SAMPLE_GRINDER_ID) }) { it.activeGrinderId == null },
        // #488 (F8): the primary's Save on its own profile: a dial on the
        // built-in makes the named copy; a dial on that copy, Save as new.
        "quickSave.copy" to Effect(prime = { it.setCupValue(coffee.crema.core.CupField.Dose, 19.5); VmHarness.settleCup(it) }) { s -> s.profiles.count { it.name == "Blooming 2" } == 1 },
        "quickSave.asNew" to Effect(prime = { it.setCupValue(coffee.crema.core.CupField.Dose, 20.5); VmHarness.settleCup(it) }) { s -> s.profiles.count { it.name == "Blooming 2" } == 2 },
    )

    /** Every tap on the hub's recipe run (#860). */
    private val recipeTaps = RELAYED_VERB_SAMPLES.map { it.fixture }.filter { it.startsWith("recipeStep.") || it.startsWith("setSteamStep.") || it.startsWith("setBrewDose.") || it == "endRecipe" }

    /** Fixtures the primary refuses in this setup, with the reason's text.
     *  `bean-1` is a bean from the secondary's own library, which this
     *  primary doesn't have. */
    private val refusals = mapOf(
        "setActiveBean" to "That bean isn\u2019t on",
        // Nothing dialled yet: the primary has nothing to save.
        "quickSave" to "Nothing to save",
        "quickSave.profile" to "Nothing to save",
        // No recipe armed; BrewDoseVmTest saves a built-in's copy (#1215).
        "quickSave.recipe" to "Nothing to save",
        // This hub is on the facade, which runs no recipes; one that does is
        // HubRecipePickTest's (#859).
        "setActiveRecipe" to "can\u2019t take a recipe from a remote",
        // No scale here; with one, RemoteVesselsTest picks (#677).
        "pickContainer" to "scale isn\u2019t connected",
        "pickContainer.dose" to "scale isn\u2019t connected",
        "pickContainer.none" to "scale isn\u2019t connected",
    ) + recipeTaps.associateWith { "can\u2019t take a recipe from a remote" }

    /** What a refused fixture must leave as it was. */
    private val unchanged = mapOf<String, (MainUiState) -> Any?>("setActiveBean" to { it.activeBeanId }, "setActiveRecipe" to { it.activeRecipeId }) +
        recipeTaps.associateWith { { s: MainUiState -> s.recipeRun } }

    @Before
    fun pairWithThePrimary() {
        VmHarness.persistRole("primary")
        vm = VmHarness.build(store)
        VmHarness.idle()
        // What a test sets must not be overwritten by the startup load: the
        // library's load writes the active bean as well as the prefs' values.
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.appStart(vm)
        // An idle DE1 on this primary: the core refuses a start with no
        // machine state (F16).
        val bridge = MainViewModel::class.java.declaredFields
            .single { it.type == coffee.crema.core.CremaBridge::class.java }
            .apply { isAccessible = true }.get(vm) as coffee.crema.core.CremaBridge
        bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        val hub: RelayHub = assertNotNull(VmHarness.proxyController(vm).relayHub, "the primary built its relay")
        val (clientEnd, serverEnd) = CodecFrameLink.pair(scope)
        client = clientEnd
        scope.launch { hub.serve(serverEnd, TEST_PEER) }
        scope.launch { client.incoming().collect { replies += it } }

        // Relay v4: the core admitted a remote paired with control before
        // RelayHub.serve sees it, so the hub's Welcome comes first.
        VmHarness.idleUntil("the Welcome") { replies.any { it is Frame.Welcome } }
        // The Welcome first; the hub may push its config right after.
        val welcome = assertIs<Frame.Welcome>(replies.first(), "$replies")
        assertEquals("control", welcome.scope)
    }

    @After
    fun tearDown() {
        scope.cancel()
        VmHarness.end(store)
    }

    /** Send [text] as the secondary and return the primary's one reply. */
    /** [text] with a start's tapped time made now on this hub's clock (X61):
     *  a fixture's own would be long past. */
    private fun tappedNow(text: String): String {
        val control = FrameCodec.decode(text) as? Frame.Control ?: return text
        if (withSampleTap(control.method, control.args).second == null) return text
        val now = android.os.SystemClock.elapsedRealtime().toString()
        val args = if (control.method == "startShot") now else "${control.args.substringBefore(',')},$now"
        return FrameCodec.encode(control.copy(args = args))
    }

    private fun relay(fixture: String): Frame {
        val text = tappedNow(fixture)
        val before = replies.size
        scope.launch { client.sendRaw(text) }
        // The reply can wait on work off the main looper (the core lane, a
        // store): one idle() may return before it (main CI after #381).
        VmHarness.idleUntil("the reply to $text") { replies.drop(before).any { it is Frame.ControlOk || it is Frame.ControlErr } }
        VmHarness.idle()
        val reply = replies.drop(before).filter { it is Frame.ControlOk || it is Frame.ControlErr }
        assertEquals(1, reply.size, "one reply to $text, got ${replies.drop(before)}")
        return reply.single()
    }

    @Test
    fun `the primary runs every golden control`() {
        assertTrue(vm.ui.value.profiles.any { it.id == SAMPLE_PROFILE_ID }, "the sample profile is a built-in")
        for (sample in RELAYED_VERB_SAMPLES) {
            val effect = effects[sample.fixture]
            effect?.let {
                it.prime(vm)
                VmHarness.idleUntil("${sample.fixture}: the prime") { !it.applied(vm.ui.value) }
                assertFalse(it.applied(vm.ui.value), "${sample.fixture}: prime the state away from the sample first")
            }
            val kept = unchanged[sample.fixture]?.invoke(vm.ui.value)
            val reply = relay(Golden.require("control/${sample.fixture}.json"))
            val refusal = refusals[sample.fixture]
            if (refusal == null) {
                assertEquals(Frame.ControlOk(1), reply, "${sample.fixture} was not accepted")
            } else {
                val err = assertIs<Frame.ControlErr>(reply, "${sample.fixture} should be refused here")
                assertTrue(refusal in err.reason, "${sample.fixture}: ${err.reason}")
                unchanged[sample.fixture]?.let { assertEquals(kept, it(vm.ui.value), "${sample.fixture} changed the primary") }
            }
            if (effect != null) {
                VmHarness.idleUntil("${sample.fixture} reaching the primary's state") { effect.applied(vm.ui.value) }
                assertTrue(effect.applied(vm.ui.value), "${sample.fixture} did not reach the primary's state")
            }
        }
    }

    /** 05 F4: a start the primary refuses goes back to the secondary with the
     *  primary's reason, and nobody is told the secondary started a shot. */
    @Test
    fun `a start the primary refuses is refused to the sender and not announced`() {
        vm.setStopOnWeight(true)
        vm.setRequireScale(true)
        vm.setCupValue(coffee.crema.core.CupField.Yield, 36.0) // a weight target, and no scale here
        VmHarness.settleCup(vm)
        val err = assertIs<Frame.ControlErr>(relay(Golden.require("control/startShot.json")))
        assertTrue("Require scale to start" in err.reason, err.reason)
        assertTrue(vm.ui.value.userMessages.none { "started a shot" in it }, "${vm.ui.value.userMessages}")
    }

    /** G3b, owner decision 5: while the hub's grinder collar sets the grind,
     *  a remote's grind dial is refused with the hub's words, and the hub's
     *  grind stays the collar's. */
    @Test
    fun `a remote's grind dial is refused while the hub follows its grinder`() {
        vm.addGrinder(SAMPLE_GRINDER_NAME)
        vm.setActiveGrinder(SAMPLE_GRINDER_ID)
        vm.setQcGrindText("480")
        VmHarness.idle()
        VmHarness.applyCoreOutput(
            vm,
            """{"events":[{"type":"GrinderFollowChanged","content":{"follow":{"status":"Following","grinder_id":"$SAMPLE_GRINDER_ID","grind":"480"}}}],"commands":[]}""",
        )
        VmHarness.idleUntil("following") { vm.ui.value.grinderFollow.status == coffee.crema.core.FollowStatus.Following }
        val err = assertIs<Frame.ControlErr>(relay(Golden.require("control/setQcGrind.json")))
        assertTrue(err.reason.startsWith("The grind follows $SAMPLE_GRINDER_NAME on "), err.reason)
        assertEquals("480", vm.ui.value.qcGrind)
        // Waiting (the collar not steady yet): refused too (review #558).
        VmHarness.applyCoreOutput(
            vm,
            """{"events":[{"type":"GrinderFollowChanged","content":{"follow":{"status":"Waiting","grinder_id":"$SAMPLE_GRINDER_ID"}}}],"commands":[]}""",
        )
        VmHarness.idleUntil("waiting") { vm.ui.value.grinderFollow.status == coffee.crema.core.FollowStatus.Waiting }
        val waiting = assertIs<Frame.ControlErr>(relay(Golden.require("control/setQcGrind.json")))
        assertEquals(err.reason, waiting.reason)
        assertEquals("480", vm.ui.value.qcGrind)
        assertEquals(false, vm.ui.value.gate(coffee.crema.settings.Setting.QC_GRIND).editable, "the hub's own dial is locked too")
        // Paused: the dial is the remote's to set again.
        VmHarness.applyCoreOutput(
            vm,
            """{"events":[{"type":"GrinderFollowChanged","content":{"follow":{"status":"Paused","grinder_id":"$SAMPLE_GRINDER_ID","grind":"480"}}}],"commands":[]}""",
        )
        VmHarness.idleUntil("paused") { vm.ui.value.grinderFollow.status == coffee.crema.core.FollowStatus.Paused }
        assertIs<Frame.ControlOk>(relay(Golden.require("control/setQcGrind.json")))
        assertEquals("14.5", vm.ui.value.qcGrind)
    }

    /** 05 F1: a profile from the secondary's own library is refused with a
     *  reason, and the primary keeps its selection. */
    @Test
    fun `a profile this primary lacks is refused and its selection kept`() {
        val before = vm.ui.value.activeProfileId
        val err = assertIs<Frame.ControlErr>(relay(FrameCodec.encode(Frame.Control(1, "setActiveProfile", "custom-on-the-phone"))))
        assertTrue("That profile isn\u2019t on" in err.reason, err.reason)
        assertEquals(before, vm.ui.value.activeProfileId)

        val accepted = relay(FrameCodec.encode(Frame.Control(2, "setActiveProfile", SAMPLE_PROFILE_ID)))
        assertEquals(Frame.ControlOk(2), accepted)
    }

    /** Brew modes §4: while this primary's shot starts or runs, a peer's
     *  profile pick is refused with the lock's note and changes nothing. */
    @Test
    fun `a profile pick during the primary's shot is refused with the lock's note`() {
        val before = vm.ui.value.activeProfileId
        assertEquals(Frame.ControlOk(1), relay(Golden.require("control/startShot.json")))
        VmHarness.idleUntil("the start pending") { vm.ui.value.shotStarting || vm.ui.value.shotInProgress }
        val err = assertIs<Frame.ControlErr>(relay(FrameCodec.encode(Frame.Control(2, "setActiveProfile", SAMPLE_PROFILE_ID))))
        assertEquals("Finish the current shot first", err.reason)
        assertEquals(before, vm.ui.value.activeProfileId)
    }

    /** AC-41: a `handoff` control is refused as unknown. The hub stays the
     *  hub, nothing runs or is announced, and the same session serves the
     *  next control. */
    @Test
    fun `a handoff is refused as unknown and the session is kept`() {
        val messages = vm.ui.value.userMessages
        val err = assertIs<Frame.ControlErr>(relay(FrameCodec.encode(Frame.Control(1, "handoff", ""))))
        assertEquals("unknown relayed control: handoff", err.reason)
        VmHarness.advance(1_000)
        assertEquals("primary", VmHarness.proxyController(vm).state.value.role, "the hub didn't step down")
        assertEquals(messages, vm.ui.value.userMessages, "nothing announced")
        assertEquals(Frame.ControlOk(1), relay(Golden.require("control/tareScale.json")), "the session still serves")
    }

    /** AC-F6.7: a remote's brew dial reaches the hub as the typed
     *  `AdjustCup`, the hub applies the core's rule to it (clamped into the
     *  active profile's range, from that profile's own brew temp), and the
     *  relay refuses anything above the core's 100 °C. */
    @Test
    fun `f6_7 a relayed brew dial gets the core's clamp on the hub`() {
        // A built-in whose hottest step leaves the dial short of 100 °C.
        val profile = vm.ui.value.profiles.first { p ->
            vm.setActiveProfile(p.id)
            VmHarness.idle()
            vm.brewDial()?.let { it.max < 99.0 } == true
        }
        val dial = assertNotNull(vm.brewDial(), profile.name)
        val ok = relay(FrameCodec.encode(Frame.Control(1, "adjustCup", """{"brewTemp":99.5}""")))
        assertEquals(Frame.ControlOk(1), ok)
        // The hub's core clamps it into this cup (#662).
        VmHarness.settleCup(vm)
        assertEquals(dial.max.toFloat(), vm.ui.value.resolvedCup?.brewTemp?.value, "clamped to ${profile.name}'s range")
        // Back at the profile's own brew temp (and its dose / yield): no change.
        val back = relay(FrameCodec.encode(Frame.Control(2, "adjustCup", """{"dose":${profile.dose},"yield":${profile.yieldOut},"brewTemp":${dial.anchor}}""")))
        assertEquals(Frame.ControlOk(2), back)
        VmHarness.settleCup(vm)
        assertEquals(false, vm.ui.value.hasCupChanges())
        // Above the core's bound: refused by the relay, nothing changes.
        val err = assertIs<Frame.ControlErr>(relay(FrameCodec.encode(Frame.Control(3, "adjustCup", """{"brewTemp":100.5}"""))))
        assertTrue("out of range" in err.reason, err.reason)
        VmHarness.settleCup(vm)
        assertEquals(false, vm.ui.value.hasCupChanges())
    }

    /** #950: a profile pick reaches the core before a relayed cup edit that
     *  follows it, however far behind the core lane runs. A pick's push was
     *  cancelled by the edit's own push and queued again behind the edit,
     *  which then landed on the profile before and was ended by the pick. */
    @Test
    fun `a relayed cup edit after a pick lands on the picked profile with the lane behind`() {
        VmHarness.settleCup(vm)
        // Hold the lane: the picks' pushes and the edit queue behind this.
        val gate = java.util.concurrent.CountDownLatch(1)
        scope.launch(VmHarness.coreLane(vm).dispatcher) { gate.await() }
        try {
            val profile = vm.ui.value.profiles.first { p ->
                vm.setActiveProfile(p.id)
                VmHarness.idle()
                vm.brewDial()?.let { it.max < 99.0 } == true
            }
            val dial = assertNotNull(vm.brewDial(), profile.name)
            assertEquals(Frame.ControlOk(1), relay(FrameCodec.encode(Frame.Control(1, "adjustCup", """{"brewTemp":99.5}"""))))
            gate.countDown()
            VmHarness.settleCup(vm)
            assertEquals(dial.max.toFloat(), vm.ui.value.resolvedCup?.brewTemp?.value, "clamped to ${profile.name}'s range, not its ${dial.anchor}")
        } finally {
            gate.countDown()
        }
    }

    /** The hub's read-only Remotes list shows the paired remote, with its scope. */
    @Test
    fun `the paired remote is listed under Remotes connected`() {
        VmHarness.idle()
        assertEquals(listOf(RemoteClient("phone-1", "Phone", canControl = true)), vm.ui.value.multiDevice.remotes)
    }

    /** AC-43 (relay v4 R4), the hub half: a relayed steam, hot-water or
     *  flush value is refused as unknown and changes nothing on the hub. */
    @Test
    fun `read-only QC verbs are refused and change nothing`() {
        vm.setQcSteamTemp(140f)
        vm.setQcFlushTime(5f)
        VmHarness.idle()
        val steam = assertIs<Frame.ControlErr>(relay(FrameCodec.encode(Frame.Control(1, "setQcSteamTemp", "148.0"))))
        assertEquals("unknown relayed control: setQcSteamTemp", steam.reason)
        val flush = assertIs<Frame.ControlErr>(relay(FrameCodec.encode(Frame.Control(1, "setQcFlushTime", "0.0"))))
        assertEquals("unknown relayed control: setQcFlushTime", flush.reason)
        VmHarness.idle()
        assertEquals(140f, vm.ui.value.qcSteamTempC, "unchanged")
        assertEquals(5f, vm.ui.value.qcFlushTimeS, "unchanged")
    }

    /** An accepted start is announced to this primary's user. */
    @Test
    fun `an accepted start is announced`() {
        vm.setRequireScale(false)
        VmHarness.idle()
        assertEquals(Frame.ControlOk(1), relay(Golden.require("control/startShot.json")))
        assertTrue(vm.ui.value.userMessages.any { it == "Phone started a shot" }, "${vm.ui.value.userMessages}")
    }

    /** AC-HW26, as relay v4 left it: no remote can send `setQcHotWaterVolume`
     *  to a hub any more (AC-43), so the old verb is refused and the hub's dose
     *  kept; the bare volume edit, run here, switches to volume mode, pushes
     *  and logs. */
    @Test
    fun `hot-water volume verb switches to volume mode`() {
        val ratio = HotWaterUi.defaults
        vm.setHotWaterDose(ratio)
        VmHarness.idle()
        val err = assertIs<Frame.ControlErr>(relay(FrameCodec.encode(Frame.Control(1, "setQcHotWaterVolume", "200.0"))))
        assertEquals("unknown relayed control: setQcHotWaterVolume", err.reason)
        VmHarness.idle()
        assertEquals(ratio, vm.ui.value.hotWaterDose(), "the relayed verb changed nothing")

        vm.setQcHotWaterVolume(200f)
        VmHarness.idle()
        assertEquals(ratio.copy(mode = HotWaterMode.Volume, volumeMl = 200f), vm.ui.value.hotWaterDose())
        // The push is the core's call in its turn on the lane (#1256).
        VmHarness.drainCoreLane(vm)
        val target = coreJson.decodeFromString(HotWaterTarget.serializer(), VmHarness.bridge(vm).hotWaterTargetJson())
        assertEquals(HotWaterMode.Volume to 200f, target.mode to target.volumeMl, "pushed")
        assertTrue(VmHarness.log(vm).any { it.contains("Hot-water volume 200 ml: switched to volume mode") }, "logged")
    }
}
