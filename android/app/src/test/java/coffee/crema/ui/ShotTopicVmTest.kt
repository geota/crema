package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.MqttCompletedShot
import coffee.crema.core.NotificationSource
import coffee.crema.core.ShotDisposition
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** A shot that ends on this device reaches MQTT once, with what the shot itself recorded (#827). */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotTopicVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()
    private val told = java.util.concurrent.CopyOnWriteArrayList<MqttCompletedShot>()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        AppBoot.enabledForTest = null
        VmHarness.end(viewModels)
    }

    /** Pull a shot with [disposition]; its completion's wall-clock time. */
    private fun pull(boot: AppBootKind, disposition: ShotDisposition): Long {
        VmHarness.boot = boot
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        val library = VmHarness.library(vm)
        if (boot == AppBootKind.Recipes) VmHarness.idleUntil("the boot") { library.recipeRouteReadyNow }
        LibraryController::class.java.getDeclaredField("mqttShot").apply { isAccessible = true }
            .set(library, { shot: MqttCompletedShot -> told += shot; Unit })
        val core = VmHarness.bridge(vm)
        core.setShotSelections("""{"bean":{"beanId":"bean:example","name":"Example bag"},"profileName":"Example profile"}""")
        val at = SystemClock.elapsedRealtime().toULong() + 10uL
        core.setWallClock(at, System.currentTimeMillis().toULong())
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at + 10uL)
        core.onNotification(
            NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()),
            at + 250uL,
        )
        val done = core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + 12_000uL)
        val capture = coreJson.parseToJsonElement(done).jsonObject.getValue("events").jsonArray
            .single { it.jsonObject.getValue("type").jsonPrimitive.content == "ShotCompleted" }
            .jsonObject.getValue("content").jsonObject["recipe_capture"]?.takeUnless { it == JsonNull }?.jsonPrimitive?.content?.toUInt()
        assertEquals(boot == AppBootKind.Recipes, capture != null, "the route under test")
        val ended = System.currentTimeMillis()
        library.captureCompletedShot(12_000L, 36f, null, null, now = ended, shotId = "shot:example",
            disposition = disposition, sampleCount = 1u, recipeCapture = capture)
        VmHarness.advance(12_100)
        VmHarness.idle()
        return ended
    }

    private fun toldOnce(ended: Long, disposition: ShotDisposition) {
        VmHarness.idleUntil("the shot is told") { told.isNotEmpty() }
        VmHarness.idle()
        val shot = told.single()
        assertEquals("Example profile" to "Example bag", shot.profile to shot.bean)
        assertEquals(ended, shot.completedAtMs)
        assertEquals(12f, shot.durationS)
        assertEquals(36f, shot.yieldG)
        assertEquals(disposition, shot.effects.disposition)
        assertTrue(shot.effects.recordedHere && !shot.effects.replay)
    }

    @Test fun `a recorded shot`() = toldOnce(pull(AppBootKind.Facade, ShotDisposition.Record), ShotDisposition.Record)

    @Test fun `an aborted pull, as its webhook`() = toldOnce(pull(AppBootKind.Facade, ShotDisposition.DiscardAborted), ShotDisposition.DiscardAborted)

    @Test fun `a shot the recipe app wrote behind`() = toldOnce(pull(AppBootKind.Recipes, ShotDisposition.Record), ShotDisposition.Record)

    @Test fun `a cleaning run is never told`() {
        pull(AppBootKind.Facade, ShotDisposition.SkipCleaning)
        assertTrue(told.isEmpty())
    }
}
