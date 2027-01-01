package dev.swarm.player

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.TextureView
import android.view.View
import android.view.ViewGroup
import android.webkit.MimeTypeMap
import android.widget.FrameLayout
import android.widget.TextView
import androidx.core.content.FileProvider
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.text.CueGroup
import androidx.media3.exoplayer.ExoPlayer
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Callable
import java.util.concurrent.ExecutionException
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import kotlin.math.roundToInt

@InvokeArg
internal class LoadArgs {
  var url: String = ""
  var title: String = ""
  var startPositionMs: Long = 0
  var autoplay: Boolean = false
  var subtitlesJson: String = "[]"
}

@InvokeArg
internal class SeekArgs {
  var positionMs: Long = 0
}

@InvokeArg
internal class TrackArgs {
  var trackId: String = ""
}

@InvokeArg
internal class SubtitleArgs {
  var trackId: String? = null
}

@InvokeArg
internal class ExternalArgs {
  var target: String = ""
}

internal class PlayerCommandException(val code: String, message: String) : Exception(message)

/**
 * Native half of `tauri-plugin-player-android` (ADR-0004, ADR-0019).
 *
 * Every command is called from Rust through `PluginHandle::run_mobile_plugin_async`;
 * none is reachable from the webview. Media3 objects are only touched on the
 * main looper thread. Video renders into a `TextureView` inside a top-aligned
 * native stage over the activity content, leaving the bottom part of the
 * WebView interactive, and selected subtitle cues are drawn as sanitized,
 * bounded plain text in an overlay above the video.
 */
@TauriPlugin(permissions = [])
class Media3Plugin(private val activity: Activity) : Plugin(activity) {
  private val mainHandler = Handler(Looper.getMainLooper())
  private var player: ExoPlayer? = null
  private var stageView: FrameLayout? = null
  private var videoView: TextureView? = null
  private var subtitleView: TextView? = null
  private var sidecarConfigs: List<SidecarConfig> = emptyList()
  private val playerListener = object : Player.Listener {
    override fun onCues(cueGroup: CueGroup) {
      showCues(cueGroup)
    }
  }

  @Command
  fun load(invoke: Invoke) {
    runCommand(invoke) {
      val args = invoke.parseArgs(LoadArgs::class.java)
      if (!args.url.startsWith("http://127.0.0.1:")) {
        fail("invalid_argument", "stream URL must be a loopback HTTP URL")
      }
      val parsed = parseSubtitles(args.subtitlesJson)
      val itemBuilder = MediaItem.Builder().setUri(Uri.parse(args.url))
      if (parsed.configs.isNotEmpty()) {
        itemBuilder.setSubtitleConfigurations(parsed.configs)
      }
      val item = itemBuilder.build()
      val start = maxOf(0L, args.startPositionMs)
      onMain {
        releasePlayer()
        removeStage()
        sidecarConfigs = parsed.sidecars
        val texture = ensureStage()
        val exo = ExoPlayer.Builder(activity).build()
        exo.addListener(playerListener)
        exo.setVideoTextureView(texture)
        player = exo
        exo.setMediaItem(item)
        exo.seekTo(start)
        exo.setPlayWhenReady(args.autoplay)
        exo.prepare()
        snapshot()
      }
    }
  }

  @Command
  fun play(invoke: Invoke) {
    runCommand(invoke) {
      onMain {
        val exo = requirePlayer()
        exo.play()
        snapshot()
      }
    }
  }

  @Command
  fun pause(invoke: Invoke) {
    runCommand(invoke) {
      onMain {
        val exo = requirePlayer()
        exo.pause()
        snapshot()
      }
    }
  }

  @Command
  fun seek(invoke: Invoke) {
    runCommand(invoke) {
      val args = invoke.parseArgs(SeekArgs::class.java)
      onMain {
        val exo = requirePlayer()
        exo.seekTo(maxOf(0L, args.positionMs))
        snapshot()
      }
    }
  }

  @Command
  fun selectAudio(invoke: Invoke) {
    runCommand(invoke) {
      val args = invoke.parseArgs(TrackArgs::class.java)
      onMain {
        selectTrack(requirePlayer(), C.TRACK_TYPE_AUDIO, "audio", args.trackId)
        snapshot()
      }
    }
  }

