package dev.swarm.platform

import android.os.Bundle
import androidx.savedstate.SavedStateRegistryOwner

/**
 * Detects whether the activity was recreated from saved state after Android
 * killed the process in the background.
 *
 * The platform plugin is loaded from the activity's `onCreate` after
 * `super.onCreate(savedInstanceState)`, when the saved-state registry has
 * already been restored. Android keeps the original launch intent on a
 * recreated activity, so treating it as a new launch would reopen an old
 * magnet link or shared torrent every time the user returns to a restored
 * task. The plugin records a sentinel in its saved state; seeing that sentinel
 * on a later create marks the intent as a replay. Any saved-state failure
 * falls back to "fresh launch" so a real cold launch is never suppressed.
 */
internal object SwarmLaunchState {
  /** Saved-state key owned by the platform plugin. */
  internal const val KEY = "dev.swarm.platform.launch"

  private const val RESTORED_SENTINEL = "recreated"

  /**
   * Consumes the saved-state sentinel, registers a provider that records it
   * for the next save, and returns whether this create restored from saved
   * state. Must run on the main thread while the activity is being created.
   */
  fun consumeRestored(owner: SavedStateRegistryOwner?): Boolean {
    val registry = owner?.savedStateRegistry ?: return false
    return try {
      val restored = registry.consumeRestoredStateForKey(KEY)
        ?.getBoolean(RESTORED_SENTINEL, false)
        ?: false
      registry.registerSavedStateProvider(KEY) {
        Bundle().apply { putBoolean(RESTORED_SENTINEL, true) }
      }
      restored
    } catch (e: Exception) {
      false
    }
  }
}
