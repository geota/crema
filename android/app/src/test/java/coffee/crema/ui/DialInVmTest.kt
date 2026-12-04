package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.DEFAULT_GRIND_SCALE
import coffee.crema.beans.newBean
import coffee.crema.core.CremaBridge
import coffee.crema.core.Grinder
import coffee.crema.core.NotificationSource
import coffee.crema.core.builtinCremaProfiles
import coffee.crema.history.HistoryStore
import coffee.crema.core.ShotBean
import coffee.crema.history.StoredShot
import coffee.crema.profiles.CremaProfile
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.builtins.ListSerializer
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * "Start from this shot" (#610) through the real view model and the host
 * build of the core: the shot's grinder, profile, grind, dose and
 * pre-infusion come back as next-shot values; Settings › stop-on-weight and
 * auto-tare stay as they are (the message says the shot differed). While a
 * shot runs or starts, nothing applies and the lock's note shows.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class DialInVmTest {
    @Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private val grinderA = Grinder(id = "grinder:a", name = "Grinder A", scale = DEFAULT_GRIND_SCALE, updatedAt = 1L)
    private val grinderB = Grinder(id = "grinder:b", name = "Grinder B", scale = DEFAULT_GRIND_SCALE, updatedAt = 1L)

    /** Bag "a" active on grinder A, and one stored shot built by [shot] from the profile it names. */
    private fun vm(shot: (CremaProfile) -> StoredShot): Pair<MainViewModel, CremaProfile> {
        val bag = newBean("Bag a", null, null, null, 0L).copy(id = "a", updatedAt = 1L)
        File(VmHarness.app().filesDir, "beanLibrary.json").writeText(
            coreJson.encodeToString(
                BeanLibrary.serializer(),
                BeanLibrary(listOf(bag), emptyList(), "a", grinders = listOf(grinderA, grinderB), activeGrinderId = grinderA.id),
            ),
        )
        // A built-in with pre-infusion steps, so its pre-infusion dial applies.
        val target = coreJson.decodeFromString(ListSerializer(CremaProfile.serializer()), builtinCremaProfiles())
            .first { it.preinfuseStepCount > 0 }
        runBlocking { assertTrue(HistoryStore(VmHarness.app(), coreJson).save(listOf(shot(target)))) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.appStart(vm)
        return vm to target
    }

    private fun shotFrom(p: CremaProfile, stopOnWeight: Boolean? = false, autoTare: Boolean? = false) = StoredShot(
        id = "shot-1",
        completedAtMs = 1_000L,
        durationMs = 30_000,
        doseG = 18.5f,
        grindSetting = "14.5",
        profileName = p.name,
        bean = ShotBean(beanId = "a", name = "Bag a"),
        grinderId = grinderB.id,
        preinfuseTargetS = 7.5f,
        stopOnWeight = stopOnWeight,
        autoTare = autoTare,
    )

    @Test
    fun `restores the grinder, profile, grind, dose and pre-infusion, and leaves Settings alone`() {
        val (vm, target) = vm { shotFrom(it) }
        val other = vm.ui.value.profiles.first { it.id != target.id }
        vm.setActiveProfile(other.id)
        vm.setStopOnWeight(true)
        vm.setAutoTare(true)
        VmHarness.idle()

        vm.startFromShot("shot-1")
        VmHarness.settleCup(vm)

        val ui = vm.ui.value
        assertEquals(grinderB.id, ui.activeGrinderId, "the shot's grinder")
        assertEquals(target.id, ui.activeProfileId, "the shot's profile")
        assertEquals("14.5", ui.qcGrind, "the shot's grind")
        // This cup from the shot (#662), in the core.
        val cup = assertNotNull(ui.resolvedCup, "the next cup")
        assertEquals(18.5f, cup.dose.value, 0.01f)
        assertEquals(7.5f, cup.preinf.value, 0.01f, "the shot's pre-infusion")
        assertEquals(coffee.crema.core.Level.Cup, cup.dose.from)
        assertEquals(true, ui.stopOnWeight, "Settings › stop-on-weight unchanged")
        assertEquals(true, ui.autoTare, "Settings › auto-tare unchanged")
        val own = VmHarness.ownState(vm)
        assertEquals(true, own.stopOnWeight)
        assertEquals(true, own.autoTare)
        val message = ui.userMessages.last()
        assertTrue("Stop-on-weight was off for that shot; Settings keeps it on." in message, message)
        assertTrue("Auto-tare was off for that shot; Settings keeps it on." in message, message)
    }

    @Test
    fun `mid-shot nothing applies and the lock's note shows`() {
        val (vm, target) = vm { shotFrom(it) }
        val before = vm.ui.value.profiles.first { it.id != target.id }.id
        vm.setActiveProfile(before)
        VmHarness.idle()
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"ShotStarted"}],"commands":[]}""")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertTrue(vm.ui.value.shotInProgress)

        vm.startFromShot("shot-1")
        VmHarness.idle()

        assertEquals(before, vm.ui.value.activeProfileId)
        assertEquals(grinderA.id, vm.ui.value.activeGrinderId)
        assertEquals("Finish the current shot first", vm.ui.value.userMessages.last())
    }

    @Test
    fun `while a shot starts nothing applies and the lock's note shows`() {
        val (vm, target) = vm { shotFrom(it, stopOnWeight = null, autoTare = null) }
        val before = vm.ui.value.profiles.first { it.id != target.id && it.segments.size <= 20 }.id
        vm.setActiveProfile(before)
        vm.setStopOnWeight(false)
        VmHarness.idle()
        val bridge = MainViewModel::class.java.declaredFields
            .single { it.type == CremaBridge::class.java }
            .apply { isAccessible = true }.get(vm) as CremaBridge
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        vm.startShot()
        VmHarness.idleUntil("the start") { vm.ui.value.shotStarting }

        vm.startFromShot("shot-1")
        VmHarness.idle()

        assertEquals(before, vm.ui.value.activeProfileId)
        assertEquals(grinderA.id, vm.ui.value.activeGrinderId)
        assertEquals("Finish the current shot first", vm.ui.value.userMessages.last())
        vm.stopShot()
        VmHarness.idleUntil("the cancel") { !vm.ui.value.shotStarting }
    }
}
