<script lang="ts">
  import type { Snippet } from "svelte";

  import { modal } from "../internal/attachments.js";
  import IconButton from "./IconButton.svelte";

  interface Props {
    open: boolean;
    title: string;
    children: Snippet;
    /** Footer actions rendered at the bottom of the sheet (usually Buttons). */
    actions?: Snippet | undefined;
    onclose: () => void;
    closeLabel: string;
    /** Escape, backdrop tap and close button dismiss the sheet when true. */
    dismissible?: boolean;
    role?: "dialog" | "alertdialog";
    class?: string;
  }

  const {
    open,
    title,
    children,
    actions,
    onclose,
    closeLabel,
    dismissible = true,
    role = "dialog",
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
  <div class="scrim">
    <button
      type="button"
      class="scrim__backdrop"
      tabindex="-1"
      aria-label={closeLabel}
      disabled={!dismissible}
      onclick={close}
    ></button>
    <div
      class="sheet {className}"
      {role}
      aria-modal="true"
      aria-labelledby={titleId}
      tabindex="-1"
      {@attach modalAttachment}
    >
      <div class="sheet__handle" aria-hidden="true"></div>
      <div class="sheet__header">
        <h2 id={titleId} class="md-typescale-title-large sheet__title">{title}</h2>
        {#if dismissible}
          <IconButton icon="close" label={closeLabel} onclick={onclose} />
        {/if}
      </div>
      <div class="sheet__body md-typescale-body-medium">{@render children()}</div>
      {#if actions !== undefined}
        <footer class="sheet__actions">{@render actions()}</footer>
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
    align-items: flex-end;
    justify-content: center;
    /* Keep the sheet clear of the status bar and side cutouts; the dim layer
       still covers the full window. */
    padding-top: var(--swarm-safe-top, 0px);
    padding-right: var(--swarm-safe-right, 0px);
    padding-left: var(--swarm-safe-left, 0px);
  }

  .scrim__backdrop {
    position: absolute;
    inset: 0;
    border: none;
    padding: 0;
    background: color-mix(in srgb, var(--md-sys-color-scrim) 40%, transparent);
    cursor: default;
  }

  .sheet {
    position: relative;
    z-index: 1;
    width: min(100%, 40rem);
    max-height: min(85vh, 36rem);
    max-height: min(85dvh, 36rem);
    overflow-y: auto;
    /* The bottom safe inset lives inside the sheet so its surface extends
       behind the gesture bar while actions stay reachable. */
    padding: var(--md-sys-space-2) var(--md-sys-space-5)
      calc(var(--md-sys-space-6) + var(--swarm-safe-bottom, 0px));
    border-start-start-radius: var(--md-sys-shape-corner-extra-large);
    border-start-end-radius: var(--md-sys-shape-corner-extra-large);
    background: var(--md-sys-color-surface-container-low);
    color: var(--md-sys-color-on-surface);
    box-shadow: var(--md-sys-elevation-level2);
    display: grid;
    gap: var(--md-sys-space-3);
    outline: none;
  }

  .sheet__handle {
    justify-self: center;
    width: 2rem;
    height: var(--md-sys-space-1);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-outline-variant);
  }

  .sheet__header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--md-sys-space-3);
  }

  .sheet__title {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .sheet__body {
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .sheet__actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--md-sys-space-2);
    padding-top: var(--md-sys-space-2);
  }
</style>
