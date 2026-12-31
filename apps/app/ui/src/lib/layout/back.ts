// Android predictive-back routing for the web UI.
//
// Android's back gesture emits `back-button` events only while the app
// registers a listener. The routing order is: close the topmost overlay, then
// return to the torrents home route, then exit the activity.

import type { OverlayDismissal } from "@swarm/ui";

export type AndroidBackOutcome = "dismissed" | "blocked" | "navigated-home" | "exited";

export interface AndroidBackTargets {
  readonly dismissOverlay: () => OverlayDismissal;
  readonly isHome: (pathname: string) => boolean;
  readonly navigateHome: () => void | Promise<void>;
  readonly exitApp: () => void | Promise<void>;
  readonly reportError: (error: unknown) => void;
}

export interface AndroidBackConnection extends AndroidBackTargets {
  readonly getPathname: () => string;
  readonly subscribe: (onBack: () => void) => Promise<() => void | Promise<void>>;
}

/** Only the torrents home route exits on back; every other route returns there. */
export function isHomePath(pathname: string): boolean {
  return pathname === "/";
}

function runAction(
  action: () => void | Promise<void>,
  reportError: (error: unknown) => void,
): void {
  try {
    void Promise.resolve(action()).catch(reportError);
  } catch (error) {
    reportError(error);
  }
}

/**
 * Applies one Android back press. Overlays win first, then non-home routes
 * return to torrents, and only the home route with no overlay exits.
 */
export function handleAndroidBack(
  pathname: string,
  targets: AndroidBackTargets,
): AndroidBackOutcome {
  const dismissal = targets.dismissOverlay();
  if (dismissal === "dismissed") {
    return "dismissed";
  }
  if (dismissal === "blocked") {
    return "blocked";
  }
  if (!targets.isHome(pathname)) {
    runAction(targets.navigateHome, targets.reportError);
    return "navigated-home";
  }
  runAction(targets.exitApp, targets.reportError);
  return "exited";
}

/**
 * Subscribes to Android back presses and routes them through
 * {@link handleAndroidBack} until the returned stop function runs.
 */
export function connectAndroidBack(connection: AndroidBackConnection): () => void {
  let stopped = false;
  let unregister: (() => void | Promise<void>) | null = null;
  const targets: AndroidBackTargets = {
    dismissOverlay: () => connection.dismissOverlay(),
    isHome: (pathname) => connection.isHome(pathname),
    navigateHome: () => connection.navigateHome(),
    exitApp: () => connection.exitApp(),
    reportError: (error) => connection.reportError(error),
  };
  const onBack = (): void => {
    if (stopped) {
      return;
    }
    handleAndroidBack(connection.getPathname(), targets);
  };
  const release = (): void => {
    if (unregister === null) {
      return;
    }
    const current = unregister;
    unregister = null;
    runAction(current, connection.reportError);
  };
  let subscription: Promise<() => void | Promise<void>>;
  try {
    subscription = connection.subscribe(onBack);
  } catch (error) {
    connection.reportError(error);
    subscription = Promise.resolve(() => {});
  }
  void subscription.then(
    (stopListening) => {
      if (stopped) {
        runAction(stopListening, connection.reportError);
        return;
      }
      unregister = stopListening;
    },
    (error: unknown) => {
      connection.reportError(error);
    },
  );
  return () => {
    if (stopped) {
      return;
    }
    stopped = true;
    release();
  };
}
