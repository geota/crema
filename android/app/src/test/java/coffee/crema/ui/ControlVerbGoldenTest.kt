package coffee.crema.ui

import coffee.crema.ble.proxy.Frame
import coffee.crema.ble.proxy.FrameCodec
import coffee.crema.ble.proxy.Golden
import coffee.crema.machine.MachineCommand
import coffee.crema.machine.MachineCommandCodec
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs

/**
 * Golden `control` frames for every relayed verb (`proxy-golden/v4/control/`):
 * the method name and argument encoding a secondary sends and a primary
 * accepts today. A typed-command seam must keep these bytes, or secondaries
 * already in the field stop working against an updated primary.
 *
 * The verb list comes from [MachineCommandCodec.METHODS], what a primary
 * accepts: a method added there without a sample here fails
 * [every relayed verb has a golden sample]. The sender side (that the VM
 * produces these bytes) is [RelayedVerbSecondaryWireTest]; the dispatcher
 * side (that the primary's VM runs them) is [RelayedVerbPrimaryDispatchTest].
 */
class ControlVerbGoldenTest {

    @Test
    fun `every relayed verb has a golden sample`() {
        assertEquals(
            MachineCommandCodec.METHODS,
            RELAYED_VERB_SAMPLES.map { it.method }.toSet(),
            "methods in MachineCommandCodec.METHODS without a sample in RELAYED_VERB_SAMPLES (or samples for no method)",
        )
    }

    /**
     * The senders: every sample a secondary sends decodes to a command that
     * encodes back to exactly its wire form, and every relayable command has
     * such a sample. A Wake is sent only while the machine sleeps: its own
     * test in [RelayedVerbSecondaryWireTest].
     */
    @Test
    fun `every relayable command has a sample that round-trips`() {
        val decoded = RELAYED_VERB_SAMPLES.filter { it.send != null }.map { s ->
            val valid = assertIs<MachineCommandCodec.Decoded.Valid>(MachineCommandCodec.decode(s.method, s.args), s.fixture)
            val cmd = valid.command
            assertEquals(MachineCommandCodec.Wire(s.method, s.args), MachineCommandCodec.encode(cmd, valid.tappedMs ?: 0u), "${s.fixture} re-encodes")
            cmd::class
        }.toSet()
        val relayable = MachineCommand.Relayable::class.leaves()
        // SetQc: no Quick Controls machine setting has a wire form (relay v4
        // R4); Brew's grind is SetGrind, as text (#488 round 2).
        // SetActiveRecipe: RemoteRecipesTest sends it from the picker (#859).
        // RecipeStep, EndRecipe: no screen sends one yet (#860).
        // SetBrewDose: RemoteRecipesTest sends it from the hub's run (#1215).
        // SetShotStep: RemoteRecipesTest sends it from the recipe's card (#1494).
        // SetSteamStep: RemoteSteamMilkTest sends it from the Steam card (#1207).
        val elsewhere = setOf(MachineCommand.Wake::class, MachineCommand.SetQc::class, MachineCommand.SetActiveRecipe::class, MachineCommand.RecipeStep::class, MachineCommand.EndRecipe::class, MachineCommand.SetSteamStep::class, MachineCommand.SetBrewDose::class, MachineCommand.SetShotStep::class)
        assertEquals(relayable - elsewhere, decoded, "relayable commands vs the samples a secondary sends")
    }

    @Test
    fun `every machine state the UI relays has a sample`() {
        // A start's tapped time follows its state (X61).
        val sampled = RELAYED_VERB_SAMPLES.filter { it.method == "machineState" }.map { it.args.substringBefore(',') }.toSet()
        assertEquals(MachineCommandCodec.RELAYABLE_STATES, sampled)
    }

    @Test
    fun `every sample encodes to its fixture`() {
        for (s in RELAYED_VERB_SAMPLES) {
            Golden.check("control/${s.fixture}.json", FrameCodec.encode(Frame.Control(1, s.method, s.args)))
        }
    }

    @Test
    fun `every fixture decodes to its sample`() {
        for (s in RELAYED_VERB_SAMPLES) {
            val text = Golden.require("control/${s.fixture}.json")
            assertEquals(Frame.Control(1, s.method, s.args), FrameCodec.decode(text), "control/${s.fixture}.json")
        }
    }

    @Test
    fun `the primary's allowlist accepts every sample`() {
        for (s in RELAYED_VERB_SAMPLES) {
            assertIs<MachineCommandCodec.Decoded.Valid>(MachineCommandCodec.decode(s.method, s.args), "${s.fixture}: ${s.method}(${s.args}) is refused")
        }
    }

    @Test
    fun `no fixture is left without a sample`() {
        assertEquals(emptySet(), Golden.list("control") - RELAYED_VERB_SAMPLES.map { it.fixture }.toSet())
    }

    /** `control/` holds exactly the live verbs' fixtures, and the retired
     *  take-over has none any more (relay v4 R2, AC-41). */
    @Test
    fun `control holds the 60 live fixtures and no retired ones`() {
        // 21: relay v4 R4 removed the seven read-only Quick Controls verbs' 8 fixtures;
        // 26: #488 added setActiveGrinder (2) and quickSave (3); 27: a text grind (setQcGrind.text).
        // 30: #663's adjustCup (grams, no pre-infusion, ratio, dose only) and resetCup (2).
        // 31: #667's tareDoseScale. 32: #859's setActiveRecipe. 40: #860's recipeStep (7) and endRecipe.
        // 39: X61 retired an older build's machineState ESPRESSO, which carries no tapped time.
        // 40: #1301 gave Wake its own verb.
        // 44: #1390's quickSave.profile; #1207's setSteamStep (3).
        // 47: #677's pickContainer (3).
        // 52: #1215's setBrewDose (4) and quickSave.recipe.
        // 60: #1494's setShotStep (7) and recipeStep.edit.
        assertEquals(60, Golden.list("control").size, "${Golden.list("control").sorted()}")
        assertEquals(emptySet(), Golden.list("control/retired"))
    }
}

/** The concrete commands under a sealed command type. */
internal fun kotlin.reflect.KClass<*>.leaves(): Set<kotlin.reflect.KClass<*>> =
    if (isSealed) sealedSubclasses.flatMap { it.leaves() }.toSet() else setOf(this)
