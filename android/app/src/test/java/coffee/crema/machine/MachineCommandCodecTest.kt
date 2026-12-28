package coffee.crema.machine

import coffee.crema.core.HotWaterDose
import coffee.crema.core.HotWaterMode
import coffee.crema.core.MachineRequest
import coffee.crema.core.RelayRecipeStepAction
import coffee.crema.ui.applyTo
import kotlin.reflect.KClass
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/** The wire codec: every command round-trips, and a primary accepts only the
 *  verbs, machine states and in-range finite arguments the Android UI sends. */
class MachineCommandCodecTest {

    /** One instance of every concrete command. A new command without a sample
     *  fails [every command has a sample]. */
    private val samples: List<MachineCommand> = listOf(
        MachineCommand.SetActiveProfile("builtin:classic"),
        MachineCommand.SetActiveBean("bean-1"),
        MachineCommand.SetActiveBean(null),
        MachineCommand.SetActiveGrinder("grinder:niche-zero", "Niche Zero"),
        MachineCommand.SetActiveGrinder(null, null),
        MachineCommand.SetGrind("14.5"),
        MachineCommand.SetGrind("2.1.3"),
        MachineCommand.SetGrind("4⅓"),
        MachineCommand.SetActiveRecipe("recipe:r"),
        MachineCommand.PickContainer(coffee.crema.core.ScaleRole.Cup, "container:a"),
        MachineCommand.PickContainer(coffee.crema.core.ScaleRole.Dose, null),
        MachineCommand.EndRecipe("run:r", "s_a", 42uL),
        MachineCommand.SetSteamStep("run:r", "s_a", null, 42uL),
        MachineCommand.SetBrewDose("run:r", "s_a", null, 42uL),
        MachineCommand.SetShotStep("run:r", "s_a", coffee.crema.core.RelayShotStepSet.Dose(205u), 42uL),
        MachineCommand.SetShotStep("run:r", "s_a", coffee.crema.core.RelayShotStepSet.Yield(null), 42uL),
        MachineCommand.SetShotStep("run:r", "s_a", coffee.crema.core.RelayShotStepSet.Ratio(225u), 42uL),
        MachineCommand.SetShotStep("run:r", "s_a", coffee.crema.core.RelayShotStepSet.KeepYield(false), 42uL),
        MachineCommand.SetBrewDose("run:r", "s_a", coffee.crema.core.RelayBrewDoseSet(205u, null), 42uL),
        MachineCommand.SetBrewDose("run:r", "s_a", coffee.crema.core.RelayBrewDoseSet(200u, true), 42uL),
        MachineCommand.SetBrewDose("run:r", "s_a", coffee.crema.core.RelayBrewDoseSet(200u, false), 42uL),
        MachineCommand.QuickSave(null, asNew = false),
        MachineCommand.QuickSave(null, asNew = false, toProfile = true),
        MachineCommand.QuickSave("Blooming 2", asNew = false),
        MachineCommand.QuickSave("V60 20 g", asNew = false, toProfile = false),
        MachineCommand.QuickSave("Blooming 2", asNew = true),
        MachineCommand.SetStopOnWeight(true),
        MachineCommand.SetAutoTare(false),
        MachineCommand.AdjustCup(coffee.crema.core.CupChanges(dose = 18f, yield = 36f, brewTemp = 93f, preinf = 8f)),
        MachineCommand.AdjustCup(coffee.crema.core.CupChanges(dose = 18f, yield = 36f, brewTemp = 93f)),
        MachineCommand.AdjustCup(coffee.crema.core.CupChanges(dose = 18.5f)),
        MachineCommand.AdjustCup(coffee.crema.core.CupChanges(ratio = 2.5f)),
        MachineCommand.ResetCup(),
        MachineCommand.ResetCup(coffee.crema.core.CupField.Yield),
        MachineCommand.SetHotWaterDose(HotWaterDose(HotWaterMode.Ratio, 30f, false, 150f, 3f)),
    ) + RelayRecipeStepAction.entries.map { MachineCommand.RecipeStep("run:r", "s_a", it, 42uL) } +
        QcField.entries.map { MachineCommand.SetQc(it, inRange(it)) } +
        MachineCommand::class.leaves().mapNotNull { it.objectInstance as MachineCommand? }

