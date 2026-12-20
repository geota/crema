package coffee.crema.diag

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.settings.AppPrefs
import coffee.crema.ui.RemoteFixture.Companion.savedPrefs
import coffee.crema.ui.RemoteFixture.Companion.writePrefs
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/** Safe mode's "Reset device": no remembered device is left to connect at the
 *  next launch, and every other setting stays (#1146). */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SafeModeResetDevicesTest {

    @Test
    fun resetDevicesForgetsEveryDeviceThatConnectsAtLaunch() {
        writePrefs(
            AppPrefs(
                themeMode = "light", de1Address = "AA:BB:CC:DD:EE:01", scaleAddress = "AA:BB:CC:DD:EE:02",
                doseScaleAddress = "AA:BB:CC:DD:EE:03", doseScaleName = "Scale two", grinderAddress = "AA:BB:CC:DD:EE:04",
                thermometerAddress = "AA:BB:CC:DD:EE:05", thermometerName = "Decent Temp 01",
            ),
        )
        runBlocking { SafeMode.resetDevices(ApplicationProvider.getApplicationContext()) }
        val p = savedPrefs()
        assertEquals(List(5) { null }, listOf(p.de1Address, p.scaleAddress, p.doseScaleAddress, p.grinderAddress, p.thermometerAddress))
        assertEquals("light", p.themeMode)
    }
}
