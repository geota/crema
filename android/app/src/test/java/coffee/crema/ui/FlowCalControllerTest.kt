package coffee.crema.ui

import coffee.crema.core.FlowCalHistoryEntry
import coffee.crema.core.FlowCalMachine
import coffee.crema.core.FlowCalMode
import coffee.crema.core.FlowCalProfileView
import coffee.crema.core.FlowCalSlot
import coffee.crema.core.FlowCalSource
import coffee.crema.core.FlowCalCopy
import coffee.crema.core.FlowCalProfileCopy
import coffee.crema.core.FlowCalStatus
import coffee.crema.core.FlowCalTone
import coffee.crema.core.FlowCalView
import coffee.crema.core.RetentionFit
import coffee.crema.core.RetentionView
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The flow-calibration controller (#674): it refreshes the core's view, saves
 * the ledger on each change, asks before turning on or relearning, offers
 * Undo, and does nothing on a remote. The web's `store.svelte.vitest.ts`
 * checks the same.
 */
class FlowCalControllerTest {
    private val outEmpty = """{"events":[],"commands":[]}"""

    private fun view(
        remote: Boolean = false,
        switchOn: Boolean = true,
        applying: UInt? = null,
        history: List<FlowCalHistoryEntry> = emptyList(),
        autoToast: String? = null,
    ) = FlowCalView(
        machine = FlowCalMachine.Ready, remote = remote, switchOn = switchOn, managed = true, machineDefault = 1000u,
        machineHistory = emptyList(), cap = 2000u, fixedMin = 500u, fixedMax = 2000u, defaultMin = 350u,
        readBack = 1000u, applying = applying, inShot = false, activeProfileId = "a",
        profiles = listOf(
            FlowCalProfileView(
                profileId = "a", mode = FlowCalMode.Auto, value = 1000u, status = FlowCalStatus.Settled, pendingShots = 0u,
                unusuallyHigh = false, aboveCap = false, history = history,
                copy = FlowCalProfileCopy(
                    row = "Auto \u00b7 settled", tone = FlowCalTone.Green, dot = "\u25cf", history = emptyList(),
                    relearnTitle = "Relearn {name:a}?", relearnBody = "Its learned \u00d71.00 is set aside.",
                    fixedToast = "{name:a} fixed at \u00d71.40", relearnToast = "{name:a} will relearn from \u00d71.00",
                    autoToast = autoToast,
                ),
            ),
        ),
        copy = FlowCalCopy(
            machineLine = "", leftChoice = "Auto",
            turnOnBody = "Crema will adjust\u2026\n\nReady now:\n{name:a}  \u00d71.00 \u2192 \u00d71.12",
            switchOffToast = "Auto flow calibration off. Profiles without a fixed value use \u00d71.00.",
            busyNote = "Undo will apply when the machine is idle.", inShotNote = "Can't change during a shot.",
            footnote = "Belongs to this DE1. Not part of the profile.",
        ),
    )

    private fun retention(
        useDefaults: Boolean = false,
        enabled: Boolean = true,
        machine: FlowCalMachine = FlowCalMachine.Ready,
    ) = RetentionView(
        machine = machine, useDefaults = useDefaults,
        fit = RetentionFit(baseG = 9.1f, shots = 12u, maeFit = 0.4f, maeDefault = 1.1f, adopted = !useDefaults),
        baseInUseG = if (useDefaults) 6f else 9.1f,
        row = if (useDefaults) "Using standard values: the puck and group hold 0.95 g per g of dose + 6 g."
        else "Learned from 12 weighed shots: the puck and group hold 0.95 g per g of dose + 9.1 g.",
        button = if (useDefaults) "Learn again" else "Use defaults",
        buttonEnabled = enabled,
        useDefaultsToast = "The weight estimate uses standard values again.",
    )

    private class FakeCore(
        var views: List<FlowCalView>,
        var retentions: List<RetentionView> = emptyList(),
    ) : FlowCalController.Core {
        val calls = mutableListOf<String>()
        private var i = 0
        private var r = 0
        private fun out(name: String): String { calls += name; return """{"events":[],"commands":[]}""" }
        override fun flowCalViewJson(): String = coreJson.encodeToString(FlowCalView.serializer(), views[minOf(i++, views.size - 1)])
        override fun flowCalSetSwitch(on: Boolean, nowMs: ULong) = out("switch:$on")
        override fun flowCalSetFixed(profileId: String, multiplier: Float?, nowMs: ULong) = out("fixed:$profileId:$multiplier")
        override fun flowCalSetMachineDefault(multiplier: Float, nowMs: ULong) = out("default:$multiplier")
        override fun flowCalRelearn(profileId: String, nowMs: ULong) = out("relearn:$profileId")
        override fun flowCalUndo(profileId: String?, nowMs: ULong) = out("undo:$profileId")
        override fun flowCalResolveAttention(keep: Boolean, nowMs: ULong) = out("resolve:$keep")
        override fun flowCalDismissSuggestion(profileId: String) = out("dismiss:$profileId")
        override fun flowCalTryAgain() = out("tryAgain")
        override fun flowCalShotLineJson(shotId: String, profileId: String?) =
            if (shotId == "s1") """{"suffix":" auto \u00b7 5th of 5. Set {name:a} to \u00d71.12"}""" else """{"suffix":""}"""
        override fun retentionViewJson(): String =
            if (retentions.isEmpty()) error("no view")
            else coreJson.encodeToString(RetentionView.serializer(), retentions[minOf(r++, retentions.size - 1)])
        override fun retentionUseDefaults() = out("useDefaults")
        override fun retentionLearnAgain() = out("learnAgain")
        override fun retentionShotSuffix(estimateModelShots: UInt?) =
            estimateModelShots?.let { " \u00b7 learned from $it weighed shots" } ?: ""
    }

    private val delivered = mutableListOf<String>()
    private val notices = mutableListOf<String>()
    private var saves = 0

    private fun controller(core: FakeCore, scale: Boolean = true) = FlowCalController(
        core = core,
        deliver = { delivered += it },
        nameOf = { if (it == "a") "D-Flow / Q" else it },
        persist = { saves++ },
        notify = { notices += it },
        scaleConnected = { scale },
        log = {},
        nowMs = { 1_700_000_000_000 },
    )

    @Test
    fun refreshesAndSavesOnAChange() {
        val c = controller(FakeCore(listOf(view(), view(applying = 1400u))))
        c.refresh()
        assertNull(c.ui.value.view?.applying)
        c.onChanged()
        assertEquals(1400u, c.ui.value.view?.applying)
        assertEquals(1, saves)
    }

    @Test
    fun turningOnAsksFirstWithTheCoresBody() {
        val core = FakeCore(listOf(view(switchOn = false)))
        val c = controller(core, scale = false)
        c.refresh()
        c.setSwitch(true)
        val confirm = assertIs<FlowCalController.Confirm.TurnOn>(c.ui.value.confirm)
        assertTrue(confirm.body.contains("D-Flow / Q  \u00d71.00 \u2192 \u00d71.12"))
        assertTrue(core.calls.isEmpty(), "nothing before the confirm")
        c.confirm()
        assertEquals(listOf("switch:true"), core.calls)
        assertEquals(listOf(outEmpty), delivered)
        c.setSwitch(false)
        assertEquals("Auto flow calibration off. Profiles without a fixed value use \u00d71.00.", notices.last())
    }

    @Test
    fun aFixedValueOffersUndoAndSaysWhenItWaits() {
        val core = FakeCore(listOf(view(applying = 1400u)))
        val c = controller(core)
        c.refresh()
        c.setFixed("a", 1.4f)
        val offer = c.ui.value.undo!!
        assertEquals("D-Flow / Q fixed at ×1.40 Undo will apply when the machine is idle.", offer.message)
        assertEquals("a", offer.profileId)
        c.undo(offer.profileId)
        assertEquals(listOf("fixed:a:1.4", "undo:a"), core.calls)
        c.consumeUndo(offer.seq)
        assertNull(c.ui.value.undo)
    }

    @Test
    fun relearnAsksFirst() {
        val core = FakeCore(listOf(view()))
        val c = controller(core)
        c.refresh()
        c.relearn("a")
        assertEquals("Relearn D-Flow / Q?", assertIs<FlowCalController.Confirm.Relearn>(c.ui.value.confirm).title)
        c.dismissConfirm()
        assertTrue(core.calls.isEmpty())
        c.relearn("a")
        c.confirm()
        assertEquals(listOf("relearn:a"), core.calls)
        assertEquals("D-Flow / Q will relearn from \u00d71.00", c.ui.value.undo!!.message)
    }

    @Test
    fun anAutoChangeIsAnnouncedOnceWithUndo() {
        val learned = view(
            history = listOf(FlowCalHistoryEntry(1L, FlowCalSlot.Auto, 1000u, 1120u, FlowCalSource.Auto, 5u)),
            autoToast = "{name:a} flow calibration \u00d71.00 \u2192 \u00d71.12",
        )
        val c = controller(FakeCore(listOf(view(), learned, learned)))
        c.refresh()
        c.onChanged()
        val first = c.ui.value.undo!!
        assertEquals("D-Flow / Q flow calibration ×1.00 → ×1.12", first.message)
        c.onChanged()
        assertEquals(first, c.ui.value.undo, "not again")
    }

    @Test
    fun aRemoteDoesNothing() {
        val core = FakeCore(listOf(view(remote = true)))
        val c = controller(core)
        c.refresh()
        c.setFixed("a", 1.4f)
        c.setSwitch(true)
        c.relearn("a")
        c.tryAgain()
        c.resolveAttention(true)
        assertTrue(core.calls.isEmpty())
        assertNull(c.ui.value.confirm)
    }

    @Test
    fun sheetChoicesAndTheShotNote() {
        val core = FakeCore(listOf(view()))
        val c = controller(core)
        c.refresh()
        c.open("a")
        assertEquals("a", c.ui.value.sheet)
        c.close()
        assertNull(c.ui.value.sheet)
        c.tryAgain()
        c.resolveAttention(false)
        c.dismissSuggestion("a")
        c.setMachineDefault(1.2f)
        assertEquals(listOf("tryAgain", "resolve:false", "dismiss:a", "default:1.2"), core.calls)
        assertEquals(" auto \u00b7 5th of 5. Set D-Flow / Q to \u00d71.12", c.shotLine("s1", "a"))
        assertEquals("", c.shotLine("nope", null))
    }

    // ---- The weight estimate's model row (#675) ------------------------------

    @Test
    fun readsTheWeightEstimateRowWithTheView() {
        val c = controller(FakeCore(listOf(view()), listOf(retention())))
        c.refresh()
        assertEquals("Use defaults", c.ui.value.retention?.button)
        assertTrue(c.ui.value.retention!!.row.startsWith("Learned from 12 weighed shots"))
    }

    @Test
    fun useDefaultsOffersAnUndoThatLearnsAgain() {
        val core = FakeCore(listOf(view()), listOf(retention(), retention(useDefaults = true)))
        val c = controller(core)
        c.refresh()
        c.useRetentionDefaults()
        val offer = c.ui.value.undo!!
        assertEquals("The weight estimate uses standard values again.", offer.message)
        assertTrue(offer.learnAgain)
        assertEquals("Learn again", c.ui.value.retention?.button)
        c.learnRetentionAgain()
        assertEquals(listOf("useDefaults", "learnAgain"), core.calls)
    }

    @Test
    fun learnAgainOffersNoUndo() {
        val core = FakeCore(listOf(view()), listOf(retention(useDefaults = true)))
        val c = controller(core)
        c.refresh()
        c.learnRetentionAgain()
        assertEquals(listOf("learnAgain"), core.calls)
        assertNull(c.ui.value.undo)
    }

    @Test
    fun aLockedRowDoesNothing() {
        val core = FakeCore(
            listOf(view(remote = true)),
            listOf(retention(enabled = false, machine = FlowCalMachine.Remote)),
        )
        val c = controller(core)
        c.refresh()
        c.useRetentionDefaults()
        c.learnRetentionAgain()
        assertTrue(core.calls.isEmpty())
        // And with no view yet, nothing either.
        val none = FakeCore(listOf(view()))
        controller(none).useRetentionDefaults()
        assertTrue(none.calls.isEmpty())
    }

    @Test
    fun theEstimateSuffixComesFromTheCore() {
        val c = controller(FakeCore(listOf(view())))
        assertEquals(" \u00b7 learned from 12 weighed shots", c.estimateSuffix(12))
        assertEquals("", c.estimateSuffix(null))
        assertEquals("", c.estimateSuffix(0))
    }
}
