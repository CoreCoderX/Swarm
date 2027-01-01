<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { resolve } from "$app/paths";
  import { page } from "$app/state";

  import { dismissTopOverlay } from "@swarm/ui";

  import "@swarm/ui/styles.css";

  import {
    exitApp,
    getAppPlatform,
    getSafeAreaInsets,
    subscribeAndroidBackButton,
  } from "#lib/ipc/index.ts";
  import { connectAndroidBack, isHomePath } from "#lib/layout/back.ts";
  import { watchSafeAreaInsets } from "#lib/layout/safeArea.ts";
  import { viewport } from "#lib/layout/viewport.svelte.ts";
  import { errorToasts } from "#lib/state/errors.svelte.ts";

  import type { LayoutProps } from "./$types";

  const { children }: LayoutProps = $props();

  onMount(() => {
    let disposed = false;
    let stopBack: (() => void) | null = null;

    // Shared viewport measurements drive the shell navigation, adaptive
    // dialogs, and compact torrent layout; native insets keep edge-to-edge
    // content clear of Android system bars and display cutouts.
    const detachViewport = viewport.attach(window);
    const stopSafeArea = watchSafeAreaInsets(document.documentElement, window, getSafeAreaInsets);

    // Register the back listener at the root so it also covers routes outside
    // the app shell (the /gallery route has no bottom navigation). Android's
    // back gesture closes the topmost overlay, returns non-home routes to
    // torrents, and exits only from the home route.
    void getAppPlatform()
      .then((platform) => {
        if (disposed || platform !== "android") {
          return;
        }
        stopBack = connectAndroidBack({
          getPathname: () => page.url.pathname,
          subscribe: subscribeAndroidBackButton,
          dismissOverlay: dismissTopOverlay,
          isHome: isHomePath,
          navigateHome: () => goto(resolve("/(app)")),
          exitApp,
          reportError: (error) => {
            errorToasts.push(error);
          },
        });
      })
      .catch(() => {
        // Without platform detection the system handles back itself; the app
        // shell still reports platform failures when it mounts.
      });

    return () => {
      disposed = true;
      stopBack?.();
      stopSafeArea();
      detachViewport();
    };
  });
</script>

{@render children()}
