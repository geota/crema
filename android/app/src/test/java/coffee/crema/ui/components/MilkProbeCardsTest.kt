package coffee.crema.ui.components

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import coffee.crema.ble.ThermometerBleManager.State
import coffee.crema.core.MilkProbeStatus
import coffee.crema.core.MilkProbeView
import coffee.crema.core.MilkStopPath
import coffee.crema.core.ProbeSource
import coffee.crema.core.StartPolicy
import coffee.crema.core.SteamRunView
import coffee.crema.settings.MilkStopAnswer
import coffee.crema.settings.MirroredSettings
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MilkStopUi
import coffee.crema.ui.ProbeDone
import coffee.crema.ui.ProbePlan
import coffee.crema.ui.SteamDone
import coffee.crema.ui.SteamNote
import coffee.crema.ui.SteamStepCard
import coffee.crema.ui.ThermometerProblem
import coffee.crema.ui.ThermometerUi
import coffee.crema.ui.probeRun
import coffee.crema.ui.theme.CremaTheme
import kotlin.test.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The milk probe's screens (#857): what shows, and what each tap does. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w800dp-h1280dp")
class MilkProbeCardsTest {
    @get:Rule val compose = createComposeRule()
    private val taps = mutableListOf<Any>()

    private fun show(content: @Composable () -> Unit) = compose.setContent { CremaTheme { content() } }
    private fun gone(text: String) = compose.onNodeWithText(text).assertDoesNotExist()
    private fun shown(text: String) = compose.onNodeWithText(text).assertIsDisplayed()
    private fun tap(text: String) = compose.onNodeWithText(text).performClick()

    private val view = MilkProbeView(
        status = MilkProbeStatus.Ready, source = ProbeSource.DecentTemp, milkC = 8f, path = MilkStopPath.Off, firmwarePending = false, timerS = 44f,
    )
    private val plan = ProbePlan("60 °C", "5 °C", "timer backstop at 44 s")
    private var wide by mutableStateOf(true)

    @Test
    fun `the first reading asks, and only the first button is a yes`() {
        var ui by mutableStateOf(MainUiState(milkProbe = view, milkStop = MilkStopUi(loaded = true)))
        show { ProbeFirstSheet(ui, wide = true, onAllow = { taps += it }) }
        shown("Decent Temp is connected")
        tap("Stop steam with the probe")
        tap("Only show the temperature")
        compose.onNode(androidx.compose.ui.test.hasContentDescription("x")).performClick()
        assertEquals(listOf<Any>(true, false, false), taps, "closing it is a no")
        ui = ui.copy(startPolicy = StartPolicy.GroupHeadOnly)
        shown("Say when to stop")
        gone("Stop steam with the probe")
        ui = ui.copy(milkStop = MilkStopUi(MilkStopAnswer(stop = false), loaded = true))
        gone("Decent Temp is connected")
    }

    @Test
    fun `Devices connects, says what it reads, and why a link ended`() {
        var ui by mutableStateOf(MainUiState(bluetoothOn = true))
        show { MilkProbeCard(ui, onConnect = { taps += it }) }
        shown("Not connected")
        tap("Connect")
        ui = ui.copy(thermometer = ThermometerUi(State.DISCONNECTED, problem = ThermometerProblem.NotFound))
        shown(ThermometerProblem.NotFound.text)
        tap("Try again")
        ui = ui.copy(
            thermometer = ThermometerUi(State.READY, "Decent Temp"), milkProbe = view, rememberedThermometerAddress = "AA:BB:CC:DD:EE:31",
            milkStop = MilkStopUi(MilkStopAnswer(stop = true), loaded = true),
        )
        shown("Connected"); shown("8 °C"); shown("Stops at 60 °C")
        tap("Disconnect")
        tap("Forget")
        ui = ui.copy(milkStop = MilkStopUi(MilkStopAnswer(stop = false), loaded = true))
        shown("Not stopped")
        ui = ui.copy(thermometer = ThermometerUi(State.CONNECTING, "Decent Temp", reconnecting = true), milkProbe = null)
        shown("Reconnecting…")
        tap("Retry now")
        assertEquals(listOf<Any>("probe", "probe", "probe", "forget-probe", "retry-probe"), taps)
        // Plugged in, or on the hub: nothing to connect here.
        ui = MainUiState(bluetoothOn = true, milkProbe = view.copy(source = ProbeSource.BengleWired))
        shown("Plugged in"); gone("Connect")
        ui = MainUiState(bluetoothOn = true, mirror = MirroredSettings())
        shown("The hub connects the milk probe. Connect it there."); gone("Connect")
    }

