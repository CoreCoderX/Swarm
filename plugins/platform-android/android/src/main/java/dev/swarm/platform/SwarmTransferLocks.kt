package dev.swarm.platform

import android.annotation.SuppressLint
import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import app.tauri.Logger

/**
 * Transfer wake locks held only while the foreground service is actively
 * moving data.
 *
 * A partial wake lock keeps the CPU servicing peer sockets while the screen is
 * off. A Wi-Fi lock is held additionally only while Wi-Fi is the active
 * transport so the radio does not idle between pieces; it is never taken on
 * cellular or when transfers are paused or waiting on a restriction. Both locks
 * are released on pause, stop, timeout, destroy, and whenever no active or
 * queued work remains.
 */
internal object SwarmTransferLocks {
  private const val LOCK_TAG = "dev.swarm:transfer"

  private var wakeLock: PowerManager.WakeLock? = null
  private var wifiLock: WifiManager.WifiLock? = null

  @Synchronized
  fun sync(context: Context, snapshot: ForegroundSnapshot) {
    val app = context.applicationContext
    val hasWork =
      snapshot.downloading > 0 || snapshot.seeding > 0 || snapshot.queued > 0
    val active = snapshot.running && !snapshot.paused && snapshot.waitingReason.isEmpty() && hasWork
    val network = SwarmNetworkMonitor.current(app)
    if (active) {
      acquireWakeLock(app)
    } else {
      releaseWakeLock()
    }
    if (active && network.transport == "wifi") {
      acquireWifiLock(app)
    } else {
      releaseWifiLock()
    }
  }

  @SuppressLint("WakelockTimeout")
  private fun acquireWakeLock(context: Context) {
    if (wakeLock?.isHeld == true) return
    val power = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
    if (power == null) {
      Logger.warn(Logger.tags("SwarmTransferLocks"), "PowerManager unavailable")
      return
    }
    val lock =
      wakeLock
        ?: power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, LOCK_TAG).apply {
          setReferenceCounted(false)
        }
    wakeLock = lock
    try {
      lock.acquire()
    } catch (e: SecurityException) {
      wakeLock = null
      Logger.warn(Logger.tags("SwarmTransferLocks"), "wake lock permission denied")
    }
  }

  private fun releaseWakeLock() {
    val lock = wakeLock ?: return
    try {
      if (lock.isHeld) lock.release()
    } catch (e: RuntimeException) {
      Logger.warn(Logger.tags("SwarmTransferLocks"), "wake lock release failed")
    }
  }

  @Suppress("DEPRECATION")
  private fun acquireWifiLock(context: Context) {
    if (wifiLock?.isHeld == true) return
    val wifi = context.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    if (wifi == null) {
      Logger.warn(Logger.tags("SwarmTransferLocks"), "WifiManager unavailable")
      return
    }
    val mode =
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        WifiManager.WIFI_MODE_FULL_LOW_LATENCY
      } else {
        WifiManager.WIFI_MODE_FULL_HIGH_PERF
      }
    val lock =
      wifiLock
        ?: wifi.createWifiLock(mode, LOCK_TAG).apply {
          setReferenceCounted(false)
        }
    wifiLock = lock
    try {
      lock.acquire()
    } catch (e: SecurityException) {
      wifiLock = null
      Logger.warn(Logger.tags("SwarmTransferLocks"), "Wi-Fi lock permission denied")
    }
  }

  private fun releaseWifiLock() {
    val lock = wifiLock ?: return
    try {
      if (lock.isHeld) lock.release()
    } catch (e: RuntimeException) {
      Logger.warn(Logger.tags("SwarmTransferLocks"), "Wi-Fi lock release failed")
    }
  }
}
