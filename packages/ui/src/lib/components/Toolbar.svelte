<script lang="ts">
  import type { Snippet } from "svelte";

  import { rovingToolbar } from "../internal/attachments.js";

  const toolbarRoving = rovingToolbar();

  interface Props {
    /** Accessible name of the toolbar. */
    label: string;
    variant?: "standard" | "floating" | "docked";
    orientation?: "horizontal" | "vertical";
    children: Snippet;
    class?: string;
  }

  const {
    label,
    variant = "standard",
    orientation = "horizontal",
    children,
    class: className = "",
  }: Props = $props();
</script>

<div
  class="toolbar {className}"
  role="toolbar"
  aria-label={label}
  aria-orientation={orientation}
  data-variant={variant}
  data-orientation={orientation}
  {@attach toolbarRoving}
>
  {@render children()}
</div>

<style>
  .toolbar {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-1);
    min-height: var(--md-comp-toolbar-height);
    padding: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-on-surface);
  }

  .toolbar[data-variant="standard"] {
    background: transparent;
    padding: 0;
    gap: var(--md-sys-space-2);
  }

  .toolbar[data-variant="floating"] {
    min-height: var(--md-comp-toolbar-floating-height);
    box-shadow: var(--md-sys-elevation-level2);
  }

  .toolbar[data-variant="docked"] {
    border-radius: 0;
    box-shadow: var(--md-sys-elevation-level2);
  }

  .toolbar[data-orientation="vertical"] {
    flex-direction: column;
    width: fit-content;
  }
</style>
