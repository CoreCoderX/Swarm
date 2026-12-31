package dev.swarm.player

/**
 * Sanitizes and bounds subtitle cue text before it is placed in the on-screen
 * overlay.
 *
 * Cue text is untrusted (sidecar WebVTT or embedded tracks): it is kept as
 * plain text, control and bidi-override characters are removed, and the
 * output is bounded by cue count, line count, and character count so a hostile
 * track cannot exhaust memory or cover the screen.
 */
internal object SwarmSubtitleText {
  /** Cue entries inspected per update. */
  const val MAX_CUES = 8

  /** Output lines kept per update. */
  const val MAX_LINES = 4

  /** Output characters kept per update, including newlines. */
  const val MAX_CHARS = 512

  /** Input characters inspected per cue before sanitizing stops. */
  const val MAX_INPUT_CHARS = 2048

  /**
   * Joins non-empty sanitized cue lines with `\n`, keeping at most
   * [MAX_CUES] cue entries, [MAX_LINES] lines, and [MAX_CHARS] characters.
   */
  fun compose(cueTexts: List<CharSequence?>): String {
    val out = StringBuilder()
    var lines = 0
    var cues = 0
    for (text in cueTexts) {
      if (cues >= MAX_CUES || lines >= MAX_LINES || out.length >= MAX_CHARS) break
      cues += 1
      if (text == null) continue
      val cleaned = sanitize(text)
      if (cleaned.isEmpty()) continue
      for (rawLine in cleaned.split('\n')) {
        if (lines >= MAX_LINES || out.length >= MAX_CHARS) break
        val line = rawLine.trim()
        if (line.isEmpty()) continue
        val separator = if (out.isEmpty()) 0 else 1
        val remaining = MAX_CHARS - out.length - separator
        if (remaining <= 0) break
        if (separator == 1) out.append('\n')
        if (line.length <= remaining) {
          out.append(line)
        } else {
          out.append(line, 0, remaining)
        }
        lines += 1
        if (line.length > remaining) break
      }
    }
    return out.toString()
  }

  /**
   * Returns plain text with tabs as spaces, CR/CRLF/Unicode line separators as
   * `\n`, collapsed blank lines, ISO control characters and bidi
   * override/isolate marks removed, and the output bounded to [MAX_CHARS]
   * characters after inspecting at most [MAX_INPUT_CHARS] input characters.
   */
  fun sanitize(text: CharSequence): String {
    val out = StringBuilder()
    val limit = minOf(text.length, MAX_INPUT_CHARS)
    var index = 0
    while (index < limit && out.length < MAX_CHARS) {
      val ch = text[index]
      index += 1
      val normalized = when (ch) {
        '\r', '\u2028', '\u2029' -> '\n'
        '\t' -> ' '
        else -> ch
      }
      if (normalized == '\n') {
        if (out.isNotEmpty() && out[out.length - 1] != '\n') {
          out.append('\n')
        }
        continue
      }
      if (isBidiControl(normalized) || Character.isISOControl(normalized)) continue
      out.append(normalized)
    }
    return out.toString().trim('\n')
  }

  private fun isBidiControl(ch: Char): Boolean =
    ch == '\u061C' ||
      ch == '\u200E' ||
      ch == '\u200F' ||
      ch in '\u202A'..'\u202E' ||
      ch in '\u2066'..'\u2069'
}
