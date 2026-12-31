<script lang="ts">
  import { onMount } from "svelte";

  import "@swarm/ui/styles.css";

  import { getSafeAreaInsets } from "#lib/ipc/index.ts";
  import { watchSafeAreaInsets } from "#lib/layout/safeArea.ts";
  import { viewport } from "#lib/layout/viewport.svelte.ts";

  import type { LayoutProps } from "./$types";

  const { children }: LayoutProps = $props();

  onMount(() => {
    // Shared viewport measurements drive the shell navigation, adaptive
    // dialogs, and compact torrent layout; native insets keep edge-to-edge
    // content clear of Android system bars and display cutouts.
    const detachViewport = viewport.attach(window);
    const stopSafeArea = watchSafeAreaInsets(document.documentElement, window, getSafeAreaInsets);
    return () => {
      stopSafeArea();
      detachViewport();
    };
  });
</script>

{@render children()}
