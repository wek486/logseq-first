package com.lenovo.logseqfirst

import android.Manifest
import android.app.AlarmManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject

/**
 * Task reminders. The web side computes the upcoming notifications of the open graph and
 * hands the whole list over; it is kept in app-private preferences. Only the earliest one
 * has a system alarm. When it fires, everything due is posted once (by key) and the next
 * alarm is set. Reboots, app updates and clock changes re-arm it.
 */
object Reminders {
  private const val PREFS = "task-reminders"
  private const val CHANNEL = "task-reminders"
  const val EXTRA_PAGE = "task_page"
  const val EXTRA_BLOCK = "task_block"
  private const val KEEP_POSTED = 3L * 24 * 3600 * 1000

  @Synchronized
  fun replace(context: Context, json: String) {
    JSONArray(json) // reject anything that is not a list
    context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("alarms", json).apply()
    run(context)
  }

  fun notificationsOn(context: Context) = NotificationManagerCompat.from(context).areNotificationsEnabled() &&
    (Build.VERSION.SDK_INT < 33 || ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)

  fun exactAllowed(context: Context) = Build.VERSION.SDK_INT < 31 ||
    context.getSystemService(AlarmManager::class.java).canScheduleExactAlarms()

  @Synchronized
  fun run(context: Context) {
    val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val alarms = try { JSONArray(prefs.getString("alarms", "[]")) } catch (_: Exception) { JSONArray() }
    val posted = try { JSONObject(prefs.getString("posted", "{}")) } catch (_: Exception) { JSONObject() }
    val now = System.currentTimeMillis()
    posted.keys().asSequence().toList().forEach { if (now - posted.optLong(it) > KEEP_POSTED) posted.remove(it) }
    var next = Long.MAX_VALUE
    for (i in 0 until alarms.length()) {
      val alarm = alarms.optJSONObject(i) ?: continue
      val at = alarm.optLong("at")
      val key = alarm.optString("key")
      if (key.isEmpty() || posted.has(key)) continue
      if (at <= now + 30_000) {
        post(context, alarm)
        posted.put(key, now)
      } else if (at < next) {
        next = at
      }
    }
    prefs.edit().putString("posted", posted.toString()).apply()
    arm(context, next)
    // Alarms fire around deadlines, boots and clock changes: redraw the widget's labels too.
    Widget.update(context)
  }

  private fun post(context: Context, alarm: JSONObject) {
    if (!notificationsOn(context)) return
    val manager = context.getSystemService(NotificationManager::class.java)
    if (manager.getNotificationChannel(CHANNEL) == null) {
      manager.createNotificationChannel(NotificationChannel(CHANNEL, "任务提醒", NotificationManager.IMPORTANCE_HIGH)
        .apply { description = "任务截止前和到期时的提醒" })
    }
    val key = alarm.optString("key")
    val open = Intent(context, MainActivity::class.java)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
      .putExtra(EXTRA_PAGE, alarm.optLong("page"))
      .putExtra(EXTRA_BLOCK, alarm.optLong("block"))
    val tap = PendingIntent.getActivity(context, key.hashCode(), open,
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    // The lock screen only shows that there is a reminder, not the task text.
    val hidden = NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(R.drawable.ic_task_reminder).setContentTitle("任务提醒").setContentText(alarm.optString("text")).build()
    val notification = NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(R.drawable.ic_task_reminder)
      .setContentTitle(alarm.optString("title"))
      .setContentText(alarm.optString("text"))
      .setCategory(NotificationCompat.CATEGORY_REMINDER)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setPublicVersion(hidden)
      .setWhen(alarm.optLong("at")).setShowWhen(true)
      .setContentIntent(tap)
      .setAutoCancel(true)
      .build()
    try {
      NotificationManagerCompat.from(context).notify(key.hashCode(), notification)
    } catch (_: SecurityException) {
    }
  }

  private fun arm(context: Context, at: Long) {
    val manager = context.getSystemService(AlarmManager::class.java)
    val fire = PendingIntent.getBroadcast(context, 0,
      Intent(context, ReminderReceiver::class.java).setAction(ReminderReceiver.FIRE),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    if (at == Long.MAX_VALUE) return manager.cancel(fire)
    // Without the exact-alarm permission the system may deliver it a few minutes late.
    if (exactAllowed(context)) manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, fire)
    else manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, fire)
  }
}

class ReminderReceiver : BroadcastReceiver() {
  companion object {
    const val FIRE = "com.lenovo.logseqfirst.TASK_REMINDER"
  }

  override fun onReceive(context: Context, intent: Intent) {
    Reminders.run(context)
  }
}