  @Command
  fun selectSubtitle(invoke: Invoke) {
    runCommand(invoke) {
      val args = invoke.parseArgs(SubtitleArgs::class.java)
      onMain {
        val exo = requirePlayer()
        val trackId = args.trackId
        if (trackId == null) {
          val params = exo.getTrackSelectionParameters().buildUpon()
            .clearOverridesOfType(C.TRACK_TYPE_TEXT)
            .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
            .build()
          exo.setTrackSelectionParameters(params)
        } else {
          selectTrack(exo, C.TRACK_TYPE_TEXT, "subtitle", trackId)
        }
        // Hide the previous track's cue until Media3 reports the new one.
        clearSubtitleText()
        snapshot()
      }
    }
  }

  @Command
  fun stop(invoke: Invoke) {
    runCommand(invoke) {
      onMain {
        releasePlayer()
        removeStage()
        JSObject()
      }
    }
  }

  @Command
  fun getState(invoke: Invoke) {
    runCommand(invoke) {
      onMain { snapshot() }
    }
  }

  @Command
  fun openExternalUrl(invoke: Invoke) {
    runCommand(invoke) {
      val args = invoke.parseArgs(ExternalArgs::class.java)
      val target = args.target
      if (!target.startsWith("http://127.0.0.1:")) {
        fail("invalid_argument", "external URL must be a loopback HTTP URL")
      }
      val intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(Uri.parse(target), "*/*")
      launchExternal(intent)
      JSObject()
    }
  }

