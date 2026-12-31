package dev.swarm.platform

import app.tauri.plugin.JSObject

/**
 * Immutable snapshot of the foreground service, the last structured transfer
 * status reported by Rust, and the notification-action counters. Every field is
 * reported to Rust so the shell can reconcile engine state without sharing any
 * engine state with Kotlin.
 */
data class ForegroundSnapshot(
  val running: Boolean = false,
  val paused: Boolean = false,
  val startedAtMs: Long = 0L,
  val lastAction: String = "none",
  val actionSeq: Long = 0L,
  val startCount: Int = 0,
  val stopCount: Int = 0,
  val destroyedCount: Int = 0,
  val timedOut: Boolean = false,
  val timeoutCount: Int = 0,
  val lastStartError: String = "",
  val downloading: Int = 0,
  val seeding: Int = 0,
  val queued: Int = 0,
  val waitingReason: String = "",
  val downloadBps: Long = 0L,
  val uploadBps: Long = 0L,
  val updatedAtMs: Long = 0L,
)

/**
 * Process-wide foreground service state. The service, notification action
 * intents and plugin commands all run on the main thread; the synchronized
 * updates keep the snapshot consistent for any caller.
 */
object SwarmForegroundState {
  @Volatile
  private var current = ForegroundSnapshot()

  @Synchronized
  fun snapshot(): ForegroundSnapshot = current

  @Synchronized
  fun update(transform: (ForegroundSnapshot) -> ForegroundSnapshot): ForegroundSnapshot {
    val next = transform(current)
    current = next
    return next
  }

  /**
   * Records that the system exhausted the `dataSync` foreground-service time
   * budget. The service must stop itself right after this call.
   */
  @Synchronized
  fun recordTimeout() {
    val now = System.currentTimeMillis()
    current = current.copy(
      running = false,
      timedOut = true,
      timeoutCount = current.timeoutCount + 1,
      lastAction = "timeout",
      actionSeq = current.actionSeq + 1,
      updatedAtMs = now,
    )
  }
}

/** Serializes a snapshot into the field names expected by the Rust model. */
fun ForegroundSnapshot.toJSObject(): JSObject = JSObject().apply {
  put("running", running)
  put("paused", paused)
  put("startedAtMs", startedAtMs)
  put("lastAction", lastAction)
  put("actionSeq", actionSeq)
  put("startCount", startCount)
  put("stopCount", stopCount)
  put("destroyedCount", destroyedCount)
  put("timedOut", timedOut)
  put("timeoutCount", timeoutCount)
  put("lastStartError", lastStartError)
  put("downloading", downloading)
  put("seeding", seeding)
  put("queued", queued)
  put("waitingReason", waitingReason)
  put("downloadBps", downloadBps)
  put("uploadBps", uploadBps)
  put("updatedAtMs", updatedAtMs)
}
