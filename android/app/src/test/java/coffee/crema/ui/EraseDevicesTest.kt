package coffee.crema.ui

import android.app.Application
import android.content.pm.PackageManager
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.GrinderBleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.companion.CompanionCoordinator
import coffee.crema.ble.companion.CompanionDevice
import coffee.crema.core.NotificationSource
import coffee.crema.settings.AppPrefs
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * #1152: "Erase all data" forgets and disconnects the paired devices, as the
 * web's factory reset does, and is refused whole while the DE1 runs.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class EraseDevicesTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private var clock = 1_000uL

    private val paired = AppPrefs(
        baristaName = "Alex Placeholder",
        de1Address = DE1,
        scaleAddress = CUP, scaleName = "BOOKOO_SC 0001",
        doseScaleAddress = DOSE, doseScaleName = "BOOKOO_SC 0002", doseScaleFillBrew = false, doseScaleTareCup = true, doseScaleAvoidAuto = true,
        grinderAddress = GRINDER, grinderName = "Test grinder",
        grinderLinkedAddress = GRINDER, grinderLinkedId = "grinder-1",
        thermometerAddress = THERMOMETER, thermometerName = "Test thermometer",
        scaleButtonsNudged = listOf("test-scale"),
        companionDeclined = listOf(DE1),
    )

    private inline fun <reified T> field(vm: MainViewModel): T =
        MainViewModel::class.java.declaredFields.single { it.type == T::class.java }.apply { isAccessible = true }.get(vm) as T

    private fun build(): MainViewModel {
        shadowOf(VmHarness.app().packageManager).setSystemFeature(PackageManager.FEATURE_COMPANION_DEVICE_SETUP, true)
        RemoteFixture.writePrefs(paired)
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun state(vm: MainViewModel, state: Int, substate: Int) {
        VmHarness.deliverCoreOutput(
            vm,
            VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), substate.toByte()), clock),
        )
        clock += 100uL
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** The DE1 link's state, as its manager has it. */
    @Suppress("UNCHECKED_CAST")
    private fun link(vm: MainViewModel, state: De1BleManager.State) {
        (De1BleManager::class.java.getDeclaredField("_state").apply { isAccessible = true }.get(field<De1BleManager>(vm))
            as MutableStateFlow<De1BleManager.State>).value = state
        VmHarness.idle()
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** What a later save writes: the devices must not come back with it. */
    private fun devicesSavedAfter(vm: MainViewModel, name: String): AppPrefs {
        vm.setBaristaName(name)
        VmHarness.idleUntil("the later save") { runCatching { RemoteFixture.savedPrefs().baristaName }.getOrNull() == name }
        return RemoteFixture.savedPrefs()
    }

    @Test
    fun `erase forgets and disconnects the DE1, both scales and the grinder`() {
        val vm = build()
        val connection = field<ConnectionController>(vm)
        val dose = field<ScaleRoleLink>(vm)
        val grinder = field<GrinderBleManager>(vm)
        state(vm, IDLE, 0)
        // All four are being connected, as after any launch.
        assertNotEquals(De1BleManager.State.DISCONNECTED, connection.state.value.de1)
        assertNotEquals(ScaleBleManager.State.DISCONNECTED, connection.state.value.scale)
        assertNotEquals(ScaleBleManager.State.DISCONNECTED, dose.state.value.link)
        assertNotEquals(GrinderBleManager.State.DISCONNECTED, grinder.state.value)

        VmHarness.awaitJob("the erase", vm.eraseAll())
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()

        assertTrue(MainViewModel.ERASED in vm.ui.value.userMessages)
        assertEquals(De1BleManager.State.DISCONNECTED, connection.state.value.de1)
        assertEquals(ScaleBleManager.State.DISCONNECTED, connection.state.value.scale)
        assertEquals(ScaleBleManager.State.DISCONNECTED, dose.state.value.link)
        assertEquals(GrinderBleManager.State.DISCONNECTED, grinder.state.value)
        assertFalse(field<De1BleManager>(vm).autoReconnectEnabled)
        assertFalse(grinder.autoReconnectEnabled)
        assertNull(vm.ui.value.machineStateName, "the DE1's live state went with its link")

        val saved = devicesSavedAfter(vm, "Sam Placeholder")
        assertNull(saved.de1Address)
        assertNull(saved.scaleAddress)
        assertNull(saved.scaleName)
        assertNull(saved.doseScaleAddress)
        assertNull(saved.doseScaleName)
        assertTrue(saved.doseScaleFillBrew, "back to its default")
        assertFalse(saved.doseScaleTareCup, "back to its default")
        assertFalse(saved.doseScaleAvoidAuto, "back to its default")
        assertNull(saved.grinderAddress)
        assertNull(saved.grinderName)
        assertNull(saved.grinderLinkedAddress)
        assertNull(saved.grinderLinkedId)
        assertNull(saved.thermometerAddress)
        assertNull(saved.thermometerName)
        assertEquals(emptyList(), saved.scaleButtonsNudged)
        assertEquals(emptyList(), saved.companionDeclined)
        assertNull(saved.de1CompanionId)
        assertNull(saved.scaleCompanionId)
    }

    @Test
    fun `erase drops the companion associations`() {
        val vm = build()
        val companion = field<CompanionCoordinator>(vm)
        val cdm = VmHarness.app().getSystemService(android.companion.CompanionDeviceManager::class.java)
        // The DE1's, and two left by one device no longer remembered: the
        // system keeps each by its id.
        for ((id, address) in listOf(11 to DE1, 12 to GONE, 13 to GONE)) {
            shadowOf(cdm).addAssociation(
                org.robolectric.shadows.AssociationInfoBuilder.newBuilder().setId(id).setDeviceMacAddress(address).build(),
            )
        }
        vm.refreshCompanion()
        assertTrue(companion.isAssociated(DE1), "control: the association is there")
        assertEquals(listOf(11, 12, 13), cdm.myAssociations.map { it.id }.sorted())

        VmHarness.awaitJob("the erase", vm.eraseAll())
        VmHarness.idle()

        assertEquals(emptyList(), cdm.myAssociations.map { it.id })
        assertEquals(emptyMap(), companion.associated.value)
    }

    private fun assertRefused(vm: MainViewModel, why: String) {
        val job = vm.eraseAll()
        VmHarness.awaitJob("the refusal", job)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertTrue(why in vm.ui.value.userMessages, "${vm.ui.value.userMessages}")
        assertFalse(MainViewModel.ERASED in vm.ui.value.userMessages)
        assertEquals("Alex Placeholder", vm.ui.value.baristaName)
        val saved = devicesSavedAfter(vm, "Sam Placeholder")
        assertEquals(paired.copy(baristaName = "Sam Placeholder").devices(), saved.devices())
    }

    private fun AppPrefs.devices() = listOf(
        de1Address, scaleAddress, scaleName, doseScaleAddress, doseScaleName, doseScaleFillBrew, doseScaleTareCup, doseScaleAvoidAuto,
        grinderAddress, grinderName, grinderLinkedAddress, grinderLinkedId,
        thermometerAddress, thermometerName, scaleButtonsNudged, companionDeclined,
    )

    private fun refusedIn(state: Int, substate: Int) {
        val vm = build()
        link(vm, De1BleManager.State.READY)
        state(vm, IDLE, 0)
        state(vm, state, substate)
        assertRefused(vm, MainViewModel.ERASE_WHILE_RUNNING)
        assertNotNull(vm.ui.value.machineStateName, "still connected")
    }

    @Test fun `erase is refused while espresso pours`() = refusedIn(ESPRESSO, POURING)

    /** Before the flow the core has no stop to protect, but the DE1 is already running the shot. */
    @Test fun `erase is refused while espresso is still heating`() = refusedIn(ESPRESSO, HEATING)

    @Test fun `erase is refused while steaming`() = refusedIn(STEAM, POURING)

    @Test fun `erase is refused while hot water runs`() = refusedIn(HOT_WATER, POURING)

    @Test fun `erase is refused while flushing`() = refusedIn(FLUSH, POURING)

    @Test
    fun `once the DE1 is done, erase runs`() {
        val vm = build()
        link(vm, De1BleManager.State.READY)
        state(vm, IDLE, 0)
        state(vm, STEAM, POURING)
        vm.eraseAll()
        assertTrue(MainViewModel.ERASE_WHILE_RUNNING in vm.ui.value.userMessages)
        state(vm, IDLE, 0)
        VmHarness.awaitJob("the erase", vm.eraseAll())
        VmHarness.idle()
        assertTrue(MainViewModel.ERASED in vm.ui.value.userMessages)
        assertNull(vm.ui.value.rememberedDe1Address)
    }

    private fun awaitErased(vm: MainViewModel) {
        VmHarness.awaitJob("the erase", vm.eraseAll())
        VmHarness.idle()
        assertTrue(MainViewModel.ERASED in vm.ui.value.userMessages, "${vm.ui.value.userMessages}")
        assertNull(vm.ui.value.rememberedDe1Address)
    }

    /** The core keeps the shot open for a reconnect, which may never come. */
    @Test
    fun `a link lost while pouring doesn't hold erase back`() {
        val vm = build()
        link(vm, De1BleManager.State.READY)
        state(vm, IDLE, 0)
        state(vm, ESPRESSO, POURING)
        link(vm, De1BleManager.State.CONNECTING)
        assertTrue(VmHarness.bridge(vm).disconnectNeedsConfirm(), "control: the core still has the shot")
        awaitErased(vm)
    }

    /** The steam is the hub's: erasing a remote only detaches it. */
    @Test
    fun `a remote erases its own data while its hub steams`() {
        val remoteStore = ViewModelStore()
        val fixture = RemoteFixture(remoteStore)
        try {
            val vm = fixture.start(own = paired)
            VmHarness.idleUntilLinked("the hub's DE1") { vm.ui.value.bleState == De1BleManager.State.READY }
            state(vm, STEAM, POURING)
            assertEquals(coffee.crema.core.MachineState.Steam, vm.ui.value.machineStateName, "control: the hub steams")
            awaitErased(vm)
        } finally {
            VmHarness.end(remoteStore)
            fixture.kill()
        }
    }

    /** The load had read the old settings when Erase was tapped, and put
     *  them back in memory after it: the next save stored them again. */
    @Test
    fun `an erase during the startup load waits for it`() {
        RemoteFixture.writePrefs(paired)
        val prefs = java.io.File(VmHarness.app().filesDir, "prefs.json")
        val read = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val safeFile = coffee.crema.persist.SafeFile
        val previous = safeFile.afterLoad
        safeFile.afterLoad = { file ->
            previous(file)
            if (file == prefs) {
                read.countDown()
                release.await(20, java.util.concurrent.TimeUnit.SECONDS)
            }
        }
        try {
            val vm = VmHarness.build(store)
            VmHarness.idleUntil("the old settings read") { read.count == 0L }
            val erased = vm.eraseAll()
            VmHarness.idle()
            assertFalse(vm.startupLoad.isCompleted, "control: the load is still running")
            release.countDown()
            VmHarness.awaitJob("the erase", erased)
            VmHarness.awaitStartupLoaded(vm)
            assertTrue(MainViewModel.ERASED in vm.ui.value.userMessages)
            assertNull(vm.ui.value.rememberedDe1Address)
            assertEquals("", vm.ui.value.baristaName)
            assertEquals(AppPrefs().devices(), devicesSavedAfter(vm, "Sam Placeholder").devices())
        } finally {
            release.countDown()
            safeFile.afterLoad = previous
        }
    }

    @Test
    fun `leaving before the startup load ends doesn't drop the erase`() = VmHarness.holdingStartupLoad { _ ->
        RemoteFixture.writePrefs(paired)
        val vm = VmHarness.build(store)
        VmHarness.idle()
        val erased = vm.eraseAll()
        store.clear()
        VmHarness.awaitJob("the erase", erased)
        assertFalse(java.io.File(VmHarness.app().filesDir, "prefs.json").exists(), "the stored settings and pairings are gone")
    }

    /** The system's "nearby" dialog is open, the DE1's link paused for it. */
    private fun withNearbySetupOpen(): MainViewModel {
        val vm = build()
        vm.setKeepConnectedScreenOff(true)
        link(vm, De1BleManager.State.READY)
        state(vm, IDLE, 0)
        field<PresenceController>(vm).setUpNearby(explicit = true)
        assertNotNull(vm.ui.value.companionRequest, "control: the setup is open")
        return vm
    }

    @Test
    fun `a nearby setup confirmed after the erase registers nothing`() {
        val vm = withNearbySetupOpen()
        awaitErased(vm)
        assertNull(vm.ui.value.companionRequest)
        val cdm = VmHarness.app().getSystemService(android.companion.CompanionDeviceManager::class.java)
        shadowOf(cdm).addAssociation(DE1)
        vm.onCompanionAssociated(CompanionDevice.DE1, DE1, cdm.myAssociations.single().id)
        VmHarness.idle()
        assertEquals(0, cdm.myAssociations.size)
        assertFalse(field<CompanionCoordinator>(vm).isAssociated(DE1))
        assertEquals(De1BleManager.State.DISCONNECTED, field<ConnectionController>(vm).state.value.de1, "not reconnected")
    }

    @Test
    fun `a nearby setup cancelled after the erase doesn't reconnect the DE1`() {
        val vm = withNearbySetupOpen()
        awaitErased(vm)
        vm.onCompanionSetupEnded("declined or cancelled")
        VmHarness.idle()
        assertEquals(De1BleManager.State.DISCONNECTED, field<ConnectionController>(vm).state.value.de1)
        assertEquals(emptyList(), vm.ui.value.companionDeclined)
    }

    /** The scanner had dropped the want and was about to hand its match over. */
    @Test
    fun `a DE1 found just before the erase isn't connected after it`() {
        val vm = build()
        val connection = field<ConnectionController>(vm)
        val scan = connection.de1Scan
        val found = object : coffee.crema.ble.BleTransport.DeviceHandle {
            override val name = "DE1"
            override val address = DE1
        }
        // The connects asked for, not the link's state: with no Bluetooth here
        // a session fails on its own thread at once, so the state is back at
        // DISCONNECTED before or after it is read.
        val connects = {
            De1BleManager::class.java.getDeclaredField("sessionGen").apply { isAccessible = true }.getInt(field<De1BleManager>(vm))
        }
        awaitErased(vm)
        val before = connects()
        connection.onDe1Found(scan, found)
        assertEquals(before, connects(), "a scan dropped by the erase connects nothing")
        // Control: the scan that is wanted connects.
        connection.onDe1Found(connection.de1Scan, found)
        assertEquals(before + 1, connects())
    }

    /** The update is written over the link an erase would drop. */
    @Test
    fun `erase is refused while a firmware update holds the DE1`() {
        val vm = build()
        VmHarness.bridge(vm).firmwareFlashRestoreEraseHold(1358u, 60_000uL, clock)
        assertTrue(VmHarness.bridge(vm).firmwareLocksWrites(), "control: the update holds the link")
        assertRefused(vm, MainViewModel.ERASE_WHILE_UPDATING)
    }

    private companion object {
        const val DE1 = "AA:BB:CC:DD:EE:01"
        const val CUP = "AA:BB:CC:DD:EE:02"
        const val DOSE = "AA:BB:CC:DD:EE:03"
        const val GRINDER = "AA:BB:CC:DD:EE:04"
        const val GONE = "AA:BB:CC:DD:EE:05"
        const val THERMOMETER = "AA:BB:CC:DD:EE:06"
        const val IDLE = 2
        const val ESPRESSO = 4
        const val STEAM = 5
        const val HOT_WATER = 6
        const val FLUSH = 15
        const val HEATING = 1
        const val POURING = 5
    }
}
