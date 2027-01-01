package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ShotStep
import coffee.crema.core.StepTint
import coffee.crema.history.StepFacts
import coffee.crema.history.StoredShot
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.ProfileSegment
import coffee.crema.ui.components.StepsCard
import coffee.crema.ui.components.textColor
import coffee.crema.ui.phone.PhoneHistoryScreen
import coffee.crema.ui.screens.HistoryScreen
import coffee.crema.ui.screens.PhaseCard
import coffee.crema.ui.theme.CremaDarkColors
import coffee.crema.ui.theme.CremaLightColors
import coffee.crema.ui.theme.CremaTelemetryColors
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** Fill until 4 bar, soak for 3 s, then hold. */
internal val STEPS_PROFILE = """{"id":"profile:steps","title":"Example profile","notes":"","steps":[""" +
    """{"name":"Fill","pump":"flow","target":6.0,"temperature_c":92.0,"temp_sensor":"coffee","transition":"fast",""" +
    """"duration_seconds":10.0,"exit":{"metric":"pressure","compare":"over","threshold":4.0},"volume_limit_ml":0,"limiter":null},""" +
    """{"name":"Soak","pump":"pressure","target":3.0,"temperature_c":92.0,"temp_sensor":"coffee","transition":"fast",""" +
    """"duration_seconds":3.0,"exit":null,"volume_limit_ml":0,"limiter":null},""" +
    """{"name":"Hold","pump":"pressure","target":9.0,"temperature_c":92.0,"temp_sensor":"coffee","transition":"fast",""" +
    """"duration_seconds":30.0,"exit":null,"volume_limit_ml":0,"limiter":null}],""" +
    """"preinfuse_step_count":2,"minimum_pressure":0.0,"maximum_flow":0.0,"max_total_volume_ml":0,"beverage_type":"espresso"}"""

/** A shot of [STEPS_PROFILE] over 24 s: 4 bar at 6 s, the soak's 3 s, stopped at 36 g. */
internal fun stepsShot(id: String, facts: StepFacts = StepFacts(stopTargetG = 36f, stepSkips = emptyList())) = StoredShot(
    id = id, completedAtMs = 1_700_000_000_000, durationMs = 24_000, doseG = 18f, yieldG = 36.4f, profileName = "Example profile",
    profile = Json.parseToJsonElement(STEPS_PROFILE).jsonObject, stopReason = "Weight", stepFacts = facts,
    samples = (0..96).map { i ->
        val s = i / 4f
        val step = if (s < 6f) 0 else if (s < 9f) 1 else 2
        TelemetrySample(
            elapsedMs = i * 250L,
            pressure = when (step) { 0 -> s * 0.68f; 1 -> 4.1f - (s - 6f) * 0.3f; else -> minOf(9f, 3.2f + (s - 9f) * 2.5f) },
            flow = when (step) { 0 -> 6f - s * 0.4f; 1 -> 1f; else -> 2.2f },
            headTemp = 92f, mixTemp = 91f, weight = maxOf(0f, (s - 8f) * 2.27f), weightFlow = if (s < 8f) 0f else 2.2f,
            dispensedVolume = s * 2f, resistance = null, resistanceWeight = null,
            setHeadTemp = 92f, setGroupPressure = 9f, setGroupFlow = 0f, frameNumber = step,
        )
    },
)

