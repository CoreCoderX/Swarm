package dev.swarm.platform

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.util.Base64
import app.tauri.Logger
import java.io.ByteArrayOutputStream
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import org.json.JSONArray
import org.json.JSONObject

/**
 * Bounded intake for external sources delivered through Android intents:
 * `magnet:` links opened with `VIEW`, magnet text shared with `SEND`, and
 * `.torrent` files shared or opened through content URIs.
 *
 * Intent parsing and content reads happen on a private background thread so the
 * main thread never blocks on a provider stream or a large file. Candidates are
 * validated again in Rust before they reach the UI; this layer only rejects
 * unsupported shapes, oversized payloads, and queue overflow so memory stays
 * bounded when no shell is draining the queue. User-controlled text (names,
 * magnet URIs) is never logged.
 */
internal object SwarmExternalIntents {
  /** Maximum external intents held for the shell (in-flight + ready). */
  private const val MAX_PENDING = 8

  /** Largest `.torrent` file read from a shared content URI. */
  private const val MAX_FILE_BYTES = 4 * 1024 * 1024

  /** Largest magnet URI accepted from an intent; matches `MAX_MAGNET_BYTES`. */
  private const val MAX_MAGNET_CHARS = 16_384

  /** Aggregate payload size held for the shell at once. */
  private const val MAX_QUEUED_PAYLOAD_CHARS = 8 * 1024 * 1024

  private const val READ_BUFFER_BYTES = 16 * 1024
  private const val FALLBACK_TORRENT_NAME = "shared.torrent"
  private const val BITTORRENT_MIME = "application/x-bittorrent"

  private val lock = Any()
  private val queue = ArrayDeque<Entry>()
  private var queuedPayloadChars = 0
  private var outstanding = 0
  private var coldCaptured = false
  private var resolver: ContentResolver? = null
  private val executor: ExecutorService =
    Executors.newSingleThreadExecutor { runnable ->
      Thread(runnable, "swarm-external-intents").apply { isDaemon = true }
    }

  private data class Entry(
    val kind: String,
    val text: String,
    val fileName: String?,
    val fileBase64: String?,
  ) {
    val payloadChars: Int
      get() = text.length + (fileName?.length ?: 0) + (fileBase64?.length ?: 0)
  }

  private sealed interface Candidate {
    data class Magnet(val text: String) : Candidate
    data class File(val uri: Uri) : Candidate
  }

  private sealed interface ReadOutcome {
    class Bytes(val bytes: ByteArray) : ReadOutcome
    data class Rejected(val rule: String) : ReadOutcome
  }

  /** Stores the application context needed to resolve content URIs. */
  fun attach(context: Context) {
    val contentResolver = context.applicationContext.contentResolver
    synchronized(lock) {
      if (resolver == null) {
        resolver = contentResolver
      }
    }
  }

  /**
   * Whether the launch intent should be enqueued.
   *
   * An intent replayed from saved state after process death is not a new
   * external request, and a process captures its cold intent only once.
   */
  internal fun shouldCaptureColdIntent(
    restoredFromSavedState: Boolean,
    alreadyCaptured: Boolean,
  ): Boolean = !restoredFromSavedState && !alreadyCaptured

  /**
   * Enqueues the intent that launched the activity, once per process.
   *
   * [restoredFromSavedState] is true when the activity was recreated from
   * saved state (for example after Android killed the background process).
   * The replay is consumed so later recreations cannot capture it either.
   */
  fun captureCold(intent: Intent?, restoredFromSavedState: Boolean) {
    if (intent == null) return
    val capture = synchronized(lock) {
      val alreadyCaptured = coldCaptured
      if (!alreadyCaptured) coldCaptured = true
      shouldCaptureColdIntent(restoredFromSavedState, alreadyCaptured)
    }
    if (capture) submit(intent)
  }

  /** Enqueues a warm intent delivered through `onNewIntent`. */
  fun submit(intent: Intent?) {
    if (intent == null) return
    val candidates = try {
      candidatesFrom(intent)
    } catch (e: Exception) {
      warn("intent_parse")
      return
    }
    if (candidates.isEmpty()) return
    for (candidate in candidates) {
      if (!reserve()) {
        warn("queue_full")
        continue
      }
      val contentResolver = synchronized(lock) { resolver }
      if (contentResolver == null) {
        release()
        warn("not_attached")
        continue
      }
      try {
        executor.execute { process(candidate, contentResolver) }
      } catch (e: Exception) {
        release()
        warn("executor_rejected")
      }
    }
  }

  /** Drains ready entries as JSON objects, oldest first, and frees their slots. */
  fun take(): JSONArray {
    val drained = synchronized(lock) {
      val entries = ArrayList<Entry>(queue)
      queue.clear()
      queuedPayloadChars = 0
      outstanding = (outstanding - entries.size).coerceAtLeast(0)
      entries
    }
    val array = JSONArray()
    for (entry in drained) {
      array.put(
        JSONObject().apply {
          put("kind", entry.kind)
          put("text", entry.text)
          put("fileName", entry.fileName ?: JSONObject.NULL)
          put("fileBase64", entry.fileBase64 ?: JSONObject.NULL)
        },
      )
    }
    return array
  }

