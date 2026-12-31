<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    subtitle?: string;
    size?: "small" | "medium" | "large";
    color?: "surface" | "primary" | "secondary" | "tertiary";
    /** Heading level for the title element (page heading = 1). */
    headingLevel?: 1 | 2 | 3 | 4;
    leading?: Snippet;
    actions?: Snippet;
    class?: string;
  }

  const {
    title,
    subtitle,
    size = "small",
    color = "surface",
    headingLevel = 1,
    leading,
    actions,
    class: className = "",
  }: Props = $props();

  const titleScale = $derived(
    size === "large" ? "headline-medium" : size === "medium" ? "headline-small" : "title-large",
  );
</script>

<header class="appbar {className}" data-size={size} data-color={color}>
  {#if leading !== undefined}
    <div class="appbar__leading">{@render leading()}</div>
  {/if}
  <div class="appbar__titles">
    <svelte:element this={`h${headingLevel}`} class={`appbar__title md-typescale-${titleScale}`}>
      {title}
    </svelte:element>
    {#if subtitle !== undefined}
      <p class="appbar__subtitle md-typescale-body-medium">{subtitle}</p>
    {/if}
  </div>
  {#if actions !== undefined}
    <div class="appbar__actions">{@render actions()}</div>
  {/if}
</header>

<style>
  .appbar {
    --appbar-bg: var(--md-sys-color-surface);
    --appbar-fg: var(--md-sys-color-on-surface);
    --appbar-muted: var(--md-sys-color-on-surface-variant);
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-2);
    /* The bar paints behind the status bar and side cutouts; its content
       clears them through the safe-area insets. */
    min-height: calc(var(--md-comp-appbar-small-height) + var(--swarm-safe-top, 0px));
    padding-top: calc(var(--md-sys-space-2) + var(--swarm-safe-top, 0px));
    padding-right: calc(var(--md-sys-space-4) + var(--swarm-safe-right, 0px));
    padding-bottom: var(--md-sys-space-2);
    padding-left: calc(var(--md-sys-space-4) + var(--swarm-safe-left, 0px));
    background: var(--appbar-bg);
    color: var(--appbar-fg);
  }

  .appbar[data-size="medium"] {
    min-height: calc(var(--md-comp-appbar-medium-height) + var(--swarm-safe-top, 0px));
    align-items: flex-end;
  }

  .appbar[data-size="large"] {
    min-height: calc(var(--md-comp-appbar-large-height) + var(--swarm-safe-top, 0px));
    align-items: flex-end;
    padding-bottom: var(--md-sys-space-4);
  }

  .appbar[data-color="primary"] {
    --appbar-bg: var(--md-sys-color-primary);
    --appbar-fg: var(--md-sys-color-on-primary);
    --appbar-muted: var(--md-sys-color-on-primary);
  }

  .appbar[data-color="secondary"] {
    --appbar-bg: var(--md-sys-color-secondary-container);
    --appbar-fg: var(--md-sys-color-on-secondary-container);
    --appbar-muted: var(--md-sys-color-on-secondary-container);
  }

  .appbar[data-color="tertiary"] {
    --appbar-bg: var(--md-sys-color-tertiary-container);
    --appbar-fg: var(--md-sys-color-on-tertiary-container);
    --appbar-muted: var(--md-sys-color-on-tertiary-container);
  }

  .appbar__leading,
  .appbar__actions {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-1);
    flex: none;
  }

  .appbar__leading {
    color: var(--appbar-fg);
  }

  /* Standard icon buttons inherit the bar foreground so actions keep contrast
     on container color roles such as primary. */
  .appbar :global(.icon-button[data-variant="standard"]) {
    --icon-button-fg: var(--appbar-fg);
  }

  .appbar__titles {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .appbar__title {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .appbar__subtitle {
    margin: 0;
    color: var(--appbar-muted);
    overflow-wrap: anywhere;
  }
</style>
