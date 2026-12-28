package dev.swarm.platform

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/**
 * Notification channel and builder shared by the foreground service and the
 * plugin commands. The Pause/Resume and Stop actions are plain service
 * intents; the Rust poller observes the resulting state changes and drives the
 * torrent engine.
 */
object SwarmNotifications {
  const val CHANNEL_ID = "swarm_downloads"
  const val NOTIFICATION_ID = 4201

  const val ACTION_START = "dev.swarm.platform.action.START"
  const val ACTION_PAUSE = "dev.swarm.platform.action.PAUSE"
  const val ACTION_RESUME = "dev.swarm.platform.action.RESUME"
  const val ACTION_STOP = "dev.swarm.platform.action.STOP"

  const val EXTRA_TITLE = "title"
  const val EXTRA_TEXT = "text"
  const val EXTRA_PAUSED = "paused"

  private const val REQUEST_CONTENT = 1
  private const val REQUEST_PAUSE = 2
  private const val REQUEST_RESUME = 3
  private const val REQUEST_STOP = 4

  fun ensureChannel(context: Context) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    if (manager.getNotificationChannel(CHANNEL_ID) != null) return
    val channel = NotificationChannel(
      CHANNEL_ID,
      context.getString(R.string.notification_channel_name),
      NotificationManager.IMPORTANCE_LOW,
    ).apply {
      description = context.getString(R.string.notification_channel_description)
      setShowBadge(false)
    }
    manager.createNotificationChannel(channel)
  }

  private fun servicePendingIntent(context: Context, action: String, requestCode: Int): PendingIntent {
    val intent = Intent(context, SwarmForegroundService::class.java).setAction(action)
    return PendingIntent.getService(
      context,
      requestCode,
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
  }

  private fun contentPendingIntent(context: Context): PendingIntent? {
    val intent = context.packageManager.getLaunchIntentForPackage(context.packageName) ?: return null
    intent.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
    return PendingIntent.getActivity(
      context,
      REQUEST_CONTENT,
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
  }

  fun build(context: Context, snapshot: ForegroundSnapshot): Notification {
    ensureChannel(context)
    val title = snapshot.title.ifBlank { context.getString(R.string.notification_default_title) }
    val text = snapshot.text.ifBlank { context.getString(R.string.notification_default_text) }
    val builder = NotificationCompat.Builder(context, CHANNEL_ID)
      .setSmallIcon(R.drawable.ic_stat_swarm)
      .setContentTitle(title)
      .setContentText(text)
      .setStyle(NotificationCompat.BigTextStyle().bigText(text))
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setShowWhen(false)
      .setCategory(NotificationCompat.CATEGORY_PROGRESS)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
    contentPendingIntent(context)?.let { builder.setContentIntent(it) }
    if (snapshot.paused) {
      builder.addAction(
        0,
        context.getString(R.string.action_resume),
        servicePendingIntent(context, ACTION_RESUME, REQUEST_RESUME),
      )
    } else {
      builder.addAction(
        0,
        context.getString(R.string.action_pause),
        servicePendingIntent(context, ACTION_PAUSE, REQUEST_PAUSE),
      )
    }
    builder.addAction(
      0,
      context.getString(R.string.action_stop),
      servicePendingIntent(context, ACTION_STOP, REQUEST_STOP),
    )
    return builder.build()
  }

  fun notificationsAllowed(context: Context): Boolean {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      return ContextCompat.checkSelfPermission(
        context,
        android.Manifest.permission.POST_NOTIFICATIONS,
      ) == PackageManager.PERMISSION_GRANTED
    }
    return NotificationManagerCompat.from(context).areNotificationsEnabled()
  }

  fun notify(context: Context, snapshot: ForegroundSnapshot) {
    if (!notificationsAllowed(context)) return
    NotificationManagerCompat.from(context).notify(NOTIFICATION_ID, build(context, snapshot))
  }
}
