package coffee.crema.ble

import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource

/**
 * The core slot a [ScaleBleManager] feeds (#665): the cup scale under the
 * cup, or the dose scale beside the grinder. Each maps the manager's link to
 * its own core calls and notification sources, so one manager class serves
 * both roles and a scale only ever reaches the slot it was connected to.
 */
enum class ScaleSlot(
    /** The reconnect-timeline device key. */
    val timelineDevice: String,
    val weightSource: NotificationSource,
    val commandSource: NotificationSource,
    val buttonSource: NotificationSource,
    val batterySource: NotificationSource,
    /** Its place in the radio's queue ([LinkScheduler]). */
    val linkRole: LinkRole,
) {
    CUP("Scale", NotificationSource.SCALE_WEIGHT, NotificationSource.SCALE_COMMAND, NotificationSource.SCALE_BUTTON, NotificationSource.SCALE_BATTERY, LinkRole.CUP_SCALE),
    DOSE("Dose scale", NotificationSource.DOSE_SCALE_WEIGHT, NotificationSource.DOSE_SCALE_COMMAND, NotificationSource.DOSE_SCALE_BUTTON, NotificationSource.DOSE_SCALE_BATTERY, LinkRole.DOSE_SCALE),
    ;

    /** Identify the scale with the core into this slot: its label, or null. */
    fun connect(bridge: CremaBridge, advertisedName: String, services: List<String>): String? = when (this) {
        CUP -> bridge.connectScale(advertisedName, services)
        DOSE -> bridge.connectDoseScale(advertisedName, services)
    }

    /** The connected scale's characteristics (`ScaleUuids` JSON), or null. */
    fun uuids(bridge: CremaBridge): String? = when (this) {
        CUP -> bridge.scaleUuids()
        DOSE -> bridge.doseScaleUuids()
    }

    /** Clear the slot on a disconnect: the core's output (the dose follow
     *  going Stale), or null for the cup slot, which returns none. */
    fun disconnect(bridge: CremaBridge): String? = when (this) {
        CUP -> {
            bridge.disconnectScale()
            null
        }
        DOSE -> bridge.disconnectDoseScale()
    }

    /** The link dropped, and the scale will be connected anew: the core's
     *  output (no water follows the shot, #864), or null for the dose slot. */
    fun linkLost(bridge: CremaBridge): String? = when (this) {
        CUP -> bridge.scaleLinkLostForWater()
        DOSE -> null
    }

    /** Report a write's result (the dead-link detector). */
    fun writeResult(bridge: CremaBridge, ok: Boolean): String = when (this) {
        CUP -> bridge.onScaleWriteResult(ok)
        DOSE -> bridge.onDoseScaleWriteResult(ok)
    }
}
