package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ScaleRole
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * A scale stuck connecting must leave the user a way out (owner report
 * 2026-12-11: "it gets stuck connecting and I can't easily forget it or try
 * again"): Forget, Choose another and Retry now stay offered for a
 * remembered scale while a connect or reconnect is under way, in both roles.
 */
class ScaleRoleViewTest {

    private fun cup(state: ScaleBleManager.State, reconnecting: Boolean = false) = MainUiState(
        scales = ScalesUi(
            cupScale = CupScaleUi(state = state, reconnecting = reconnecting),
            rememberedScaleAddress = "AA:AA:AA:AA:AA:01",
            rememberedScaleName = "BOOKOO_SC 1111",
        ),
    )

    private fun dose(link: ScaleBleManager.State, reconnecting: Boolean = false) = MainUiState(
        scales = ScalesUi(doseScale = DoseScaleUi(link = link, reconnecting = reconnecting, rememberedAddress = "AA:AA:AA:AA:AA:02", rememberedName = "BOOKOO_SC 2222")),
    )

    @Test
    fun `a remembered scale stuck connecting still offers Cancel, Retry, Choose another and Forget`() {
        for ((ui, role) in listOf(
            cup(ScaleBleManager.State.CONNECTING) to ScaleRole.Cup,
            cup(ScaleBleManager.State.DISCOVERING) to ScaleRole.Cup,
            cup(ScaleBleManager.State.CONNECTING, reconnecting = true) to ScaleRole.Cup,
            dose(ScaleBleManager.State.CONNECTING) to ScaleRole.Dose,
            dose(ScaleBleManager.State.DISCOVERING) to ScaleRole.Dose,
        )) {
            val v = ui.scaleRoleView(role)
            assertEquals("Cancel", v.linkAction, "$role ${ui.scaleState}")
            assertTrue(v.showRetry, "$role: Retry now from the first attempt")
            assertTrue(v.showAssignmentActions, "$role: assignment actions stay")
            assertTrue(v.canForget, "$role: Forget stays enabled")
            assertTrue(v.canChooseAnother, "$role: Choose another stays enabled")
        }
    }

    @Test
    fun `an idle remembered scale offers Reconnect and no Retry`() {
        val v = cup(ScaleBleManager.State.DISCONNECTED).scaleRoleView(ScaleRole.Cup)
        assertEquals("Reconnect", v.linkAction)
        assertFalse(v.showRetry)
        assertTrue(v.canForget)
    }

    @Test
    fun `a scale being paired for the first time has nothing to forget`() {
        val ui = MainUiState(scales = ScalesUi(cupScale = CupScaleUi(state = ScaleBleManager.State.CONNECTING)))
        val v = ui.scaleRoleView(ScaleRole.Cup)
        assertEquals("Cancel", v.linkAction)
        assertFalse(v.showRetry)
        assertFalse(v.showAssignmentActions)
    }

    @Test
    fun `a remote shows the hub's scale and offers no local actions`() {
        val v = cup(ScaleBleManager.State.CONNECTING).run { copy(multiDevice = multiDevice.copy(proxyRole = "secondary")) }.scaleRoleView(ScaleRole.Cup)
        assertFalse(v.showRetry)
        assertFalse(v.showAssignmentActions)
    }
}
