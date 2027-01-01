<script lang="ts">
  import type { Snippet } from "svelte";

  import { modal } from "../internal/attachments.js";
  import IconButton from "./IconButton.svelte";

  interface Props {
    open: boolean;
    title: string;
    children: Snippet;
    /** Footer actions (usually Buttons). */
    actions?: Snippet | undefined;
    onclose: () => void;
    closeLabel: string;
    /** Logical edge; flips automatically in RTL layouts. */
    side?: "start" | "end";
    dismissible?: boolean;
    class?: string;
  }

  const {
    open,
    title,
    children,
    actions,
    onclose,
    closeLabel,
    side = "end",
    dismissible = true,
    class: className = "",
  }: Props = $props();

  const uid = $props.id();
  const titleId = `${uid}-title`;
  const modalAttachment = modal(() => ({ dismissible, onclose }));

  function close(): void {
    if (dismissible) {
      onclose();
    }
  }
</script>

{#if open}
  <div class="scrim" data-side={side}>
    <button
      type="button"
      class="scrim__backdrop"
      tabindex="-1"
      aria-label={closeLabel}
      disabled={!dismissible}
      onclick={close}
    ></button>
    <div
      class="side-sheet {className}"
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      tabindex="-1"
      {@attach modalAttachment}
    >
      <div class="side-sheet__header">
        <h2 id={titleId} class="md-typescale-title-large side-sheet__title">{title}</h2>
        {#if dismissible}
          <IconButton icon="close" label={closeLabel} onclick={onclose} />
        {/if}
      </div>
      <div class="side-sheet__body md-typescale-body-medium">{@render children()}</div>
      {#if actions !== undefined}
        <footer class="side-sheet__actions">{@render actions()}</footer>
      {/if}
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 65;
    display: flex;
  }

  .scrim[data-side="end"] {
    justify-content: flex-end;
  }

  .scrim[data-side="start"] {
    justify-content: flex-start;
  }

  .scrim__backdrop {
    position: absolute;
    inset: 0;
    border: none;
    padding: 0;
    background: color-mix(in srgb, var(--md-sys-color-scrim) 40%, transparent);
    cursor: default;
  }

  .side-sheet {
    position: relative;
    z-index: 1;
    /* Clamp to the viewport so the sheet never overflows narrow windows. */
    width: min(100%, var(--md-comp-sheet-side-width));
    max-width: 100%;
    height: 100%;
    overflow-y: auto;
    /* The surface extends behind system bars and cutouts; content is padded
       away from every edge that can be obstructed. */
    padding-top: calc(var(--md-sys-space-5) + var(--swarm-safe-top, 0px));
    padding-bottom: calc(var(--md-sys-space-5) + var(--swarm-safe-bottom, 0px));
    padding-left: max(var(--md-sys-space-5), var(--swarm-safe-left, 0px));
    padding-right: max(var(--md-sys-space-5), var(--swarm-safe-right, 0px));
    background: var(--md-sys-color-surface-container-low);
    color: var(--md-sys-color-on-surface);
    box-shadow: var(--md-sys-elevation-level2);
    display: flex;
    flex-direction: column;
    gap: var(--md-sys-space-4);
    outline: none;
  }

  .scrim[data-side="end"] .side-sheet {
    border-start-start-radius: var(--md-sys-shape-corner-large);
    border-end-start-radius: var(--md-sys-shape-corner-large);
  }

  .scrim[data-side="start"] .side-sheet {
    border-start-end-radius: var(--md-sys-shape-corner-large);
    border-end-end-radius: var(--md-sys-shape-corner-large);
  }

  .side-sheet__header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--md-sys-space-3);
  }

  .side-sheet__title {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .side-sheet__body {
    flex: 1;
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .side-sheet__actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--md-sys-space-2);
  }
</style>
