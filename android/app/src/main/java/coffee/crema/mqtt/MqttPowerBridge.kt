package coffee.crema.mqtt

import coffee.crema.core.CremaBridge
import coffee.crema.ui.CoreLane

/**
 * [MqttPowerCore] on the app's bridge. The wake is unattended: a hub can send
 * it with nobody home, so with "Sleep after" set to Never the core still
 * sleeps the DE1 after its cap.
 */
internal class MqttPowerBridge(private val bridge: CremaBridge, private val log: (String) -> Unit) : MqttPowerCore {
    override fun wake(nowMs: Long) = bridge.headlessWake(nowMs.toULong(), true, null)

    override fun askSleep(nowMs: Long) = bridge.askHeadlessSleep(nowMs.toULong(), null)

    override fun admitSleep(intent: UInt, token: String, nowMs: Long) = bridge.admitHeadlessSleep(intent, token, nowMs.toULong())

    override fun acceptSleep(token: String, nowMs: Long) = bridge.acceptHeadlessSleep(token, nowMs.toULong())

    override fun cancel(intent: UInt) {
        runCatching { bridge.cancelPower(intent) }.onFailure { log("MQTT: couldn't withdraw a power request (${CoreLane.failureLabel(it)})") }
    }
}
