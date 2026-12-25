package coffee.crema.ui

import android.app.Application
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Intent
import androidx.lifecycle.ViewModelStore
import coffee.crema.widget.CremaWidgetReceiver
import coffee.crema.widget.WidgetStore
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** A session writes the home-screen widget's snapshot (#824), only while a widget is placed. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class WidgetSessionVmTest {
    private val store = ViewModelStore()
    private val file get() = File(VmHarness.app().noBackupFilesDir, WidgetStore.FILE_NAME)

    @After
    fun tearDown() {
        VmHarness.end(store)
        WidgetStore.resetForTest(placed = false)
    }

    @Test
    fun `the session writes once a widget is placed, and not before`() {
        WidgetStore.resetForTest(placed = true)
        VmHarness.build(store)
        // The session asks the system as it starts: there is no widget.
        VmHarness.advanceUntil("the session looked for widgets") { !WidgetStore.placed.value }
        VmHarness.advance(12_000)
        val before = file.exists()
        val widgets = AppWidgetManager.getInstance(VmHarness.app())
        shadowOf(widgets).setAllowedToBindAppWidgets(true)
        assertTrue(widgets.bindAppWidgetIdIfAllowed(7, ComponentName(VmHarness.app(), CremaWidgetReceiver::class.java)))
        CremaWidgetReceiver().onReceive(VmHarness.app(), Intent(CremaWidgetReceiver.ACTION_REDRAW))
        assertTrue(WidgetStore.placed.value)
        VmHarness.advanceUntil("the snapshot is written") { file.exists() }
        assertFalse(before, "no widget: nothing is written")
        assertTrue("\"connected\":false" in file.readText())
    }
}
