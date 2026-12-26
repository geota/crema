@file:OptIn(kotlin.uuid.ExperimentalUuidApi::class)

package coffee.crema.ble

import kotlinx.coroutines.CoroutineDispatcher
import no.nordicsemi.kotlin.ble.client.android.CentralManager
import no.nordicsemi.kotlin.ble.client.android.mock.mock
import no.nordicsemi.kotlin.ble.client.mock.AddressType
import no.nordicsemi.kotlin.ble.client.mock.GattInterceptor
import no.nordicsemi.kotlin.ble.client.mock.MockPeripheral
import no.nordicsemi.kotlin.ble.client.mock.PeripheralSpec
import no.nordicsemi.kotlin.ble.client.mock.PeripheralSpecEventHandler
import no.nordicsemi.kotlin.ble.client.mock.Proximity
import no.nordicsemi.kotlin.ble.client.mock.ServiceDiscoveryResult
import no.nordicsemi.kotlin.ble.core.CharacteristicProperty
import no.nordicsemi.kotlin.ble.core.LegacyAdvertisingSetParameters
import no.nordicsemi.kotlin.ble.core.Permission
import no.nordicsemi.kotlin.ble.server.WriteResponse
import java.util.UUID
import kotlin.time.Duration.Companion.milliseconds
import kotlin.uuid.Uuid

/**
 * A device on Nordic's simulated radio, for tests of [NordicBleTransport] and
 * of the app over it: the real library, down to Android's Bluetooth calls.
 */
internal class SimulatedDevice(
    val address: String,
    val name: String,
    val service: UUID,
    characteristics: Map<UUID, Set<CharacteristicProperty>>,
) {
    private val handles = mutableMapOf<UUID, Int>()

    /** Its next service discoveries fail. */
    @Volatile var failsDiscovery = false

    /** Called as each service discovery begins. */
    @Volatile var onDiscovery: () -> Unit = {}

    private val events = object : PeripheralSpecEventHandler {
        override fun onServiceDiscoveryRequest(peripheral: MockPeripheral, uuids: List<Uuid>): ServiceDiscoveryResult {
            onDiscovery()
            return if (failsDiscovery) ServiceDiscoveryResult.Failure else ServiceDiscoveryResult.Success
        }
    }

    val spec: PeripheralSpec<String> = PeripheralSpec.simulatePeripheral(
        identifier = address,
        addressType = AddressType.PUBLIC,
        proximity = Proximity.IMMEDIATE,
    ) {
        connectable(name = name, maxAttMtu = 247, eventHandler = events) {
            Service(Uuid.parse(service.toString())) {
                for ((uuid, properties) in characteristics) {
                    handles[uuid] = Characteristic(
                        Uuid.parse(uuid.toString()), properties, setOf(Permission.READ, Permission.WRITE),
                    )
                }
            }
        }
        advertising(parameters = LegacyAdvertisingSetParameters(connectable = true, interval = 100.milliseconds)) {
            CompleteLocalName(name)
        }
    }

    fun characteristic(uuid: UUID) = spec.server.services.value.flatMap { it.characteristics }
        .first { it.uuid == Uuid.parse(uuid.toString()) }

    /** Notify [value], to whoever is subscribed. */
    fun notify(uuid: UUID, value: ByteArray) = spec.simulateValueUpdate(handles.getValue(uuid), value)

    /** Every acknowledged write that reaches it, a subscribe's too. */
    fun onEveryWrite(heard: (List<Byte>) -> Unit) {
        spec.server.interceptor = object : GattInterceptor {
            override suspend fun onWrite(handle: Int, value: ByteArray): WriteResponse? {
                heard(value.toList())
                return super.onWrite(handle, value)
            }
        }
    }

    /** Out of range or switched off: its link is lost. */
    fun leave() {
        spec.simulateProximityChange(Proximity.OUT_OF_RANGE)
        spec.simulateDisconnection()
    }

    fun comeBack() = spec.simulateProximityChange(Proximity.IMMEDIATE)

    companion object {
        val READ = CharacteristicProperty.READ
        val WRITE = CharacteristicProperty.WRITE
        val WRITE_NO_RESPONSE = CharacteristicProperty.WRITE_WITHOUT_RESPONSE
        val NOTIFY = CharacteristicProperty.NOTIFY
        val INDICATE = CharacteristicProperty.INDICATE

        fun uuid16(short: String): UUID = UUID.fromString("0000$short-0000-1000-8000-00805f9b34fb")

        /** The next [NordicBleTransport]s use a radio with only [devices], on
         *  [dispatcher]'s time, until [reset]. */
        fun install(dispatcher: CoroutineDispatcher, vararg devices: SimulatedDevice) {
            NordicBleTransport.TestRadio.current = NordicBleTransport.TestRadio(dispatcher) { scope ->
                CentralManager.mock(scope = scope).apply { simulatePeripherals(devices.map { it.spec }) }
            }
        }

        fun reset() {
            NordicBleTransport.TestRadio.current = null
        }
    }
}