    private fun inRange(field: QcField): Float = when (field) {
        QcField.STEAM_TIME -> 30f
        QcField.STEAM_FLOW -> 1.2f
        QcField.STEAM_TEMP -> 148f
        QcField.HOT_WATER_TEMP -> 85f
        QcField.HOT_WATER_VOLUME -> 250f
        QcField.FLUSH_TIME -> 5f
        QcField.FLUSH_TEMP -> 92f
    }

    private fun ok(method: String, args: String = "") =
        assertIs<MachineCommandCodec.Decoded.Valid>(MachineCommandCodec.decode(method, args), "$method($args) should be accepted")

    private fun refused(method: String, args: String = "") =
        assertIs<MachineCommandCodec.Decoded.Invalid>(MachineCommandCodec.decode(method, args), "$method($args) should be refused")

    @Test
    fun `every command has a sample`() {
        assertEquals(MachineCommand::class.leaves(), samples.map { it::class }.toSet())
    }

    @Test
    fun `every relayable command round-trips through its wire form`() {
        for (cmd in samples.filterIsInstance<MachineCommand.Relayable>().filter { it.sentByRemotes() }) {
            val wire = assertNotNull(MachineCommandCodec.encode(cmd, 42u), "$cmd")
            val back = assertIs<MachineCommandCodec.Decoded.Valid>(MachineCommandCodec.decode(wire.method, wire.args), "$cmd")
            assertEquals(cmd, back.command, "$cmd via $wire")
            // X61: a start carries its tapped time; nothing else does.
            assertEquals(42uL.takeIf { MachineCommandCodec.tapped(cmd) }, back.tappedMs, "$cmd via $wire")
        }
    }

    @Test
    fun `local-only commands have no wire form`() {
        val localOnly = samples.filterIsInstance<MachineCommand.LocalOnly>()
        assertEquals(setOf(MachineCommand.RawEspresso::class, MachineCommand.SetHotWaterDose::class), localOnly.map { it::class }.toSet())
        assertTrue(localOnly.none { it is MachineCommand.Relayable })
    }

    @Test
    fun `machine states are distinct intents, and a start says when it was tapped`() {
        assertEquals(MachineCommand.Stop, ok("machineState", "IDLE").command)
        assertEquals(MachineCommand.Sleep, ok("machineState", "SLEEP").command)
        assertEquals(MachineCommandCodec.Decoded.Valid(MachineCommand.StartSteam, 9u), ok("machineState", "STEAM,9"))
        assertEquals(MachineCommandCodec.Decoded.Valid(MachineCommand.StartShot, 7u), ok("startShot", "7"))
        assertEquals(MachineCommandCodec.Wire("machineState", "IDLE"), MachineCommandCodec.encode(MachineCommand.Stop))
        assertEquals(MachineCommandCodec.Wire("wake", ""), MachineCommandCodec.encode(MachineCommand.Wake))
        assertEquals(MachineCommand.Wake, ok("wake").command)
        assertEquals(MachineCommandCodec.Wire("startShot", "7"), MachineCommandCodec.encode(MachineCommand.StartShot, 7u))
        assertEquals(MachineCommandCodec.Wire("machineState", "HOT_WATER,0"), MachineCommandCodec.encode(MachineCommand.StartHotWater))
        // X61: an older build's start, with no time, and its raw Espresso are refused.
        refused("machineState", "ESPRESSO"); refused("machineState", "STEAM"); refused("startShot")
    }