    @Test
    fun `steaming shows the temperature, −5 s and Stop, or the timer once the probe is lost`() {
        var v by mutableStateOf(view.copy(status = MilkProbeStatus.Armed, milkC = 42f, targetC = 60f, path = MilkStopPath.App))
        var run by mutableStateOf(SteamRunView(stopsAtS = 44f, milkG = 142f, appStop = true, canStopSooner = true, puffing = false))
        show { SteamRunCard(run, 23_000, wide, "g", onStopSooner = { taps += "sooner" }, onStop = { taps += "stop" }, probe = probeRun(v, run.stopsAtS, "C")) }
        for (tablet in listOf(true, false)) {
            wide = tablet
            if (tablet) { shown("42 °C"); shown(" → 60 °C"); shown("142 g milk · 23 s so far · timer backstop at 44 s") }
            else { shown("42 °C → 60 °C"); shown("23 s so far · timer backstop at 44 s") }
            tap("−5 s"); tap("Stop")
            val before = v
            v = v.copy(status = MilkProbeStatus.ProbeLost, milkC = null)
            shown("Probe lost. The timer stops it at 44 s.")
            gone("42 °C"); gone("42 °C → 60 °C")
            v = before.copy(status = MilkProbeStatus.StopNow, milkC = 61f, path = MilkStopPath.ObserveOnly)
            run = run.copy(appStop = false)
            shown("Stop now"); shown("61 °C"); shown("Stop at the group head. If you don’t, the timer stops it at 44 s.")
            run = run.copy(puffing = true)
            shown("Lift the jug away"); gone("Stop now")
            run = run.copy(appStop = true, puffing = false)
            v = before
        }
        assertEquals(listOf<Any>("sooner", "stop", "sooner", "stop"), taps)
    }

    @Test
    fun `the notes before and after a steam`() {
        var done by mutableStateOf(SteamDone(34f, 142f, probe = ProbeDone("Stopped at 60 °C · peaked 63 °C")))
        var note by mutableStateOf(SteamNote(milkG = 142f, jug = "Small jug", seconds = 34f))
        show {
            Column {
                SteamDoneCard(done, wide, "g", onTopUp = {})
                SteamNoteCard(note, wide, "g", onCalibrate = {}, probe = plan)
            }
        }
        shown("Stopped at 60 °C · peaked 63 °C"); shown("34 s of steam · 142 g milk")
        shown("Steam stops at 60 °C"); shown("Milk 5 °C · 142 g milk"); shown("Timer backstop at 44 s")
        gone("Steam set · 34 s")
        wide = false
        shown("Steam stops at 60 °C"); shown("142 g milk · timer backstop at 44 s")
        done = done.copy(probe = ProbeDone("The timer stopped it at 44 s", "The milk was at 52 °C, not 60 °C."))
        for (tablet in listOf(false, true)) {
            wide = tablet
            shown("The timer stopped it at 44 s"); shown("The milk was at 52 °C, not 60 °C.")
        }
        note = note.copy(notSet = coffee.crema.core.SteamNotSet.TooLittle)
        shown("Steam time not set")
    }

    @Test
    fun `a recipe's step names the probe's stop once the milk is in`() {
        var card by mutableStateOf(SteamStepCard(SteamStepCard.Kind.Weigh, "Add 130 g milk"))
        show { SteamStepBody(card, 0.5f, groupHead = false, onCalibrate = null, probe = plan) }
        shown("Add 130 g milk"); gone("Steam stops at 60 °C")
        card = SteamStepCard(SteamStepCard.Kind.Set, "Steam set · 28 s", "128 g milk in Small jug", ready = true)
        shown("Steam stops at 60 °C"); shown("Milk 5 °C · timer backstop at 44 s"); gone("Steam set · 28 s")
        card = SteamStepCard(SteamStepCard.Kind.NotSet, "Steam time not set", "This DE1 isn't calibrated.", ready = true)
        shown("Steam time not set"); shown("Milk 5 °C · the probe stops it at 60 °C")
    }

    @Test
    fun `Change shows the other number`() {
        fun controls(on: Boolean, cueOnly: Boolean) = SteamProbeControls(on, cueOnly, allowed = on || cueOnly, 60f, {}, {})
        val shows = listOf(controls(true, false), controls(false, true), controls(false, false)).map { it.stopAt(changing = false) to it.stopAt(changing = true) }
        assertEquals(listOf(true to false, false to true, false to false), shows)
        var changing by mutableStateOf(false)
        show {
            Column { SteamProbeLine(MainUiState(milkProbe = view, milkStop = MilkStopUi(MilkStopAnswer(stop = true), true)), what = true, changing = changing, onChange = { changing = !changing }) }
        }
        shown("Milk 8 °C")
        tap("Change")
        tap("Done")
        shown("Change")
    }
}
