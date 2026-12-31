package dev.swarm.platform

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import android.os.Environment
import android.os.PowerManager
import android.os.StatFs
import android.util.Log
import android.webkit.WebView
import androidx.core.content.ContextCompat
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.savedstate.SavedStateRegistryOwner
import app.tauri.Logger
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONArray
import org.json.JSONObject

@InvokeArg
internal class ForegroundArgs {
  var downloading: Int = 0
  var seeding: Int = 0
  var queued: Int = 0
  var paused: Boolean = false
  var waitingReason: String? = null
  var downloadBps: Long = 0L
  var uploadBps: Long = 0L
}

@InvokeArg
internal class SecretKeyArgs {
  var key: String = ""
}

@InvokeArg
internal class SecretSetArgs {
  var key: String = ""
  var value: String = ""
}

@InvokeArg
internal class LogErrorArgs {
  var message: String = ""
}

/**
 * Native half of `tauri-plugin-platform-android`.
 *
 * Every command is called from Rust through `PluginHandle::run_mobile_plugin_async`;
 * none of them is reachable from the webview. The foreground service keeps the
 * process alive, while torrent logic stays in Rust and reacts to the snapshot
 * returned by `getServiceState`.
 */
@TauriPlugin(
  permissions = [
    Permission(strings = ["android.permission.POST_NOTIFICATIONS"], alias = "postNotification"),
    Permission(strings = ["android.permission.ACCESS_LOCAL_NETWORK"], alias = "localNetwork"),
  ],
)
class PlatformPlugin(private val activity: Activity) : Plugin(activity) {
  override fun load(webView: WebView) {
    super.load(webView)
    val app = activity.applicationContext
    SwarmNetworkMonitor.register(app) {
      SwarmTransferLocks.sync(app, SwarmForegroundState.snapshot())
    }
    SwarmExternalIntents.attach(app)
    // Capture the launching intent once per process; Tauri loads the plugin
    // on the main thread while the activity is being created. A recreated
    // activity after process death still carries the original intent, so the
    // saved-state sentinel suppresses replaying it as a new external request.
    val restored = SwarmLaunchState.consumeRestored(activity as? SavedStateRegistryOwner)
    SwarmExternalIntents.captureCold(activity.intent, restored)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    // Warm intents arrive before onResume; parsing runs on a background thread.
    SwarmExternalIntents.submit(intent)
  }

  @Command
  fun getStorageInfo(invoke: Invoke) {
    val external = activity.getExternalFilesDir(null)
    val internalStat = StatFs(activity.filesDir.absolutePath)
    val externalStat = external?.let { StatFs(it.absolutePath) }
    val externalDirs = JSONArray()
    activity.getExternalFilesDirs(null).forEach { dir ->
      if (dir != null) externalDirs.put(dir.absolutePath)
    }
    val result = JSObject()
    result.put("platform", "android")
    result.put("appSpecificExternalDir", external?.absolutePath ?: JSONObject.NULL)
    result.put("internalFilesDir", activity.filesDir.absolutePath)
    result.put("internalCacheDir", activity.cacheDir.absolutePath)
    result.put("externalStorageState", Environment.getExternalStorageState())
    result.put("externalStorageEmulated", Environment.isExternalStorageEmulated())
    result.put("externalFilesDirs", externalDirs)
    result.put("internalAvailableBytes", internalStat.availableBytes)
    result.put("internalTotalBytes", internalStat.totalBytes)
    result.put("externalAvailableBytes", externalStat?.availableBytes ?: JSONObject.NULL)
    result.put("externalTotalBytes", externalStat?.totalBytes ?: JSONObject.NULL)
    invoke.resolve(result)
  }

  @Command
  fun getDeviceInfo(invoke: Invoke) {
    val result = JSObject()
    result.put("apiLevel", Build.VERSION.SDK_INT)
    result.put("model", Build.MODEL ?: "")
    result.put("manufacturer", Build.MANUFACTURER ?: "")
    result.put("device", Build.DEVICE ?: "")
    result.put("release", Build.VERSION.RELEASE ?: "")
    invoke.resolve(result)
  }

  @Command
  fun getLaunchConfig(invoke: Invoke) {
    // Launch extras are a cold-start mechanism: the activity is singleTask, so
    // the original intent stays fixed for the lifetime of the process.
    val intent = activity.intent
    val extras = intent?.extras
    val url = (extras?.get(EXTRA_URL) as? String) ?: ""
    val autoStart = (extras?.get(EXTRA_AUTO_START) as? Boolean) ?: false
    val rateLimitBps = (extras?.get(EXTRA_RATE_LIMIT_BPS) as? Number)?.toLong() ?: 0L
    val wifiOnly = (extras?.get(EXTRA_WIFI_ONLY) as? Boolean) ?: false
    val result = JSObject()
    result.put("action", intent?.action ?: "")
    result.put("hasExtras", url.isNotEmpty() || autoStart || rateLimitBps > 0L || wifiOnly)
    result.put("url", url)
    result.put("autoStart", autoStart)
    result.put("rateLimitBps", rateLimitBps)
    result.put("wifiOnly", wifiOnly)
    invoke.resolve(result)
  }

