package dev.swarm.platform

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.text.format.Formatter
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/**
 * Notification channel and builder shared by the foreground service and the
 * plugin commands. The Pause/Resume and Stop actions are plain service
 * intents; the Rust poller observes the resulting state changes and drives the
 * torrent engine. All user-visible prose is composed here from localized
 * string resources using the structured fields from Rust.
 */
object SwarmNotifications {
  const val CHANNEL_ID = "swarm_downloads"
  const val NOTIFICATION_ID = 4201

  const val ACTION_START = "dev.swarm.platform.action.START"
  const val ACTION_PAUSE = "dev.swarm.platform.action.PAUSE"
  const val ACTION_RESUME = "dev.swarm.platform.action.RESUME"
  const val ACTION_STOP = "dev.swarm.platform.action.STOP"

  const val EXTRA_DOWNLOADING = "downloading"
  const val EXTRA_SEEDING = "seeding"
  const val EXTRA_QUEUED = "queued"
  const val EXTRA_PAUSED = "paused"
  const val EXTRA_WAITING_REASON = "waitingReason"
  const val EXTRA_DOWNLOAD_BPS = "downloadBps"
  const val EXTRA_UPLOAD_BPS = "uploadBps"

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

  internal fun statusText(context: Context, snapshot: ForegroundSnapshot): String {
    if (snapshot.paused) {
      return context.getString(R.string.notification_paused)
    }
    if (snapshot.waitingReason.isNotEmpty()) {
      return waitingText(context, snapshot.waitingReason)
    }
    val parts = ArrayList<String>()
    val resources = context.resources
    if (snapshot.downloading > 0) {
      parts.add(
        resources.getQuantityString(
          R.plurals.notification_downloading,
          snapshot.downloading,
          snapshot.downloading,
        ),
      )
    }
    if (snapshot.seeding > 0) {
      parts.add(
        resources.getQuantityString(
          R.plurals.notification_seeding,
          snapshot.seeding,
          snapshot.seeding,
        ),
      )
    }
    if (snapshot.queued > 0) {
      parts.add(
        resources.getQuantityString(
          R.plurals.notification_queued,
          snapshot.queued,
          snapshot.queued,
        ),
      )
    }
    if (snapshot.downloadBps > 0L || snapshot.uploadBps > 0L) {
      parts.add(speedText(context, snapshot.downloadBps, snapshot.uploadBps))
    }
    if (parts.isEmpty()) {
      return context.getString(R.string.notification_default_text)
    }
    return parts.joinToString(context.getString(R.string.notification_separator))
  }

  private fun waitingText(context: Context, reason: String): String =
    context.getString(waitingTextRes(reason))

  /** Maps a scheduler waiting-reason token to its localized string resource. */
  internal fun waitingTextRes(reason: String): Int =
    when (reason) {
      "wifi_only" -> R.string.notification_waiting_wifi
      "battery" -> R.string.notification_waiting_battery
      "low_storage" -> R.string.notification_waiting_low_storage
      "device_idle" -> R.string.notification_waiting_device_idle
      else -> R.string.notification_waiting_other
    }

  private fun speedText(context: Context, downloadBps: Long, uploadBps: Long): String {
    val download = Formatter.formatFileSize(context, downloadBps)
    val upload = Formatter.formatFileSize(context, uploadBps)
    return when {
      downloadBps > 0L && uploadBps > 0L ->
        context.getString(R.string.notification_speed_pair, download, upload)
      downloadBps > 0L -> context.getString(R.string.notification_speed_download, download)
      else -> context.getString(R.string.notification_speed_upload, upload)
    }
  }

  fun build(context: Context, snapshot: ForegroundSnapshot): Notification {
    ensureChannel(context)
    val title = context.getString(R.string.notification_default_title)
    val text = statusText(context, snapshot)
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