/**
 * What ended each step of a shot, in the core's words: the Steps card and the
 * graph's step lines in History, over a real VM and the real core, and the
 * Phase card during a shot.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryStepsTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun inCard(text: String) = compose.onNode(hasText(text) and hasAnyAncestor(hasTestTag("steps-card")), useUnmergedTree = true)

    private fun history(phone: Boolean) {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        val told = stepsShot("shot-steps")
        // Every sample on the first step: it can't be told, so nothing shows.
        val untold = told.copy(id = "shot-none", samples = told.samples.map { it.copy(frameNumber = 0) })
        runBlocking { assertTrue(VmHarness.library(vm).historyStoreForTest.save(listOf(told, untold))) }
        VmHarness.idleUntil("the shots") { vm.ui.value.history["shot-none"] != null }
        VmHarness.onMain("open it") { vm.openShotInHistory("shot-steps") }
        compose.setContent {
            CompositionLocalProvider(LocalListMemory provides remember { ListMemory() }) {
                CremaTheme { if (phone) PhoneHistoryScreen(vm, {}, {}) else HistoryScreen(vm, {}, {}) }
            }
        }
        fun cards() = compose.onAllNodesWithTag("steps-card").fetchSemanticsNodes().size
        compose.waitUntil(10_000) { VmHarness.idle(); cards() == 1 }
        for (words in listOf("Fill", "6 s", "Reached 4 bar", "Soak", "Time was up", "Hold", "Stopped at 36 g")) {
            inCard(words).assertExists()
        }

        // The graph's step lines are off until asked for, and remembered.
        val switch = compose.onNode(hasText("Steps") and isToggleable())
        switch.performScrollTo().assertIsOff().performClick()
        compose.waitUntil(10_000) { VmHarness.idle(); STEP_LINES in vm.ui.value.chartChannels }
        switch.assertIsOn().performClick()
        compose.waitUntil(10_000) { VmHarness.idle(); STEP_LINES !in vm.ui.value.chartChannels }
        switch.assertIsOff()

        VmHarness.onMain("open the other") { vm.openShotInHistory("shot-none") }
        compose.waitUntil(10_000) { VmHarness.idle(); cards() == 0 }
        switch.assertDoesNotExist()
    }

    @Test @Config(qualifiers = "w411dp-h1600dp-xhdpi") fun `History on a phone`() = history(phone = true)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `History on a tablet`() = history(phone = false)

    @Test fun `the steps are worded in the user's units`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.onMain("bar to psi, g to oz") { vm.setPressureUnit("psi"); vm.setWeightUnit("oz") }
        VmHarness.idle()
        val steps = vm.shotSteps(stepsShot("shot-units"))
        assertEquals(listOf("Reached 58 psi", "Time was up", "Stopped at 1.27 oz"), steps.map { it.long })
    }

    @Test fun `a finished step without a known end shows its time and averages only`() {
        val step = ShotStep(
            step = 0u, name = "Fill", startMs = 0u, endMs = 6_000u, running = false, tint = StepTint.Plain,
            time = "6 s", brief = "6s", averages = "2.4 bar · 5.1 ml/s",
        )
        compose.setContent { CremaTheme { StepsCard(listOf(step)) } }
        compose.onNodeWithText("6 s").assertExists()
        compose.onNodeWithText("2.4 bar · 5.1 ml/s").assertExists()
    }

    @Test fun `a finished step's result is readable in both themes`() {
        fun contrast(a: Color, b: Color): Float {
            val (hi, lo) = listOf(a.luminance(), b.luminance()).sortedDescending()
            return (hi + 0.05f) / (lo + 0.05f)
        }
        for (scheme in listOf(CremaDarkColors, CremaLightColors)) for (tint in StepTint.entries) {
            val text = tint.textColor(CremaTelemetryColors(), scheme.surface) ?: scheme.onSurface
            val ratio = contrast(text, scheme.surfaceContainer)
            assertTrue(ratio >= 4.5f, "$tint: $ratio")
        }
    }

    @Test @Config(qualifiers = "w600dp-h800dp-mdpi") fun `the phase card says what ended a finished step`() {
        val profile = CremaProfile(
            name = "Example profile",
            segments = listOf("Fill" to 10f, "Soak" to 3f, "Hold" to 30f).mapIndexed { i, (name, time) -> ProfileSegment(id = "s$i", name = name, time = time) },
        )
        val done = ShotStep(
            step = 0u, name = "Fill", startMs = 0u, endMs = 6_000u, running = false, tint = StepTint.Pressure,
            short = "4 bar", long = "Reached 4 bar", time = "6 s", brief = "4 bar · 6s", averages = "2.0 bar · 4.8 ml/s",
        )
        val now = done.copy(step = 1u, name = "Soak", running = true, brief = "1s")
        compose.setContent { CremaTheme { PhaseCard(profile, running = true, frame = 1, steps = listOf(done, now), phase = "Pouring") } }
        compose.onNodeWithText("4 bar · 6s").assertExists()
        // The running step and the one to come keep their set time.
        compose.onNodeWithText("1s").assertDoesNotExist()
        compose.onNodeWithText("30s").assertExists()
    }
}
