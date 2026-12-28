// Material 3 window size classes used by the adaptive shell.
// Compact (< 600 dp) shows a navigation bar, medium (600-839 dp) a rail, and
// expanded (>= 840 dp, including large and extra-large widths) a drawer.

import type { WindowSizeClass } from "@swarm/ui";

export const COMPACT_MAX_WIDTH = 599;
export const MEDIUM_MAX_WIDTH = 839;

/** Maps a viewport width in CSS pixels to the shell's window size class. */
export function windowSizeClass(width: number): WindowSizeClass {
  if (width <= COMPACT_MAX_WIDTH) {
    return "compact";
  }
  if (width <= MEDIUM_MAX_WIDTH) {
    return "medium";
  }
  return "expanded";
}