  private fun candidatesFrom(intent: Intent): List<Candidate> {
    // Recents and history relaunches replay the original launch intent; do not
    // reopen an old magnet link or share when the user only returns to the app.
    if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) {
      return emptyList()
    }
    val result = ArrayList<Candidate>()
    when (intent.action) {
      Intent.ACTION_VIEW -> {
        val data = intent.data ?: return result
        when (data.scheme?.lowercase(Locale.ROOT)) {
          "magnet" -> magnetCandidate(data.toString())?.let(result::add)
          "content", "file" -> result.add(Candidate.File(data))
        }
      }
      Intent.ACTION_SEND -> {
        magnetCandidate(sharedText(intent))?.let(result::add)
        for (uri in sendStreamUris(intent).take(MAX_PENDING)) {
          result.add(Candidate.File(uri))
        }
      }
      Intent.ACTION_SEND_MULTIPLE -> {
        for (uri in sendStreamUris(intent).take(MAX_PENDING)) {
          result.add(Candidate.File(uri))
        }
      }
    }
    return result
  }

  private fun magnetCandidate(raw: String?): Candidate.Magnet? {
    val trimmed = raw?.trim() ?: return null
    if (trimmed.isEmpty() || trimmed.length > MAX_MAGNET_CHARS) return null
    if (!trimmed.startsWith("magnet:", ignoreCase = true)) return null
    return Candidate.Magnet(trimmed)
  }

  private fun sharedText(intent: Intent): String? = try {
    intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
  } catch (e: Exception) {
    null
  }

  private fun sendStreamUris(intent: Intent): List<Uri> {
    val uris = ArrayList<Uri>()
    try {
      when (intent.action) {
        Intent.ACTION_SEND -> singleStreamUri(intent)?.let(uris::add)
        Intent.ACTION_SEND_MULTIPLE -> multipleStreamUris(intent)?.let(uris::addAll)
      }
    } catch (e: Exception) {
      // A malformed stream extra must not discard a valid text share.
      uris.clear()
    }
    if (uris.isEmpty()) {
      val clip = intent.clipData
      if (clip != null) {
        val count = minOf(clip.itemCount, MAX_PENDING)
        for (index in 0 until count) {
          clip.getItemAt(index).uri?.let(uris::add)
        }
      }
    }
    return uris
  }

  @Suppress("DEPRECATION")
  private fun singleStreamUri(intent: Intent): Uri? =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
    } else {
      intent.getParcelableExtra(Intent.EXTRA_STREAM)
    }

  @Suppress("DEPRECATION")
  private fun multipleStreamUris(intent: Intent): List<Uri>? =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
    } else {
      intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
    }

  private fun reserve(): Boolean = synchronized(lock) {
    if (outstanding >= MAX_PENDING) {
      false
    } else {
      outstanding += 1
      true
    }
  }

  private fun release() {
    synchronized(lock) {
      outstanding = (outstanding - 1).coerceAtLeast(0)
    }
  }

  private fun enqueue(entry: Entry): Boolean {
    val accepted = synchronized(lock) {
      if (queuedPayloadChars + entry.payloadChars > MAX_QUEUED_PAYLOAD_CHARS) {
        false
      } else {
        queue.addLast(entry)
        queuedPayloadChars += entry.payloadChars
        true
      }
    }
    if (!accepted) warn("queue_full")
    return accepted
  }

  private fun process(candidate: Candidate, contentResolver: ContentResolver) {
    val entry = try {
      when (candidate) {
        is Candidate.Magnet -> Entry("magnet", candidate.text, null, null)
        is Candidate.File -> readFileCandidate(candidate.uri, contentResolver)
      }
    } catch (e: Exception) {
      warn("processing_failed")
      null
    }
    if (entry == null || !enqueue(entry)) {
      release()
    }
  }

  private fun readFileCandidate(uri: Uri, contentResolver: ContentResolver): Entry? {
    val mime = try {
      contentResolver.getType(uri)?.lowercase(Locale.ROOT)
    } catch (e: Exception) {
      null
    }
    val name = resolveDisplayName(uri, contentResolver)?.takeIf { it.isNotBlank() }
      ?: if (mime == BITTORRENT_MIME) FALLBACK_TORRENT_NAME else null
    if (name == null) {
      warn("name_missing")
      return null
    }
    if (!name.endsWith(".torrent", ignoreCase = true)) {
      warn("extension")
      return null
    }
    val bytes = when (val outcome = readBounded(uri, contentResolver)) {
      is ReadOutcome.Bytes -> outcome.bytes
      is ReadOutcome.Rejected -> {
        warn(outcome.rule)
        return null
      }
    }
    val encoded = Base64.encodeToString(bytes, Base64.NO_WRAP)
    return Entry("file", "", name, encoded)
  }

  private fun resolveDisplayName(uri: Uri, contentResolver: ContentResolver): String? {
    if (uri.scheme?.lowercase(Locale.ROOT) == "file") return uri.lastPathSegment
    return try {
      contentResolver
        .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { cursor ->
          if (!cursor.moveToFirst()) return@use null
          val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
          if (index < 0 || cursor.isNull(index)) null else cursor.getString(index)
        }
    } catch (e: Exception) {
      null
    }
  }

  private fun readBounded(uri: Uri, contentResolver: ContentResolver): ReadOutcome {
    val input = try {
      contentResolver.openInputStream(uri)
    } catch (e: Exception) {
      null
    } ?: return ReadOutcome.Rejected("open")
    try {
      input.use { stream ->
        val output = ByteArrayOutputStream()
        val buffer = ByteArray(READ_BUFFER_BYTES)
        while (true) {
          val read = stream.read(buffer)
          if (read < 0) break
          if (read == 0) continue
          if (output.size() + read > MAX_FILE_BYTES) {
            return ReadOutcome.Rejected("too_large")
          }
          output.write(buffer, 0, read)
        }
        val bytes = output.toByteArray()
        if (bytes.isEmpty()) {
          return ReadOutcome.Rejected("empty")
        }
        return ReadOutcome.Bytes(bytes)
      }
    } catch (e: Exception) {
      return ReadOutcome.Rejected("read")
    }
  }

  private fun warn(rule: String) {
    Logger.warn(Logger.tags("SwarmExternalIntents"), "external intent rejected: $rule")
  }
}
