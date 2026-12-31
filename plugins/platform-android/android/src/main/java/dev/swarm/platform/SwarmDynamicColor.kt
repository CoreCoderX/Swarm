package dev.swarm.platform

import android.content.Context
import android.os.Build
import androidx.core.content.ContextCompat
import app.tauri.Logger
import app.tauri.plugin.JSObject
import java.util.Locale
import org.json.JSONObject

/**
 * Reads the Android Material You system color roles for the light and dark
 * schemes (Android 14 / API 34 and newer).
 *
 * Android 14 exposes the system role palette as `android.R.color.system_*`
 * resources. Six secondary roles are not part of that public resource set on
 * API 34-36; they are derived from the system roles (inverse surfaces swap
 * surface and onSurface, inverse primary uses the primary container tone,
 * surface tint follows primary, and shadow/scrim stay black). Android 12-13
 * only publish raw tonal palettes and report unavailable so the UI keeps the
 * seed palette. Only opaque RGB hex strings are returned; no user or system
 * text is read or logged.
 */
internal object SwarmDynamicColor {
  private val LIGHT_ROLES = listOf(
    "primary" to android.R.color.system_primary_light,
    "onPrimary" to android.R.color.system_on_primary_light,
    "primaryContainer" to android.R.color.system_primary_container_light,
    "onPrimaryContainer" to android.R.color.system_on_primary_container_light,
    "secondary" to android.R.color.system_secondary_light,
    "onSecondary" to android.R.color.system_on_secondary_light,
    "secondaryContainer" to android.R.color.system_secondary_container_light,
    "onSecondaryContainer" to android.R.color.system_on_secondary_container_light,
    "tertiary" to android.R.color.system_tertiary_light,
    "onTertiary" to android.R.color.system_on_tertiary_light,
    "tertiaryContainer" to android.R.color.system_tertiary_container_light,
    "onTertiaryContainer" to android.R.color.system_on_tertiary_container_light,
    "error" to android.R.color.system_error_light,
    "onError" to android.R.color.system_on_error_light,
    "errorContainer" to android.R.color.system_error_container_light,
    "onErrorContainer" to android.R.color.system_on_error_container_light,
    "background" to android.R.color.system_background_light,
    "onBackground" to android.R.color.system_on_background_light,
    "surface" to android.R.color.system_surface_light,
    "onSurface" to android.R.color.system_on_surface_light,
    "surfaceVariant" to android.R.color.system_surface_variant_light,
    "onSurfaceVariant" to android.R.color.system_on_surface_variant_light,
    "surfaceDim" to android.R.color.system_surface_dim_light,
    "surfaceBright" to android.R.color.system_surface_bright_light,
    "surfaceContainerLowest" to android.R.color.system_surface_container_lowest_light,
    "surfaceContainerLow" to android.R.color.system_surface_container_low_light,
    "surfaceContainer" to android.R.color.system_surface_container_light,
    "surfaceContainerHigh" to android.R.color.system_surface_container_high_light,
    "surfaceContainerHighest" to android.R.color.system_surface_container_highest_light,
    "outline" to android.R.color.system_outline_light,
    "outlineVariant" to android.R.color.system_outline_variant_light,
  )

  private val DARK_ROLES = listOf(
    "primary" to android.R.color.system_primary_dark,
    "onPrimary" to android.R.color.system_on_primary_dark,
    "primaryContainer" to android.R.color.system_primary_container_dark,
    "onPrimaryContainer" to android.R.color.system_on_primary_container_dark,
    "secondary" to android.R.color.system_secondary_dark,
    "onSecondary" to android.R.color.system_on_secondary_dark,
    "secondaryContainer" to android.R.color.system_secondary_container_dark,
    "onSecondaryContainer" to android.R.color.system_on_secondary_container_dark,
    "tertiary" to android.R.color.system_tertiary_dark,
    "onTertiary" to android.R.color.system_on_tertiary_dark,
    "tertiaryContainer" to android.R.color.system_tertiary_container_dark,
    "onTertiaryContainer" to android.R.color.system_on_tertiary_container_dark,
    "error" to android.R.color.system_error_dark,
    "onError" to android.R.color.system_on_error_dark,
    "errorContainer" to android.R.color.system_error_container_dark,
    "onErrorContainer" to android.R.color.system_on_error_container_dark,
    "background" to android.R.color.system_background_dark,
    "onBackground" to android.R.color.system_on_background_dark,
    "surface" to android.R.color.system_surface_dark,
    "onSurface" to android.R.color.system_on_surface_dark,
    "surfaceVariant" to android.R.color.system_surface_variant_dark,
    "onSurfaceVariant" to android.R.color.system_on_surface_variant_dark,
    "surfaceDim" to android.R.color.system_surface_dim_dark,
    "surfaceBright" to android.R.color.system_surface_bright_dark,
    "surfaceContainerLowest" to android.R.color.system_surface_container_lowest_dark,
    "surfaceContainerLow" to android.R.color.system_surface_container_low_dark,
    "surfaceContainer" to android.R.color.system_surface_container_dark,
    "surfaceContainerHigh" to android.R.color.system_surface_container_high_dark,
    "surfaceContainerHighest" to android.R.color.system_surface_container_highest_dark,
    "outline" to android.R.color.system_outline_dark,
    "outlineVariant" to android.R.color.system_outline_variant_dark,
  )

  /**
   * Returns `{ available, light, dark }`; `available` is false on releases
   * before Android 14 and when the platform palette cannot be resolved.
   */
  fun read(context: Context): JSObject {
    val result = JSObject()
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
      return unavailable(result)
    }
    val light = scheme(context, LIGHT_ROLES)
    val dark = scheme(context, DARK_ROLES)
    if (light == null || dark == null) {
      Logger.warn(Logger.tags("SwarmDynamicColor"), "system_color_unavailable")
      return unavailable(result)
    }
    result.put("available", true)
    result.put("light", light)
    result.put("dark", dark)
    return result
  }

  private fun unavailable(result: JSObject): JSObject {
    result.put("available", false)
    result.put("light", JSONObject.NULL)
    result.put("dark", JSONObject.NULL)
    return result
  }

  private fun scheme(context: Context, roles: List<Pair<String, Int>>): JSONObject? {
    val result = JSONObject()
    for ((role, resource) in roles) {
      val color = try {
        ContextCompat.getColor(context, resource)
      } catch (e: RuntimeException) {
        return null
      }
      result.put(role, hex(color))
    }
    result.put("inverseSurface", result.getString("onSurface"))
    result.put("inverseOnSurface", result.getString("surface"))
    result.put("inversePrimary", result.getString("primaryContainer"))
    result.put("shadow", "#000000")
    result.put("scrim", "#000000")
    result.put("surfaceTint", result.getString("primary"))
    return result
  }

  private fun hex(color: Int): String =
    String.format(Locale.ROOT, "#%06X", color and 0xFFFFFF)
}
