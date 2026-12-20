package com.lenovo.logseqfirst

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.view.View
import android.widget.RemoteViews
import org.json.JSONObject
import java.util.Calendar
import java.util.Locale

/**
 * Home-screen widget with the open tasks of the current graph. The web side sends a snapshot
 * (first rows only, private tasks already masked) whenever tasks change; it is kept in
 * app-private preferences. Labels such as 今天 or 已超时 are worked out when the widget is
 * drawn, so they stay right between app launches. Taps open the task or a new quick note.
 */
object Widget {
  private const val PREFS = "task-widget"
  const val EXTRA_CAPTURE = "quick_capture"
  private val ROWS = listOf(
    Triple(R.id.widget_row0, R.id.widget_text0, R.id.widget_when0),
    Triple(R.id.widget_row1, R.id.widget_text1, R.id.widget_when1),
    Triple(R.id.widget_row2, R.id.widget_text2, R.id.widget_when2),
    Triple(R.id.widget_row3, R.id.widget_text3, R.id.widget_when3),
    Triple(R.id.widget_row4, R.id.widget_text4, R.id.widget_when4),
  )
  private const val INK = 0xFF1C312E.toInt()
  private const val MUTED = 0xFF647873.toInt()
  private const val LATE = 0xFFB3261E.toInt()
  private const val ACCENT = 0xFF007666.toInt()

  @Synchronized
  fun save(context: Context, json: String) {
    JSONObject(json).getJSONArray("items") // reject anything malformed
    context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("snapshot", json).apply()
    update(context)
  }

  fun update(context: Context) {
    val manager = AppWidgetManager.getInstance(context) ?: return
    val ids = manager.getAppWidgetIds(ComponentName(context, TaskWidget::class.java))
    if (ids.isNotEmpty()) manager.updateAppWidget(ids, views(context))
  }

  private fun open(context: Context, code: Int, extras: Intent.() -> Unit): PendingIntent {
    // Own action, so these never match (and overwrite) a reminder notification's intent.
    val intent = Intent(context, MainActivity::class.java).setAction("com.lenovo.logseqfirst.WIDGET")
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
      .apply(extras)
    return PendingIntent.getActivity(context, code, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
  }

  private fun startOfDay(at: Long): Long = Calendar.getInstance().apply {
    timeInMillis = at
    set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
  }.timeInMillis

  /** Short label and whether it is overdue. Date-only deadlines are overdue after their day ends. */
  fun label(whenAt: Long, timed: Boolean, due: Boolean, now: Long): Pair<String, Boolean> {
    val today = startOfDay(now)
    val day = startOfDay(whenAt)
    val late = due && (if (timed) whenAt < now else day < today)
    if (late) return "已超时" to true
    val cal = Calendar.getInstance().apply { timeInMillis = whenAt }
    val time = if (timed) String.format(Locale.ROOT, " %02d:%02d", cal.get(Calendar.HOUR_OF_DAY), cal.get(Calendar.MINUTE)) else ""
    // Rounded, so a daylight-saving day of 23 or 25 hours still counts as one day.
    val date = when (Math.round((day - today) / 86_400_000.0)) {
      0L -> "今天"
      1L -> "明天"
      else -> "${cal.get(Calendar.MONTH) + 1}月${cal.get(Calendar.DAY_OF_MONTH)}日"
    }
    return "$date$time" to false
  }

  private fun views(context: Context): RemoteViews {
    val views = RemoteViews(context.packageName, R.layout.task_widget)
    views.setOnClickPendingIntent(R.id.widget_title, open(context, 1) {})
    views.setOnClickPendingIntent(R.id.widget_add, open(context, 2) { putExtra(EXTRA_CAPTURE, true) })
    val raw = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("snapshot", null)
    val snapshot = try { raw?.let { JSONObject(it) } } catch (_: Exception) { null }
    val items = snapshot?.optJSONArray("items")
    val total = snapshot?.optInt("total") ?: 0
    views.setTextViewText(R.id.widget_title, if (snapshot == null) "待办" else "待办 $total")
    views.setTextViewText(R.id.widget_empty, if (snapshot == null) "打开应用后显示待办" else "没有待办，点 ＋ 记一笔")
    views.setViewVisibility(R.id.widget_empty, if ((items?.length() ?: 0) == 0) View.VISIBLE else View.GONE)
    val now = System.currentTimeMillis()
    ROWS.forEachIndexed { index, (row, text, whenView) ->
      val item = items?.optJSONObject(index)
      if (item == null) {
        views.setViewVisibility(row, View.GONE)
        return@forEachIndexed
      }
      views.setViewVisibility(row, View.VISIBLE)
      val prefix = if (item.optBoolean("doing")) "● " else ""
      views.setTextViewText(text, prefix + item.optString("text"))
      views.setTextColor(text, INK)
      if (item.isNull("when")) {
        views.setViewVisibility(whenView, View.GONE)
      } else {
        val (label, late) = label(item.optLong("when"), item.optBoolean("timed"), item.optBoolean("due"), now)
        views.setViewVisibility(whenView, View.VISIBLE)
        views.setTextViewText(whenView, label)
        views.setTextColor(whenView, if (late) LATE else if (label.startsWith("今天")) ACCENT else MUTED)
      }
      views.setOnClickPendingIntent(row, open(context, 10 + index) {
        putExtra(Reminders.EXTRA_PAGE, item.optLong("page"))
        putExtra(Reminders.EXTRA_BLOCK, item.optLong("block"))
      })
    }
    return views
  }
}

class TaskWidget : AppWidgetProvider() {
  override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
    Widget.update(context)
  }
}
