package dev.swarm.platform

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.ServiceCompat
import app.tauri.Logger

/**
 * Foreground service of type `dataSync` that keeps the download process alive
 * while the screen is off or the activity is in the background.
 *
 * The service owns only the notification, transfer wake locks, and a small
 * state snapshot; all torrent logic stays in Rust, which reconciles against
 * [SwarmForegroundState].
 */
class SwarmForegroundService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val action = intent?.action ?: SwarmNotifications.ACTION_START
    when (action) {
      SwarmNotifications.ACTION_START -> handleStart(intent)
      SwarmNotifications.ACTION_PAUSE -> setPaused(true, "pause")
      SwarmNotifications.ACTION_RESUME -> setPaused(false, "resume")
      SwarmNotifications.ACTION_STOP -> handleStop()
      else -> Logger.warn("SwarmForegroundService: ignoring unknown action $action")
    }
    return START_NOT_STICKY
  }

  private fun handleStart(intent: Intent?) {
    val downloading = intent?.getIntExtra(SwarmNotifications.EXTRA_DOWNLOADING, 0) ?: 0
    val seeding = intent?.getIntExtra(SwarmNotifications.EXTRA_SEEDING, 0) ?: 0
    val queued = intent?.getIntExtra(SwarmNotifications.EXTRA_QUEUED, 0) ?: 0
    val paused = intent?.getBooleanExtra(SwarmNotifications.EXTRA_PAUSED, false) ?: false
    val waitingReason =
      intent?.getStringExtra(SwarmNotifications.EXTRA_WAITING_REASON).orEmpty()
    val downloadBps =
      intent?.getLongExtra(SwarmNotifications.EXTRA_DOWNLOAD_BPS, 0L) ?: 0L
    val uploadBps = intent?.getLongExtra(SwarmNotifications.EXTRA_UPLOAD_BPS, 0L) ?: 0L
    val now = System.currentTimeMillis()
    val snapshot = SwarmForegroundState.update { current ->
      current.copy(
        running = true,
        paused = paused,
        startedAtMs = now,
        lastAction = "start",
        actionSeq = current.actionSeq + 1,
        startCount = current.startCount + 1,
        timedOut = false,
        lastStartError = "",
        downloading = downloading,
        seeding = seeding,
        queued = queued,
        waitingReason = waitingReason,
        downloadBps = downloadBps,
        uploadBps = uploadBps,
        updatedAtMs = now,
      )
    }
    try {
      SwarmNotifications.ensureChannel(this)
      val notification = SwarmNotifications.build(this, snapshot)
      ServiceCompat.startForeground(
        this,
        SwarmNotifications.NOTIFICATION_ID,
        notification,
        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
      )
      SwarmTransferLocks.sync(applicationContext, snapshot)
    } catch (e: Exception) {
      // Covers SecurityException (missing permission or type) and
      // ForegroundServiceStartNotAllowedException (background start, exhausted
      // dataSync budget). Record the reason for Rust and stop immediately.
      val failed = SwarmForegroundState.update { current ->
        current.copy(
          running = false,
          lastStartError = (e.javaClass.simpleName + ": " + (e.message ?: "")).trim(),
          updatedAtMs = System.currentTimeMillis(),
        )
      }
      SwarmTransferLocks.sync(applicationContext, failed)
      Logger.error(Logger.tags("SwarmForegroundService"), "failed to enter the foreground", e)
      stopSelf()
    }
  }

  private fun setPaused(paused: Boolean, action: String) {
    val snapshot = SwarmForegroundState.update { current ->
      if (!current.running) {
        current
      } else {
        current.copy(
          paused = paused,
          lastAction = action,
          actionSeq = current.actionSeq + 1,
          updatedAtMs = System.currentTimeMillis(),
        )
      }
    }
    SwarmTransferLocks.sync(applicationContext, snapshot)
    if (snapshot.running) {
      try {
        SwarmNotifications.notify(this, snapshot)
      } catch (e: SecurityException) {
        Logger.warn(Logger.tags("SwarmForegroundService"), "notification update was rejected")
      }
    }
  }

  private fun handleStop() {
    val snapshot = SwarmForegroundState.update { current ->
      current.copy(
        running = false,
        lastAction = "stop",
        actionSeq = current.actionSeq + 1,
        stopCount = current.stopCount + 1,
        updatedAtMs = System.currentTimeMillis(),
      )
    }
    SwarmTransferLocks.sync(applicationContext, snapshot)
    ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
    stopSelf()
  }

  override fun onDestroy() {
    val snapshot = SwarmForegroundState.update { current ->
      current.copy(
        running = false,
        destroyedCount = current.destroyedCount + 1,
        updatedAtMs = System.currentTimeMillis(),
      )
    }
    SwarmTransferLocks.sync(applicationContext, snapshot)
    super.onDestroy()
  }

  override fun onTimeout(startId: Int, fgsType: Int) {
    // Android 15+ (API 35+): the dataSync budget (6 h per 24 h in the
    // background) is exhausted. The system gives us a few seconds to stop.
    SwarmForegroundState.recordTimeout()
    SwarmTransferLocks.sync(applicationContext, SwarmForegroundState.snapshot())
    ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
    stopSelf(startId)
    super.onTimeout(startId, fgsType)
  }
}