  /**
   * Drains external sources (`magnet:` links, shared magnet text, shared
   * `.torrent` files) that finished parsing since the last call. The shell
   * polls this while the activity is alive and after each resume.
   */
  @Command
  fun takeExternalIntents(invoke: Invoke) {
    try {
      val result = JSObject()
      result.put("intents", SwarmExternalIntents.take())
      invoke.resolve(result)
    } catch (e: Exception) {
      invoke.reject("INTAKE_FAILED", "INTAKE_FAILED")
    }
  }

  @Command
  fun getNetworkStatus(invoke: Invoke) {
    invoke.resolve(SwarmNetworkMonitor.current(activity).toJSObject())
  }

  @Command
  fun getBatteryStatus(invoke: Invoke) {
    val context = activity.applicationContext
    val batteryIntent = try {
      context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    } catch (e: RuntimeException) {
      null
    }
    val level = batteryIntent?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
    val scale = batteryIntent?.getIntExtra(BatteryManager.EXTRA_SCALE, -1) ?: -1
    val status = batteryIntent?.getIntExtra(BatteryManager.EXTRA_STATUS, -1) ?: -1
    val percent =
      if (level >= 0 && scale > 0) {
        ((level * 100L + scale / 2L) / scale).toInt().coerceIn(0, 100)
      } else {
        null
      }
    val charging =
      status == BatteryManager.BATTERY_STATUS_CHARGING ||
        status == BatteryManager.BATTERY_STATUS_FULL
    val power = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
    val saver = power?.isPowerSaveMode ?: false
    val deviceIdle = power?.isDeviceIdleMode ?: false
    val result = JSObject()
    result.put("percent", percent ?: JSONObject.NULL)
    result.put("charging", charging)
    result.put("saver", saver)
    result.put("deviceIdle", deviceIdle)
    invoke.resolve(result)
  }

  @Command
  fun getDynamicColor(invoke: Invoke) {
    // Material You system roles (Android 14+); older releases report
    // unavailable so the UI keeps the seed palette.
    invoke.resolve(SwarmDynamicColor.read(activity))
  }