    @Test
    fun `only the machine states the UI sends are relayable`() {
        val sent = listOf("SLEEP", "IDLE", "STEAM", "HOT_WATER", "FLUSH", "STEAM_RINSE", "DESCALE", "CLEAN")
        sent.forEach { ok("machineState", if (it == "STEAM" || it == "HOT_WATER") "$it,1" else it) }
        assertEquals(sent.toSet(), MachineCommandCodec.RELAYABLE_STATES)
        MachineRequest.entries.map { it.name }.filterNot { it in sent }.forEach { refused("machineState", it) }
        refused("machineState", "")
        refused("machineState", "espresso")
    }

    @Test
    fun `the relayed grind is text, and a number must be finite and in range`() {
        // #488 round 2: a text grind travels as it is, end to end.
        for (text in listOf("14.5", "15", "0", "2.1.3", "4⅓", "1 turn + 3", "14,5")) {
            assertEquals(MachineCommand.SetGrind(text), ok("setQcGrind", text).command, text)
        }
        for (bad in listOf("-1", "-0.5", "20000", "", "  ", "a\nb", "x".repeat(65))) refused("setQcGrind", bad)
    }

    /** REVIEW-526 probe: a relayed grind is stored as checked (trimmed), no longer than 32, with no control or format characters. */
    @Test
    fun `a relayed grind padded or carrying control characters is refused or stored trimmed`() {
        refused("setQcGrind", "12" + " ".repeat(60_000) + "\u0001")
        refused("setQcGrind", "\n\u001F12\t\r")
        refused("setQcGrind", "12\u202Eevil")
        // Every bidi control (all Unicode format characters): embeddings and overrides, isolates, marks.
        val bidi = (0x202A..0x202E) + (0x2066..0x2069) + listOf(0x200E, 0x200F)
        for (c in bidi) refused("setQcGrind", "12${c.toChar()}3")
        refused("setQcGrind", "x".repeat(33))
        ok("setQcGrind", "x".repeat(32))
        val padded = ok("setQcGrind", "12" + " ".repeat(60_000)).command as MachineCommand.SetGrind
        assertEquals("12", padded.applyTo(coffee.crema.ui.MainUiState()).qcGrind, "stored trimmed")
    }

    /** REVIEW-513 follow-up 2: a number is what the core's grind_number reads, so an exponent is text, not a number to range-check. */
    @Test
    fun `the relayed grind reads numbers through the core, so an exponent is text`() {
        for (text in listOf("1e3", "1e9", "2E1", "NaN", "Infinity")) {
            assertEquals(MachineCommand.SetGrind(text), ok("setQcGrind", text).command, text)
        }
        // Thirds and a decimal comma are numbers, range-checked.
        assertEquals(null, MachineCommand.SetGrind("4 1/3").refusal())
        assertNotNull(MachineCommand.SetGrind("10000,5").refusal())
    }

    /** Follow-up 19: a grinder pick carries the record's name, and a bare id (no name) is refused. */
    @Test
    fun `a grinder pick carries its name`() {
        assertEquals(
            MachineCommandCodec.Wire("setActiveGrinder", "grinder:niche-zero\nNiche Zero"),
            MachineCommandCodec.encode(MachineCommand.SetActiveGrinder("grinder:niche-zero", "Niche Zero")),
        )
        assertEquals(MachineCommand.SetActiveGrinder("grinder:niche-zero", "Niche Zero"), ok("setActiveGrinder", "grinder:niche-zero\nNiche Zero").command)
        assertEquals(MachineCommand.SetActiveGrinder(null, null), ok("setActiveGrinder", "").command)
        refused("setActiveGrinder", "grinder:niche-zero")
        refused("setActiveGrinder", "grinder:niche-zero\n")
        refused("setActiveGrinder", "grinder:niche-zero\nNiche\nZero")
        refused("setActiveGrinder", "\nNiche Zero")
    }

