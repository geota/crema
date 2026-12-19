package coffee.crema.ble

import coffee.crema.core.De1SeedRead
import coffee.crema.core.De1Subscription
import coffee.crema.core.NotificationSource
import coffee.crema.core.WriteTarget
import coffee.crema.core.de1ModelSubscriptions
import coffee.crema.core.de1NotificationSource
import coffee.crema.core.de1SeedReads
import coffee.crema.core.de1Subscriptions
import coffee.crema.core.de1Uuids
import coffee.crema.core.de1WriteTargetUuid
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import java.util.UUID

/**
 * DE1 GATT service + characteristic UUIDs.
 *
 * Sourced from the Rust core ([de1Uuids]), **not** hardcoded — so the web and
 * Android shells share ONE map for the DE1's single fixed GATT layout (no
 * cross-shell drift). The core stays **sans-IO**: it only *describes* the
 * layout as data; this object is the thin shell accessor that parses the core's
 * JSON once and hands `java.util.UUID`s to the BLE layer. Writes are addressed
 * via [forWriteTarget], which delegates to the core's single `WriteTarget` →
 * UUID map.
 *
 * (Scales are different — multi-vendor, so the core reports the *connected*
 * scale's UUIDs after identifying it. The DE1 is one fixed device, so its map
 * is static; it lives in the core purely to avoid duplicating it per shell.)
 */
object De1Uuids {
    private val map: coffee.crema.core.De1Uuids =
        Json.decodeFromString(coffee.crema.core.De1Uuids.serializer(), de1Uuids())

    private fun uuid(value: String): UUID = UUID.fromString(value)

    /** The DE1 GATT service (`A000`). Scans filter on this. */
    val SERVICE: UUID = uuid(map.service)

    /** `A00E` StateInfo — 2-byte machine state + substate notify. */
    val STATE_INFO: UUID = uuid(map.stateInfo)

    /** `A00D` ShotSample — the ~4–10 Hz telemetry notify stream. */
    val SHOT_SAMPLE: UUID = uuid(map.shotSample)

    /** `A013` BengleShotSample — the Bengle's own sample, with its wired milk probe ([modelSubscriptions]). */
    val BENGLE_SAMPLE: UUID = uuid(map.bengleSample)

    /** `A011` WaterLevels — tank-level notify. */
    val WATER_LEVELS: UUID = uuid(map.waterLevels)

    /** `A00B` ShotSettings — steam / hot-water settings notify. */
    val SHOT_SETTINGS: UUID = uuid(map.shotSettings)

    /** `A005` ReadFromMMR — MMR read-reply notify. */
    val MMR_READ: UUID = uuid(map.mmrRead)

    /** `A009` FWMapRequest — firmware erase / verify requests and the DE1's
     *  answers (notify + read). Firmware flash only. */
    val FW_MAP_REQUEST: UUID = uuid(map.fwMapRequest)

    /**
     * The DE1 advertises with a name beginning "DE1"; some units advertise
     * "BENGLE". The service-UUID scan already does the real narrowing.
     */
    const val ADVERTISED_NAME_PREFIX: String = "DE1"

    /**
     * The DE1 characteristic to write a core [WriteTarget]'s bytes to —
     * delegates to the core's single `WriteTarget` → UUID map. The shell holds
     * no DE1 UUID literals and no per-target switch of its own.
     */
    fun forWriteTarget(target: WriteTarget): UUID =
        uuid(
            de1WriteTargetUuid(target.string)
                ?: error("No DE1 UUID for write target ${target.string}"),
        )

    /**
     * The connect-time notify subscriptions, in subscribe order (required
     * first) — the core's table, which web's connect program reads too.
     */
    val SUBSCRIPTIONS: List<De1Subscription> by lazy {
        Json.decodeFromString(ListSerializer(De1Subscription.serializer()), de1Subscriptions())
    }

    /**
     * What to subscribe to besides [SUBSCRIPTIONS] once the DE1's model is
     * known — the core's table: a Bengle's own sample, else nothing.
     */
    fun modelSubscriptions(model: UInt): List<De1Subscription> =
        Json.decodeFromString(ListSerializer(De1Subscription.serializer()), de1ModelSubscriptions(model))

    /** The connect-time seed reads, in read order — the core's table. */
    val SEED_READS: List<De1SeedRead> by lazy {
        Json.decodeFromString(ListSerializer(De1SeedRead.serializer()), de1SeedReads())
    }

    /** The core source a DE1 characteristic's bytes feed, or null for one not dispatched. */
    fun sourceFor(characteristic: UUID): NotificationSource? =
        de1NotificationSource(characteristic.toString())
}
