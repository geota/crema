package coffee.crema.widget

import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import coffee.crema.ProcessScope
import kotlinx.coroutines.launch

/** The widget's broadcasts (#824): the system's, and its own redraw alarm. Not exported. */
class CremaWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = CremaWidget()

    override fun onReceive(context: Context, intent: Intent) {
        WidgetStore.checkPlaced(context)
        if (intent.action != ACTION_REDRAW) {
            super.onReceive(context, intent)
            return
        }
        val pending = goAsync()
        ProcessScope.io.launch {
            try {
                WidgetStore.redraw(context.applicationContext)
            } finally {
                pending?.finish()
            }
        }
    }

    override fun onUpdate(context: Context, appWidgetManager: AppWidgetManager, appWidgetIds: IntArray) {
        // A drawing still composed from before is redrawn too: its age moved on.
        ProcessScope.io.launch { WidgetStore.prepare(context.applicationContext) }
        super.onUpdate(context, appWidgetManager, appWidgetIds)
    }

    companion object {
        const val ACTION_REDRAW = "coffee.crema.widget.REDRAW"
    }
}