  @Command
  fun openExternalPath(invoke: Invoke) {
    runCommand(invoke) {
      val args = invoke.parseArgs(ExternalArgs::class.java)
      val path = args.target
      if (path.isEmpty()) {
        fail("invalid_argument", "external path is empty")
      }
      val file = File(path)
      if (!file.isAbsolute || !file.isFile) {
        fail("missing_file", "external file does not exist")
      }
      val uri = try {
        FileProvider.getUriForFile(activity, "${activity.packageName}.swarmplayer.fileprovider", file)
      } catch (error: IllegalArgumentException) {
        fail("missing_file", "external file is outside the shared media roots")
      }
      val intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, mimeTypeOf(path))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      launchExternal(intent)
      JSObject()
    }
  }

  private fun runCommand(invoke: Invoke, block: () -> JSObject) {
    try {
      invoke.resolve(block())
    } catch (error: PlayerCommandException) {
      invoke.reject(error.message ?: error.code, error.code)
    } catch (error: Exception) {
      invoke.reject(error.message ?: "player command failed", "playback_failed")
    }
  }

  private fun launchExternal(intent: Intent) {
    try {
      activity.startActivity(intent)
    } catch (error: ActivityNotFoundException) {
      fail("no_handler", "no installed activity can open this media")
    } catch (error: SecurityException) {
      fail("launch_failed", "the system rejected the external playback intent")
    }
  }

  private data class SidecarConfig(val id: String, val label: String, val language: String)
  private data class ParsedSubtitles(
    val configs: List<MediaItem.SubtitleConfiguration>,
    val sidecars: List<SidecarConfig>,
  )
  private data class SidecarTrack(
    val groupIndex: Int,
    val trackIndex: Int,
    val id: String,
  )

  private fun parseSubtitles(raw: String): ParsedSubtitles {
    val parsed = try {
      JSONArray(raw.ifBlank { "[]" })
    } catch (error: Exception) {
      fail("invalid_argument", "subtitles payload is not valid JSON")
    }
    val configs = ArrayList<MediaItem.SubtitleConfiguration>()
    val sidecars = ArrayList<SidecarConfig>()
    val limit = minOf(parsed.length(), MAX_SUBTITLES)
    for (index in 0 until limit) {
      val entry = parsed.optJSONObject(index) ?: continue
      val id = entry.optString("id", "")
      val url = entry.optString("url", "")
      if (id.isEmpty() || !url.startsWith("http://127.0.0.1:")) {
        continue
      }
      val builder = MediaItem.SubtitleConfiguration.Builder(Uri.parse(url))
        .setMimeType(MimeTypes.TEXT_VTT)
        .setId(id)
      val label = entry.optString("label", "")
      if (label.isNotEmpty()) {
        builder.setLabel(label)
      }
      val language = entry.optString("language", "")
      if (language.isNotEmpty()) {
        builder.setLanguage(language)
      }
      configs.add(builder.build())
      sidecars.add(SidecarConfig(id, label, language))
    }
    return ParsedSubtitles(configs, sidecars)
  }

  /**
   * Maps Media3 external text track groups back to Swarm sidecar ids.
   *
   * Sidecars travel separately in the playback snapshot, so they are excluded
   * from backend-reported tracks (as libmpv does) but must still resolve for
   * `select_subtitle`. Configuration ids are preserved as `Format.id`; label
   * and language matching is a defensive fallback when a renderer reports a
   * format that lost its id.
   */
  private fun resolveSidecars(groups: List<Tracks.Group>): List<SidecarTrack> {
    if (sidecarConfigs.isEmpty()) {
      return emptyList()
    }
    val used = HashSet<String>()
    val resolved = ArrayList<SidecarTrack>()
    for (groupIndex in groups.indices) {
      val group = groups[groupIndex]
      if (group.getType() != C.TRACK_TYPE_TEXT) {
        continue
      }
      for (trackIndex in 0 until group.length) {
        val format = group.getTrackFormat(trackIndex)
        val explicit = format.id
        val id = if (explicit != null && sidecarConfigs.any { it.id == explicit } && used.add(explicit)) {
          explicit
        } else {
          val label = format.label ?: ""
          val language = format.language ?: ""
          val match = sidecarConfigs.firstOrNull { config ->
            config.id !in used &&
              config.label == label &&
              config.language == language &&
              (label.isNotEmpty() || language.isNotEmpty() || format.sampleMimeType == MimeTypes.TEXT_VTT)
          }
          if (match == null) {
            continue
          }
          used.add(match.id)
          match.id
        }
        resolved.add(SidecarTrack(groupIndex, trackIndex, id))
      }
    }
    return resolved
  }

  private fun tracksJson(exo: Player): JSONArray {
    val out = JSONArray()
    val groups = exo.getCurrentTracks().getGroups()
    val sidecars = resolveSidecars(groups).associateBy { it.groupIndex to it.trackIndex }
    for (groupIndex in groups.indices) {
      val group = groups[groupIndex]
      val kind = kindName(group.getType()) ?: continue
      for (trackIndex in 0 until group.length) {
        if (sidecars.containsKey(groupIndex to trackIndex)) {
          continue
        }
        val format = group.getTrackFormat(trackIndex)
        val item = JSONObject()
        item.put("id", backendTrackId(kind, groupIndex, trackIndex))
        item.put("kind", kind)
        item.put("label", labelOf(format, kind, groupIndex))
        item.put("language", format.language?.takeIf { it.isNotEmpty() } ?: JSONObject.NULL)
        val codec = format.codecs?.takeIf { it.isNotEmpty() }
          ?: format.sampleMimeType?.takeIf { it.isNotEmpty() }
        item.put("codec", codec ?: JSONObject.NULL)
        item.put("selected", group.isTrackSelected(trackIndex))
        item.put("supported", group.isTrackSupported(trackIndex))
        out.put(item)
      }
    }
    return out
  }

  private fun selectTrack(exo: Player, type: Int, kind: String, trackId: String) {
    val groups = exo.getCurrentTracks().getGroups()
    if (type == C.TRACK_TYPE_TEXT) {
      val sidecar = resolveSidecars(groups).find { it.id == trackId }
      if (sidecar != null) {
        val group = groups[sidecar.groupIndex]
        if (!group.isTrackSupported(sidecar.trackIndex)) {
          fail("unsupported_track", "this device cannot decode the selected track")
        }
        val override = TrackSelectionOverride(group.getMediaTrackGroup(), sidecar.trackIndex)
        val params = exo.getTrackSelectionParameters().buildUpon()
          .setTrackTypeDisabled(type, false)
          .setOverrideForType(override)
          .build()
        exo.setTrackSelectionParameters(params)
        return
      }
    }
    for (groupIndex in groups.indices) {
      val group = groups[groupIndex]
      if (group.getType() != type) {
        continue
      }
      for (trackIndex in 0 until group.length) {
        val format = group.getTrackFormat(trackIndex)
        if (backendTrackId(kind, groupIndex, trackIndex) != trackId) {
          continue
        }
        if (!group.isTrackSupported(trackIndex)) {
          fail("unsupported_track", "this device cannot decode the selected track")
        }
        val override = TrackSelectionOverride(group.getMediaTrackGroup(), trackIndex)
        val params = exo.getTrackSelectionParameters().buildUpon()
          .setTrackTypeDisabled(type, false)
          .setOverrideForType(override)
          .build()
        exo.setTrackSelectionParameters(params)
        return
      }
    }
    fail("track_not_found", "the player did not report this track id")
  }

  /**
   * Adds the top-aligned native stage above the WebView: a `TextureView` for
   * video plus a caption `TextView` layered above it. Unlike a top-z-ordered
   * `SurfaceView`, a `TextureView` shares the window's view hierarchy, so the
   * caption overlay can draw over the video and the stage can still sit above
   * the WebView without punching a hole.
   */
  private fun ensureStage(): TextureView {
    videoView?.let { return it }
    val content = activity.findViewById<ViewGroup>(android.R.id.content)
      ?: fail("playback_failed", "activity content view is unavailable")
    val stage = FrameLayout(activity)
    stage.setBackgroundColor(Color.BLACK)
    val height = (activity.resources.displayMetrics.heightPixels * STAGE_HEIGHT_FRACTION).toInt()
    val stageParams = FrameLayout.LayoutParams(
      FrameLayout.LayoutParams.MATCH_PARENT,
      maxOf(height, 1),
      Gravity.TOP,
    )
    content.addView(stage, stageParams)

    val texture = TextureView(activity)
    stage.addView(
      texture,
      FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        FrameLayout.LayoutParams.MATCH_PARENT,
      ),
    )

    val captions = TextView(activity)
    captions.setTextColor(Color.WHITE)
    captions.setTextSize(TypedValue.COMPLEX_UNIT_SP, SUBTITLE_TEXT_SP)
    captions.setGravity(Gravity.CENTER)
    captions.setPadding(
      dp(SUBTITLE_PADDING_H_DP),
      dp(SUBTITLE_PADDING_V_DP),
      dp(SUBTITLE_PADDING_H_DP),
      dp(SUBTITLE_PADDING_V_DP),
    )
    captions.setBackgroundColor(SUBTITLE_BACKGROUND_COLOR)
    captions.setMaxLines(SwarmSubtitleText.MAX_LINES)
    captions.setEllipsize(TextUtils.TruncateAt.END)
    captions.setVisibility(View.GONE)
    captions.isClickable = false
    captions.isFocusable = false
    stage.addView(
      captions,
      FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.BOTTOM,
      ),
    )

    stageView = stage
    videoView = texture
    subtitleView = captions
    return texture
  }

  private fun releasePlayer() {
    val exo = player ?: return
    player = null
    videoView?.let { exo.clearVideoTextureView(it) }
    exo.removeListener(playerListener)
    exo.release()
  }

  private fun removeStage() {
    subtitleView?.text = ""
    val view = stageView ?: return
    stageView = null
    videoView = null
    subtitleView = null
    (view.parent as? ViewGroup)?.removeView(view)
  }

  private fun clearSubtitleText() {
    val view = subtitleView ?: return
    view.text = ""
    view.setVisibility(View.GONE)
  }

  /** Renders Media3 cues as bounded plain text in the overlay above video. */
  private fun showCues(cueGroup: CueGroup) {
    val view = subtitleView ?: return
    val text = SwarmSubtitleText.compose(cueGroup.cues.map { it.text })
    if (text.isEmpty()) {
      view.text = ""
      view.setVisibility(View.GONE)
    } else {
      view.text = text
      view.setVisibility(View.VISIBLE)
    }
  }

  private fun dp(value: Int): Int =
    (value * activity.resources.displayMetrics.density).roundToInt()

  private fun requirePlayer(): ExoPlayer =
    player ?: fail("invalid_state", "no media is loaded")

  private fun snapshot(): JSObject {
    val result = JSObject()
    val exo = player
    if (exo == null) {
      result.put("status", "idle")
      result.put("positionMs", 0L)
      result.put("durationMs", 0L)
      result.put("tracks", JSONArray())
      result.put("error", JSONObject.NULL)
      return result
    }
    val error = errorJson(exo.getPlayerError())
    val state = exo.getPlaybackState()
    val status = if (error != null) {
      "error"
    } else {
      when (state) {
        Player.STATE_BUFFERING -> "buffering"
        Player.STATE_READY -> if (exo.getPlayWhenReady()) "playing" else "paused"
        Player.STATE_ENDED -> "ended"
        else -> "idle"
      }
    }
    val duration = exo.getDuration()
    result.put("status", status)
    result.put("positionMs", maxOf(0L, exo.getCurrentPosition()))
    result.put("durationMs", if (duration == C.TIME_UNSET || duration < 0L) 0L else duration)
    result.put("tracks", tracksJson(exo))
    result.put("error", if (error == null) JSONObject.NULL else error)
    return result
  }

  private fun kindName(type: Int): String? = when (type) {
    C.TRACK_TYPE_VIDEO -> "video"
    C.TRACK_TYPE_AUDIO -> "audio"
    C.TRACK_TYPE_TEXT -> "subtitle"
    else -> null
  }

  private fun backendTrackId(kind: String, groupIndex: Int, trackIndex: Int): String =
    "$kind-$groupIndex-$trackIndex"

  private fun labelOf(format: Format, kind: String, groupIndex: Int): String {
    val label = format.label
    if (!label.isNullOrEmpty()) {
      return label
    }
    val language = format.language
    if (!language.isNullOrEmpty()) {
      return language
    }
    val codecs = format.codecs
    if (!codecs.isNullOrEmpty()) {
      return codecs
    }
    return "$kind ${groupIndex + 1}"
  }

  private fun errorJson(error: PlaybackException?): JSONObject? {
    if (error == null) {
      return null
    }
    val mapped = mapError(error)
    val out = JSONObject()
    out.put("code", mapped.first)
    out.put("unsupported", mapped.second)
    return out
  }

  private fun mapError(error: PlaybackException): Pair<String, Boolean> = when (error.errorCode) {
    PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
    PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
    PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED,
    PlaybackException.ERROR_CODE_PARSING_MANIFEST_UNSUPPORTED,
    PlaybackException.ERROR_CODE_NOT_SUPPORTED -> "unsupported_media" to true

    PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
    PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
    PlaybackException.ERROR_CODE_DECODING_FAILED,
    PlaybackException.ERROR_CODE_DECODING_RESOURCES_RECLAIMED,
    PlaybackException.ERROR_CODE_AUDIO_TRACK_INIT_FAILED,
    PlaybackException.ERROR_CODE_AUDIO_TRACK_WRITE_FAILED -> "decoder_failed" to true

    PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED,
    PlaybackException.ERROR_CODE_PARSING_MANIFEST_MALFORMED -> "malformed_media" to false

    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "network_failed" to false

    PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS,
    PlaybackException.ERROR_CODE_IO_INVALID_HTTP_CONTENT_TYPE,
    PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND,
    PlaybackException.ERROR_CODE_IO_NO_PERMISSION,
    PlaybackException.ERROR_CODE_IO_CLEARTEXT_NOT_PERMITTED,
    PlaybackException.ERROR_CODE_IO_READ_POSITION_OUT_OF_RANGE -> "source_failed" to false

    else -> "playback_failed" to false
  }

  private fun mimeTypeOf(path: String): String {
    val extension = path.substringAfterLast('.', "").lowercase()
    if (extension.isEmpty()) {
      return "*/*"
    }
    return MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: "*/*"
  }

  private fun <T> onMain(block: () -> T): T {
    if (Looper.myLooper() == Looper.getMainLooper()) {
      return block()
    }
    val task = FutureTask(Callable { block() })
    mainHandler.post(task)
    try {
      return task.get(MAIN_TIMEOUT_SECONDS, TimeUnit.SECONDS)
    } catch (error: ExecutionException) {
      val cause = error.cause
      if (cause is PlayerCommandException) {
        throw cause
      }
      if (cause is RuntimeException) {
        throw cause
      }
      fail("playback_failed", cause?.message ?: "player command failed")
    } catch (error: TimeoutException) {
      task.cancel(true)
      fail("timeout", "player command timed out")
    } catch (error: InterruptedException) {
      Thread.currentThread().interrupt()
      fail("playback_failed", "player command interrupted")
    }
  }

  private fun fail(code: String, message: String): Nothing =
    throw PlayerCommandException(code, message)

  private companion object {
    const val MAX_SUBTITLES = 32
    const val MAIN_TIMEOUT_SECONDS = 10L
    const val STAGE_HEIGHT_FRACTION = 0.45f
    const val SUBTITLE_TEXT_SP = 16f
    const val SUBTITLE_PADDING_H_DP = 12
    const val SUBTITLE_PADDING_V_DP = 8
    val SUBTITLE_BACKGROUND_COLOR: Int = Color.argb(0x99, 0, 0, 0)
  }
}