    /** AC-43 (relay v4 R4): the steam, hot-water and flush values are machine
     *  settings a remote doesn't send. They have no wire form, and a hub
     *  refuses their old methods as unknown controls. */
    @Test
    fun `machine settings have no wire form and their methods are unknown`() {
        for (field in QcField.entries) {
            assertEquals(null, MachineCommandCodec.encode(MachineCommand.SetQc(field, inRange(field))), "$field")
        }
        val gone = listOf(
            "setQcSteamTime", "setQcSteamFlow", "setQcSteamTemp", "setQcHotWaterTemp",
            "setQcHotWaterVolume", "setQcFlushTime", "setQcFlushTemp",
        )
        for (method in gone) {
            assertEquals(MachineCommandCodec.Decoded.Invalid("unknown relayed control: $method"), MachineCommandCodec.decode(method, "30.0"))
            assertTrue(method !in MachineCommandCodec.METHODS, method)
        }
    }

    /** The hub's own Quick Controls edits still get the range checks. */
    @Test
    fun `machine-setting numbers stay range-checked for the hub's own edits`() {
        assertEquals(null, MachineCommand.SetQc(QcField.STEAM_TEMP, 0f).refusal()) // heater off
        assertEquals(null, MachineCommand.SetQc(QcField.STEAM_TEMP, 148f).refusal())
        assertNotNull(MachineCommand.SetQc(QcField.STEAM_TEMP, 120f).refusal()) // the band the firmware snaps to off
        assertNotNull(MachineCommand.SetQc(QcField.STEAM_TIME, 121f).refusal()) // over the 120 s cap (#847)
        assertNotNull(MachineCommand.SetQc(QcField.HOT_WATER_VOLUME, 501f).refusal())
        assertNotNull(MachineCommand.SetQc(QcField.FLUSH_TEMP, Float.NaN).refusal())
    }

    @Test
    fun `a cup change carries this cup's changes in range`() {
        ok("adjustCup", """{"dose":18.0,"yield":36.0,"brewTemp":93.0}""")
        ok("adjustCup", """{"ratio":2.5}""")
        ok("adjustCup", """{"dose":18.5}""")
        refused("adjustCup", "{}")
        refused("adjustCup", "18.0,36.0,93.0,8.0")
        refused("adjustCup", """{"yield":36,"ratio":2}""")
        refused("adjustCup", """{"preinf":-1}""")
        refused("adjustCup", """{"brewTemp":500}""")
        // No backward compatibility (#663): the old verb is unknown.
        refused("quickAdjustBrew", "18.0,36.0,93.0,8.0")
    }

    @Test
    fun `flags, ids and no-argument verbs`() {
        ok("setStopOnWeight", "true"); ok("setAutoTare", "false")
        refused("setStopOnWeight", "yes"); refused("setAutoTare", "")
        ok("setActiveProfile", "builtin:classic"); refused("setActiveProfile", "")
        refused("setActiveProfile", "x".repeat(200)); refused("setActiveProfile", "a\nb")
        assertEquals(MachineCommand.SetActiveBean(null), ok("setActiveBean", "").command)
        ok("setActiveBean", "bean-1"); refused("setActiveBean", "a\u0000b")
        ok("startShot", "0"); refused("startShot", "x")
        for (v in listOf("cancelMaintenance", "tareScale", "resetCup")) {
            ok(v); refused(v, "x")
        }
    }

    /** AC-41 (relay v4 R2): `handoff` has no retired entry any more; it is an
     *  unknown method like any other, with or without arguments. */
    @Test
    fun `handoff is an unknown method`() {
        val unknown = MachineCommandCodec.Decoded.Invalid("unknown relayed control: handoff")
        assertEquals(unknown, MachineCommandCodec.decode("handoff", ""))
        assertEquals(unknown, MachineCommandCodec.decode("handoff", "x"))
        assertTrue("handoff" !in MachineCommandCodec.METHODS)
    }

    @Test
    fun `unknown verbs are refused with a reason`() {
        val reason = refused("writeMmr", "0x803828").reason
        assertTrue("unknown relayed control" in reason, reason)
        refused("flashFirmware")
    }

    private fun KClass<*>.leaves(): Set<KClass<*>> =
        if (isSealed) sealedSubclasses.flatMap { it.leaves() }.toSet() else setOf(this)
}