  @Command
  fun getSafeAreaInsets(invoke: Invoke) {
    // Edge-to-edge drawing (enabled in MainActivity) puts the webview under the
    // system bars and display cutout. Report the combined insets in CSS pixels
    // (dp) so the UI can pad its own bars without relying on WebView support
    // for env(safe-area-inset-*).
    val density = activity.resources.displayMetrics.density.takeIf { it > 0f } ?: 1f
    val decor = activity.window?.decorView
    val rootInsets = decor?.let { ViewCompat.getRootWindowInsets(it) }
    val bars =
      rootInsets?.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
      ) ?: Insets.NONE
    val result = JSObject()
    result.put("top", bars.top.toDouble() / density.toDouble())
    result.put("right", bars.right.toDouble() / density.toDouble())
    result.put("bottom", bars.bottom.toDouble() / density.toDouble())
    result.put("left", bars.left.toDouble() / density.toDouble())
    invoke.resolve(result)
  }

  @Command
  fun getSecret(invoke: Invoke) {
    val key = try {
      invoke.parseArgs(SecretKeyArgs::class.java).key
    } catch (e: Exception) {
      invoke.reject("INVALID_KEY", "INVALID_KEY")
      return
    }
    try {
      val value = SwarmSecrets.get(activity, key)
      val result = JSObject()
      result.put("value", value ?: JSONObject.NULL)
      invoke.resolve(result)
    } catch (e: SecretException) {
      invoke.reject(e.code, e.code)
    } catch (e: Exception) {
      Logger.warn(Logger.tags("PlatformPlugin"), "secret read failed")
      invoke.reject("SECRET_IO", "SECRET_IO")
    }
  }

  @Command
  fun setSecret(invoke: Invoke) {
    val args = try {
      invoke.parseArgs(SecretSetArgs::class.java)
    } catch (e: Exception) {
      invoke.reject("INVALID_VALUE", "INVALID_VALUE")
      return
    }
    try {
      SwarmSecrets.set(activity, args.key, args.value)
      invoke.resolve(JSObject())
    } catch (e: SecretException) {
      invoke.reject(e.code, e.code)
    } catch (e: Exception) {
      Logger.warn(Logger.tags("PlatformPlugin"), "secret write failed")
      invoke.reject("SECRET_IO", "SECRET_IO")
    }
  }

  @Command
  fun deleteSecret(invoke: Invoke) {
    val key = try {
      invoke.parseArgs(SecretKeyArgs::class.java).key
    } catch (e: Exception) {
      invoke.reject("INVALID_KEY", "INVALID_KEY")
      return
    }
    try {
      SwarmSecrets.delete(activity, key)
      invoke.resolve(JSObject())
    } catch (e: SecretException) {
      invoke.reject(e.code, e.code)
    } catch (e: Exception) {
      Logger.warn(Logger.tags("PlatformPlugin"), "secret delete failed")
      invoke.reject("SECRET_IO", "SECRET_IO")
    }
  }

  @Command
  fun logError(invoke: Invoke) {
    val message = try {
      invoke.parseArgs(LogErrorArgs::class.java).message
    } catch (e: Exception) {
      ""
    }
    Log.e("Swarm", message.take(2000))
    invoke.resolve(JSObject())
  }

  @Command
  fun getServiceState(invoke: Invoke) {
    invoke.resolve(SwarmForegroundState.snapshot().toJSObject())
  }

  @Command
  fun startForeground(invoke: Invoke) {
    val args = invoke.parseArgs(ForegroundArgs::class.java)
    val intent = Intent(activity, SwarmForegroundService::class.java).apply {
      action = SwarmNotifications.ACTION_START
      putExtra(SwarmNotifications.EXTRA_DOWNLOADING, args.downloading)
      putExtra(SwarmNotifications.EXTRA_SEEDING, args.seeding)
      putExtra(SwarmNotifications.EXTRA_QUEUED, args.queued)
      putExtra(SwarmNotifications.EXTRA_PAUSED, args.paused)
      putExtra(SwarmNotifications.EXTRA_WAITING_REASON, args.waitingReason ?: "")
      putExtra(SwarmNotifications.EXTRA_DOWNLOAD_BPS, args.downloadBps)
      putExtra(SwarmNotifications.EXTRA_UPLOAD_BPS, args.uploadBps)
    }
    try {
      ContextCompat.startForegroundService(activity, intent)
    } catch (e: Exception) {
      invoke.reject(e.message ?: "failed to request the foreground service", "START_FAILED", e)
      return
    }
    invoke.resolve(SwarmForegroundState.snapshot().toJSObject())
  }

  @Command
  fun updateForeground(invoke: Invoke) {
    val args = invoke.parseArgs(ForegroundArgs::class.java)
    // Update the snapshot and re-post the notification directly. The service
    // process owns the same state object, so no background startService call is
    // needed (and none would be allowed while the app is in the background).
    val snapshot = SwarmForegroundState.update { current ->
      if (!current.running) {
        current
      } else {
        current.copy(
          paused = args.paused,
          downloading = args.downloading,
          seeding = args.seeding,
          queued = args.queued,
          waitingReason = args.waitingReason ?: "",
          downloadBps = args.downloadBps,
          uploadBps = args.uploadBps,
          updatedAtMs = System.currentTimeMillis(),
        )
      }
    }
    if (!snapshot.running) {
      invoke.reject("the foreground service is not running", "SERVICE_NOT_RUNNING")
      return
    }
    SwarmTransferLocks.sync(activity.applicationContext, snapshot)
    try {
      SwarmNotifications.notify(activity, snapshot)
    } catch (e: SecurityException) {
      invoke.reject(e.message ?: "the system refused the notification update", "UPDATE_REJECTED", e)
      return
    }
    invoke.resolve(snapshot.toJSObject())
  }

  @Command
  fun stopForeground(invoke: Invoke) {
    val stopped = activity.stopService(Intent(activity, SwarmForegroundService::class.java))
    if (stopped) {
      SwarmForegroundState.update { current ->
        current.copy(
          running = false,
          lastAction = "stop",
          actionSeq = current.actionSeq + 1,
          stopCount = current.stopCount + 1,
          updatedAtMs = System.currentTimeMillis(),
        )
      }
    }
    val snapshot = SwarmForegroundState.snapshot()
    SwarmTransferLocks.sync(activity.applicationContext, snapshot)
    invoke.resolve(snapshot.toJSObject())
  }

  private companion object {
    const val EXTRA_URL = "swarm_hello_url"
    const val EXTRA_AUTO_START = "swarm_auto_start"
    const val EXTRA_RATE_LIMIT_BPS = "swarm_rate_limit_bps"
    const val EXTRA_WIFI_ONLY = "swarm_wifi_only"
  }
}
