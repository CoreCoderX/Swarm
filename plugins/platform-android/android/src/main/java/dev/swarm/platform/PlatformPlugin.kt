package dev.swarm.platform

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Environment
import android.os.StatFs
import androidx.core.content.ContextCompat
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
  var title: String? = null
  var text: String? = null
  var paused: Boolean = false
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

  @Command
  fun getNetworkStatus(invoke: Invoke) {
    val connectivity = activity.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    val capabilities = connectivity.activeNetwork?.let { connectivity.getNetworkCapabilities(it) }
    val transports = ArrayList<String>()
    if (capabilities != null) {
      if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) transports.add("wifi")
      if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) transports.add("ethernet")
      if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) transports.add("vpn")
      if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) transports.add("cellular")
      if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH)) transports.add("bluetooth")
      if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_USB)) transports.add("usb")
    }
    val primary = when {
      capabilities == null -> "none"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> "vpn"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH) -> "bluetooth"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_USB) -> "usb"
      else -> "other"
    }
    val result = JSObject()
    result.put(
      "connected",
      capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) ?: false,
    )
    result.put("transport", primary)
    result.put(
      "validated",
      capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) ?: false,
    )
    result.put("metered", connectivity.isActiveNetworkMetered)
    result.put(
      "vpnActive",
      capabilities?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) ?: false,
    )
    result.put("availableTransports", JSONArray(transports))
    invoke.resolve(result)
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
      putExtra(SwarmNotifications.EXTRA_TITLE, args.title ?: "")
      putExtra(SwarmNotifications.EXTRA_TEXT, args.text ?: "")
      putExtra(SwarmNotifications.EXTRA_PAUSED, args.paused)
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
    val title = args.title ?: ""
    val text = args.text ?: ""
    val paused = args.paused
    // Update the snapshot and re-post the notification directly. The service
    // process owns the same state object, so no background startService call is
    // needed (and none would be allowed while the app is in the background).
    val snapshot = SwarmForegroundState.update { current ->
      if (!current.running) {
        current
      } else {
        current.copy(
          paused = paused,
          title = title,
          text = text,
          updatedAtMs = System.currentTimeMillis(),
        )
      }
    }
    if (!snapshot.running) {
      invoke.reject("the foreground service is not running", "SERVICE_NOT_RUNNING")
      return
    }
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
    invoke.resolve(SwarmForegroundState.snapshot().toJSObject())
  }

  private companion object {
    const val EXTRA_URL = "swarm_hello_url"
    const val EXTRA_AUTO_START = "swarm_auto_start"
    const val EXTRA_RATE_LIMIT_BPS = "swarm_rate_limit_bps"
    const val EXTRA_WIFI_ONLY = "swarm_wifi_only"
  }
}
