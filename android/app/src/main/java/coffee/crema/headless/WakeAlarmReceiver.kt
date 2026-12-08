package coffee.crema.headless

import android.app.AlarmManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import coffee.crema.SessionOwner
import coffee.crema.settings.SettingsStore
import coffee.crema.ui.coreJson

/** The exact wake alarm's launch exemption must be used in onReceive, not
 * deferred to a coroutine that may run after Android revokes the exemption. */
class WakeAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        val config = SettingsStore(app, coreJson).committedWakeConfig()
        when (intent.action) {
            WakeAlarms.ACTION_WAKE -> {
                val id = intent.data?.takeIf { it.scheme == "crema-wake" }?.schemeSpecificPart ?: return
                val receipt = WakeAlarms.receive(app, id, config) ?: return
                val owner = app as? SessionOwner ?: return
                owner.startWindow(WindowReason.ScheduledWake(receipt.instant.occurrenceLocalMs, receipt))
            }
            Intent.ACTION_TIME_CHANGED, Intent.ACTION_TIMEZONE_CHANGED ->
                WakeAlarms.committed(app, config, force = true, clockChanged = true)
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED,
            AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED ->
                WakeAlarms.committed(app, config, force = true)
        }
    }
}
