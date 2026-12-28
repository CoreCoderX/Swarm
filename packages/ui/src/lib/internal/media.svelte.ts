// Reactive media-query helpers for prefers-reduced-motion and window size
// classes. Call at component top level; the effect subscribes for the lifetime
// of the component.

export interface MediaState {
  matches: boolean;
}

/** Tracks `(prefers-reduced-motion: reduce)`; false in non-browser runtimes. */
export function createReducedMotion(): MediaState {
  const state = $state<MediaState>({ matches: false });
  $effect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    state.matches = query.matches;
    const onChange = (event: MediaQueryListEvent): void => {
      state.matches = event.matches;
    };
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  });
  return state;
}
