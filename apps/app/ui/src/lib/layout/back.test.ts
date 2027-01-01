import { describe, expect, test, vi } from "vitest";

import { connectAndroidBack, handleAndroidBack, isHomePath, type AndroidBackTargets } from "./back";

function flush(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function targets(overrides: Partial<AndroidBackTargets> = {}): AndroidBackTargets {
  return {
    dismissOverlay: () => "none",
    isHome: isHomePath,
    navigateHome: vi.fn(),
    exitApp: vi.fn(),
    reportError: vi.fn(),
    ...overrides,
  };
}

describe("isHomePath", () => {
  test("treats only the torrents route as home", () => {
    expect(isHomePath("/")).toBe(true);
    expect(isHomePath("/settings")).toBe(false);
    expect(isHomePath("/search")).toBe(false);
    expect(isHomePath("/diagnostics")).toBe(false);
    expect(isHomePath("/gallery")).toBe(false);
  });
});

describe("handleAndroidBack", () => {
  test("closes an open overlay before navigating or exiting", () => {
    const navigateHome = vi.fn();
    const exitApp = vi.fn();
    const back = targets({
      dismissOverlay: () => "dismissed",
      navigateHome,
      exitApp,
    });

    expect(handleAndroidBack("/settings", back)).toBe("dismissed");
    expect(handleAndroidBack("/", back)).toBe("dismissed");
    expect(navigateHome).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  test("stays on screen when a non-dismissible overlay blocks back", () => {
    const navigateHome = vi.fn();
    const exitApp = vi.fn();
    const back = targets({
      dismissOverlay: () => "blocked",
      navigateHome,
      exitApp,
    });

    expect(handleAndroidBack("/settings", back)).toBe("blocked");
    expect(handleAndroidBack("/", back)).toBe("blocked");
    expect(navigateHome).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  test("navigates to the torrents home route from any other route", () => {
    const navigateHome = vi.fn();
    const exitApp = vi.fn();
    const back = targets({ navigateHome, exitApp });

    expect(handleAndroidBack("/settings", back)).toBe("navigated-home");
    expect(handleAndroidBack("/gallery", back)).toBe("navigated-home");
    expect(navigateHome).toHaveBeenCalledTimes(2);
    expect(exitApp).not.toHaveBeenCalled();
  });

  test("exits only from the home route with no overlay to dismiss", () => {
    const navigateHome = vi.fn();
    const exitApp = vi.fn();
    const back = targets({ navigateHome, exitApp });

    expect(handleAndroidBack("/", back)).toBe("exited");
    expect(exitApp).toHaveBeenCalledTimes(1);
    expect(navigateHome).not.toHaveBeenCalled();
  });

  test("reports navigation and exit failures without throwing", async () => {
    const navigationFailure = new Error("navigation failed");
    const exitFailure = new Error("exit failed");
    const reportError = vi.fn();
    const navigateHome = vi.fn(() => Promise.reject(navigationFailure));
    const exitApp = vi.fn(() => Promise.reject(exitFailure));
    const back = targets({ navigateHome, exitApp, reportError });

    expect(handleAndroidBack("/settings", back)).toBe("navigated-home");
    expect(handleAndroidBack("/", back)).toBe("exited");
    await flush();
    expect(reportError).toHaveBeenNthCalledWith(1, navigationFailure);
    expect(reportError).toHaveBeenNthCalledWith(2, exitFailure);
  });

  test("reports synchronous failures without skipping route handling", () => {
    const failure = new Error("exit threw");
    const reportError = vi.fn();
    const back = targets({
      exitApp: () => {
        throw failure;
      },
      reportError,
    });

    expect(handleAndroidBack("/", back)).toBe("exited");
    expect(reportError).toHaveBeenCalledWith(failure);
  });
});

describe("connectAndroidBack", () => {
  test("routes back events through the controller and unregisters once", async () => {
    const back: { listener: (() => void) | null } = { listener: null };
    const pressBack = (): void => {
      back.listener?.();
    };
    const unregister = vi.fn();
    const subscribe = vi.fn(async (handler: () => void) => {
      back.listener = handler;
      return unregister;
    });
    const navigateHome = vi.fn();
    const exitApp = vi.fn();
    const reportError = vi.fn();
    let pathname = "/settings";

    const stop = connectAndroidBack({
      getPathname: () => pathname,
      subscribe,
      dismissOverlay: () => "none",
      isHome: isHomePath,
      navigateHome,
      exitApp,
      reportError,
    });

    await vi.waitFor(() => expect(back.listener).not.toBeNull());
    expect(subscribe).toHaveBeenCalledTimes(1);
    pressBack();
    expect(navigateHome).toHaveBeenCalledTimes(1);

    pathname = "/";
    pressBack();
    expect(exitApp).toHaveBeenCalledTimes(1);

    stop();
    stop();
    expect(unregister).toHaveBeenCalledTimes(1);
    pressBack();
    expect(exitApp).toHaveBeenCalledTimes(1);
    expect(reportError).not.toHaveBeenCalled();
  });

  test("unregisters a listener that resolves after teardown", async () => {
    let resolveSubscribe!: (unregister: () => void) => void;
    const unregister = vi.fn();
    const subscribe = vi.fn(
      () =>
        new Promise<() => void>((resolve) => {
          resolveSubscribe = resolve;
        }),
    );

    const stop = connectAndroidBack({
      getPathname: () => "/",
      subscribe,
      dismissOverlay: () => "none",
      isHome: isHomePath,
      navigateHome: vi.fn(),
      exitApp: vi.fn(),
      reportError: vi.fn(),
    });

    stop();
    resolveSubscribe(unregister);
    await flush();
    expect(unregister).toHaveBeenCalledTimes(1);
  });

  test("reports subscription failures", async () => {
    const failure = new Error("listener registration failed");
    const reportError = vi.fn();
    const stop = connectAndroidBack({
      getPathname: () => "/",
      subscribe: vi.fn(() => Promise.reject(failure)),
      dismissOverlay: () => "none",
      isHome: isHomePath,
      navigateHome: vi.fn(),
      exitApp: vi.fn(),
      reportError,
    });

    await flush();
    expect(reportError).toHaveBeenCalledWith(failure);
    expect(() => stop()).not.toThrow();
  });

  test("reports unregister failures", async () => {
    const failure = new Error("unregister failed");
    const reportError = vi.fn();
    const stop = connectAndroidBack({
      getPathname: () => "/",
      subscribe: vi.fn(async () => () => Promise.reject(failure)),
      dismissOverlay: () => "none",
      isHome: isHomePath,
      navigateHome: vi.fn(),
      exitApp: vi.fn(),
      reportError,
    });

    await flush();
    stop();
    await flush();
    expect(reportError).toHaveBeenCalledWith(failure);
  });
});
