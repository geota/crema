package coffee.crema.ui

import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.StepKindName
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
import coffee.crema.core.WaterFollowKind
import coffee.crema.core.WaterFollowSetting
import coffee.crema.ui.brewlog.RunFoot
import coffee.crema.ui.brewlog.brewStop
import coffee.crema.ui.brewlog.followingStep
import coffee.crema.ui.brewlog.recipeFoot
import coffee.crema.ui.brewlog.stepActions
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** The hot water after a shot on Android's cards (#864); the web's twins are
 *  in `recipe-run.svelte.vitest.ts` and `RecipeRunner.vitest.ts`. */
class WaterFollowUiTest {
    private fun step(id: String, kind: String, status: String) = coreJson.decodeFromString(
        StepView.serializer(),
        """{"id":"$id","number":1,"issues":[],"group":"machine","kind":"$kind","glyph":"x","label":"$id","labelIsDefault":true,
           "ends":{"rule":{"type":"tap"},"holdsForTap":true},"status":"$status",
           "actions":{"next":false,"skip":true,"back":true,"redo":false,"markDone":false}}""",
    )

    private fun run(kind: String, phase: String = "running"): RecipeRunView = coreJson.decodeFromString(
        RecipeRunView.serializer(),
        """{"runId":"run:1","recipeId":"recipe:a","recipeName":"Sample","phase":"$phase","page":"manual","steps":[],"current":"w",
           "clock":{"elapsedMs":0,"atMs":0,"running":false},"holds":{"de1Awake":true,"saver":true,"screen":true,"keepAlive":true,"flashBlocked":true,"reloadWaits":false},
           "waterFollow":{"kind":"$kind","stepId":"w"}}""",
    ).copy(steps = listOf(step("s", "shot", "done"), step("w", "water", "current")))

    private fun ui(view: RecipeRunView, state: MachineState? = MachineState.Idle) =
        MainUiState(recipeRun = RecipeRunUi(booted = true, view = view), machineStateName = state)

    @Test
    fun `the big button is Stop in the countdown, and only then`() {
        assertEquals(RunFoot.Stop, ui(run("countdown")).brewStop())
        assertEquals(RunFoot.Stop, ui(run("countdown")).recipeFoot("recipe:a"))
        assertNull(ui(run("waiting")).brewStop())
        assertEquals(RunFoot.StartMachine, ui(run("waiting")).recipeFoot("recipe:a"))
        assertNull(ui(run("follows")).brewStop())
        assertNull(ui(run("countdown", phase = "ended")).brewStop())
    }

    @Test
    fun `Skip is the countdown's one action, and a waiting water keeps Back and Skip`() {
        assertEquals(listOf(RunActionKind.Skip), stepActions(ui(run("countdown")).recipeRun).map { it.first })
        assertEquals(listOf(RunActionKind.Back, RunActionKind.Skip), stepActions(ui(run("waiting")).recipeRun).map { it.first })
    }

    @Test
    fun `the step whose water comes by itself is tagged while the shot runs`() {
        assertEquals("w", followingStep(run("follows")))
        assertNull(followingStep(run("countdown")))
        assertNull(followingStep(null))
    }

    @Test
    fun `the wait counts down in whole seconds, and never reads as a long one`() {
        assertEquals("Water in 4 s", waterCountdown(14_000, 10_000))
        assertEquals("Water in 4 s", waterCountdown(14_000, 10_001))
        assertEquals("Water in 1 s", waterCountdown(14_000, 13_999))
        assertEquals("Starting the water", waterCountdown(14_000, 14_000))
        assertEquals("Starting the water", waterCountdown(null, 14_000))
        assertEquals("Water in 8 s", waterCountdown(900_000, 0))
    }

    @Test
    fun `a nightly says that nobody tried it on this kind of DE1`() {
        val setting = WaterFollowSetting(shown = true, enabled = true, needsDe1 = false, note = "The note.", untested = true)
        assertEquals("The note. Not tested on a real DE1 yet.", WaterFollowUi(setting).note)
        assertEquals("The note.", WaterFollowUi(setting.copy(untested = false)).note)
        assertNull(WaterFollowUi().note)
    }
}
