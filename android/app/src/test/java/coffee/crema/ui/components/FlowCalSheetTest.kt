package coffee.crema.ui.components

import android.app.Application
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import coffee.crema.core.FlowCalAttention
import coffee.crema.core.FlowCalCopy
import coffee.crema.core.FlowCalMachine
import coffee.crema.core.FlowCalMode
import coffee.crema.core.FlowCalProfileCopy
import coffee.crema.core.FlowCalProfileView
import coffee.crema.core.FlowCalStatus
import coffee.crema.core.FlowCalTone
import coffee.crema.core.FlowCalStatusAttentionInner
import coffee.crema.core.FlowCalStatusNotAppliedInner
import coffee.crema.core.FlowCalView
import coffee.crema.core.NotApplied
import coffee.crema.ui.FlowCalController
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * The profile flow sheet (#674, §9.6.1) on Android: the states' copy, the
 * outside-change and "didn't take" cards with their actions, one Undo on the
 * newest history entry, and read-only during a shot.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class FlowCalSheetTest {
    @get:Rule val compose = createComposeRule()

    private val calls = mutableListOf<String>()
    private val actions = object : FlowCalActions {
        override fun close() { calls += "close" }
        override fun setFixed(profileId: String, multiplier: Float?) { calls += "fixed:$multiplier" }
        override fun undo(profileId: String?) { calls += "undo:$profileId" }
        override fun relearn(profileId: String) { calls += "relearn" }
        override fun resolveAttention(keep: Boolean) { calls += "resolve:$keep" }
        override fun tryAgain() { calls += "tryAgain" }
    }

    private fun profile(
        status: FlowCalStatus,
        mode: FlowCalMode = FlowCalMode.Auto,
        history: List<String> = emptyList(),
        row: String = "Auto \u00b7 settled",
    ) = FlowCalProfileView(
        profileId = "a", mode = mode, value = 1120u, status = status, pendingShots = 0u,
        unusuallyHigh = false, aboveCap = false, history = emptyList(),
        copy = FlowCalProfileCopy(
            row = row, tone = FlowCalTone.Green, dot = "\u25cf", history = history,
            relearnTitle = "Relearn {name:a}?", relearnBody = "", relearnToast = "",
        ),
    )

    private fun show(
        p: FlowCalProfileView,
        inShot: Boolean = false,
        attention: FlowCalAttention? = null,
        notApplied: NotApplied? = null,
        copy: FlowCalCopy = machineCopy(),
    ) {
        val view = FlowCalView(
            machine = FlowCalMachine.Ready, remote = false, switchOn = true, managed = true, machineDefault = 1000u,
            machineHistory = emptyList(), cap = 2000u, fixedMin = 500u, fixedMax = 2000u, defaultMin = 350u,
            readBack = 1120u, attention = attention, notApplied = notApplied, inShot = inShot,
            activeProfileId = "a", profiles = listOf(p), copy = copy,
        )
        compose.setContent {
            CremaTheme {
                FlowCalSheet(
                    flow = FlowCalController.Ui(view = view, sheet = "a"),
                    nameOf = { "D-Flow / Q" },
                    remoteNote = "Change on the hub",
                    controller = actions,
                )
            }
        }
    }

    private fun machineCopy(
        attention: String? = null,
        use: String? = null,
        keep: String? = null,
        notApplied: String? = null,
    ) = FlowCalCopy(
        machineLine = "", leftChoice = "Auto", turnOnBody = "", switchOffToast = "",
        attention = attention, attentionUse = use, attentionKeep = keep, notApplied = notApplied,
        busyNote = "Undo will apply when the machine is idle.", inShotNote = "Can't change during a shot.",
        footnote = "Belongs to this DE1. Not part of the profile.",
    )

    @Test
    fun showsTheValueTheStateAndTheChoices() {
        show(profile(FlowCalStatus.Settled))
        compose.onNodeWithText("D-Flow / Q").assertExists()
        compose.onNodeWithText("Auto · settled").assertExists()
        compose.onNodeWithText("Auto").assertExists()
        compose.onNodeWithText("Fixed").assertExists()
        compose.onNodeWithText("Belongs to this DE1. Not part of the profile.").assertExists()
        compose.onNodeWithText("Relearn").performClick()
        assertEquals(listOf("relearn"), calls)
    }

    @Test
    fun offersUseAndKeepForAnOutsideChange() {
        show(
            profile(FlowCalStatus.Attention(FlowCalStatusAttentionInner(2000u, 1120u))),
            attention = FlowCalAttention("a", 2000u, 1120u),
            copy = machineCopy(
                attention = "The DE1 reads \u00d72.00. {name:a} expects \u00d71.12.",
                use = "Use \u00d71.12",
                keep = "Keep \u00d72.00",
            ),
        )
        compose.onNodeWithText("The DE1 reads \u00d72.00. D-Flow / Q expects \u00d71.12.").assertExists()
        compose.onNodeWithTag("flow-cal-attention").assertExists()
        compose.onNodeWithText("Use ×1.12").performClick()
        compose.onNodeWithText("Keep ×2.00").performClick()
        assertEquals(listOf("resolve:false", "resolve:true"), calls)
    }

    @Test
    fun offersTryAgainWhenTheValueDidNotTake() {
        show(
            profile(FlowCalStatus.NotApplied(FlowCalStatusNotAppliedInner(1400u, 1000u)), mode = FlowCalMode.Fixed),
            notApplied = NotApplied("a", 1400u, 1000u),
            copy = machineCopy(notApplied = "Crema couldn't get \u00d71.40 onto the machine. It still reads \u00d71.00."),
        )
        compose.onNodeWithText("Crema couldn't get ×1.40 onto the machine. It still reads ×1.00.").assertExists()
        compose.onNodeWithText("Try again").performClick()
        assertEquals(listOf("tryAgain"), calls)
    }

    @Test
    fun historyHasOneUndoOnTheNewest() {
        show(
            profile(FlowCalStatus.Settled, history = listOf("Auto \u00d71.06 \u2192 \u00d71.12 (5 shots)", "Auto \u00d71.00 \u2192 \u00d71.06 (5 shots)")),
        )
        assertEquals(1, compose.onAllNodesWithText("Undo").fetchSemanticsNodes().size)
        compose.onNodeWithText("Undo").performClick()
        assertEquals(listOf("undo:a"), calls)
    }

    @Test
    fun isReadOnlyDuringAShot() {
        show(profile(FlowCalStatus.Settled), inShot = true)
        compose.onNodeWithText("Can't change during a shot.").assertExists()
        compose.onNodeWithText("Relearn").assertIsNotEnabled()
    }

    @Test
    fun aRemoteShowsNoValuesOfItsOwn() {
        val view = FlowCalView(
            machine = FlowCalMachine.Remote, remote = true, switchOn = true, managed = true, machineDefault = 1000u,
            machineHistory = emptyList(), cap = 2000u, fixedMin = 500u, fixedMax = 2000u, defaultMin = 350u,
            readBack = 1120u, inShot = false, activeProfileId = "a", profiles = emptyList(), copy = machineCopy(),
        )
        compose.setContent {
            CremaTheme {
                androidx.compose.foundation.layout.Column {
                    FlowCalMachineRows(
                        flow = FlowCalController.Ui(view = view),
                        connected = true,
                        scaleConnected = true,
                        gate = RowGate.Open,
                        onSwitch = {},
                        remoteNote = "Change on Kitchen",
                    ) { androidx.compose.material3.Text("machine default row") }
                }
            }
        }
        compose.onNodeWithText("Change on Kitchen").assertExists()
        compose.onNodeWithText("machine default row").assertDoesNotExist()
        compose.onNodeWithText("On the machine now").assertDoesNotExist()
        compose.onNodeWithTag("flow-cal-switch").assertDoesNotExist()
    }
}
