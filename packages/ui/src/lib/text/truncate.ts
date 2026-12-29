/**
 * Truncates untrusted display text (torrent names, file names, indexer titles)
 * to a bounded number of user-perceived characters without splitting grapheme
 * clusters such as combining marks or emoji sequences (AGENTS.md §4).
 */
export function truncateText(
  text: string,
  maxGraphemes: number,
  ellipsis = "…",
  locale = "en",
): string {
  if (!Number.isInteger(maxGraphemes) || maxGraphemes < 1) {
    throw new RangeError("maxGraphemes must be a positive integer");
  }
  const segmenter = new Intl.Segmenter(locale, { granularity: "grapheme" });
  const segments = Array.from(segmenter.segment(text), (entry) => entry.segment);
  if (segments.length <= maxGraphemes) {
    return text;
  }
  return segments.slice(0, maxGraphemes).join("") + ellipsis;
}
