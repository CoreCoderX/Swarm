package dev.swarm.platform

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import app.tauri.Logger
import org.json.JSONArray

/** Immutable network snapshot reported to the Rust shell. */
internal data class NetworkSnapshot(
  val connected: Boolean = false,
  val transport: String = "none",
  val validated: Boolean = false,
  val metered: Boolean = true,
  val vpnActive: Boolean = false,
  val availableTransports: List<String> = emptyList(),
  val changeSeq: Long = 0,
)

internal fun NetworkSnapshot.toJSObject() = app.tauri.plugin.JSObject().apply {
  put("connected", connected)
  put("transport", transport)
  put("validated", validated)
  put("metered", metered)
  put("vpnActive", vpnActive)
  put("availableTransports", JSONArray(availableTransports))
  put("changeSeq", changeSeq)
}

/**
 * Process-wide network observer backed by `registerDefaultNetworkCallback`.
 *
 * The cached snapshot is updated by connectivity callbacks and on demand, and
 * `changeSeq` advances only when a reported fact changes. If the platform
 * reports no capabilities or the probe fails, the snapshot fails closed as
 * metered and disconnected so Wi-Fi-only transfers never run on cellular.
 */
internal object SwarmNetworkMonitor {
  @Volatile
  private var snapshot = NetworkSnapshot()
  private var registered = false
  private var onChanged: (() -> Unit)? = null

  @Synchronized
  fun register(context: Context, onChanged: () -> Unit) {
    val app = context.applicationContext
    this.onChanged = onChanged
    if (registered) {
      refresh(app, notifyListener = false)
      return
    }
    val connectivity = app.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
    if (connectivity == null) {
      Logger.warn(Logger.tags("SwarmNetworkMonitor"), "ConnectivityManager unavailable")
      refresh(app, notifyListener = false)
      return
    }
    val callback = object : ConnectivityManager.NetworkCallback() {
      override fun onAvailable(network: Network) {
        refresh(app, notifyListener = true)
      }

      override fun onLost(network: Network) {
        refresh(app, notifyListener = true)
      }

      override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
        refresh(app, notifyListener = true)
      }

      override fun onUnavailable() {
        refresh(app, notifyListener = true)
      }
    }
    try {
      connectivity.registerDefaultNetworkCallback(callback)
      registered = true
    } catch (e: RuntimeException) {
      Logger.warn(Logger.tags("SwarmNetworkMonitor"), "network callback registration failed")
    }
    refresh(app, notifyListener = false)
  }

  fun current(context: Context): NetworkSnapshot {
    refresh(context.applicationContext, notifyListener = false)
    return snapshot
  }

  private fun refresh(context: Context, notifyListener: Boolean) {
    val next = compute(context)
    val changed = synchronized(this) {
      val previous = snapshot
      val candidate = next.copy(changeSeq = previous.changeSeq)
      if (candidate == previous) {
        false
      } else {
        snapshot = next.copy(changeSeq = previous.changeSeq + 1)
        true
      }
    }
    if (changed && notifyListener) {
      onChanged?.invoke()
    }
  }

  private fun compute(context: Context): NetworkSnapshot {
    val connectivity =
      context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        ?: return NetworkSnapshot()
    return try {
      val capabilities = connectivity.activeNetwork?.let { connectivity.getNetworkCapabilities(it) }
      val transports = ArrayList<String>()
      if (capabilities != null) {
        if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) transports.add("wifi")
        if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) {
          transports.add("ethernet")
        }
        if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) transports.add("vpn")
        if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) {
          transports.add("cellular")
        }
        if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH)) {
          transports.add("bluetooth")
        }
        if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_USB)) transports.add("usb")
      }
      val metered =
        capabilities == null ||
          !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) ||
          connectivity.isActiveNetworkMetered
      NetworkSnapshot(
        connected =
          capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) ?: false,
        transport = primaryTransport(capabilities),
        validated =
          capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) ?: false,
        metered = metered,
        vpnActive = capabilities?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) ?: false,
        availableTransports = transports,
      )
    } catch (e: RuntimeException) {
      NetworkSnapshot()
    }
  }

  private fun primaryTransport(capabilities: NetworkCapabilities?): String =
    when {
      capabilities == null -> "none"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> "vpn"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH) -> "bluetooth"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_USB) -> "usb"
      else -> "other"
    }
}
