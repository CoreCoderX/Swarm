package dev.swarm.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SwarmSubtitleTextTest {
  @Test
  fun composeKeepsPlainMultilineTextAndJoinsCues() {
    assertEquals(
      "Hello world\nSecond line\nThird line",
      SwarmSubtitleText.compose(listOf("Hello world", "Second line\nThird line")),
    )
    assertEquals(
      "Café 日本語 — ok",
      SwarmSubtitleText.compose(listOf("Café 日本語 — ok")),
    )
  }

  @Test
  fun composeStripsControlsBidiMarksAndNormalizesWhitespace() {
    val text = "a\u0000b\u0007c\td\r\ne\u202Ef\u2066g\u200Fh\u2028i"
    assertEquals("abc d\nefgh\ni", SwarmSubtitleText.compose(listOf(text)))
    assertEquals("x y", SwarmSubtitleText.compose(listOf("x\ty")))
  }

  @Test
  fun composeCollapsesBlankLinesAndTrimsEachLine() {
    assertEquals(
      "first\nsecond\nthird",
      SwarmSubtitleText.compose(listOf("  first  ", "\n\n\n", " second \n third ")),
    )
  }

  @Test
  fun composeHandlesEmptyNullAndWhitespaceOnlyCues() {
    assertEquals("", SwarmSubtitleText.compose(emptyList()))
    assertEquals("", SwarmSubtitleText.compose(listOf(null, "", "   ", "\n\t\n")))
    assertEquals("a\nb", SwarmSubtitleText.sanitize("a\r\nb"))
    assertEquals("a\nb", SwarmSubtitleText.sanitize("a\rb"))
  }

  @Test
  fun composeBoundsLinesCharactersAndCueCount() {
    assertEquals("one\ntwo\nthree\nfour", SwarmSubtitleText.compose(listOf("one\ntwo\nthree\nfour\nfive")))

    val long = "a".repeat(700)
    assertEquals("a".repeat(SwarmSubtitleText.MAX_CHARS), SwarmSubtitleText.compose(listOf(long)))

    val combined = SwarmSubtitleText.compose(listOf("a".repeat(400), "b".repeat(400)))
    assertEquals(SwarmSubtitleText.MAX_CHARS, combined.length)
    assertEquals("a".repeat(400) + "\n" + "b".repeat(111), combined)

    val skippedCues = List(SwarmSubtitleText.MAX_CUES) { null } + "late"
    assertEquals("", SwarmSubtitleText.compose(skippedCues))
  }

  @Test
  fun sanitizeBoundsOutputAndInspectedInput() {
    assertEquals("z".repeat(SwarmSubtitleText.MAX_CHARS), SwarmSubtitleText.sanitize("z".repeat(10_000)))

    val controls = object : CharSequence {
      var reads = 0

      override val length: Int = 100_000

      override fun get(index: Int): Char {
        reads += 1
        return '\u0001'
      }

      override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = ""

      override fun toString(): String = "controls"
    }
    assertTrue(SwarmSubtitleText.sanitize(controls).isEmpty())
    assertEquals(SwarmSubtitleText.MAX_INPUT_CHARS, controls.reads)
  }
}
