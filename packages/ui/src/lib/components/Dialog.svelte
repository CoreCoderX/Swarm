<script lang="ts">
  import type { Snippet } from "svelte";

  import { modal } from "../internal/attachments.js";
  import IconButton from "./IconButton.svelte";

  interface Props {
    open: boolean;
    title: string;
    children: Snippet;
    /** Action buttons rendered in the footer (usually Buttons). */
    actions?: Snippet | undefined;
    onclose: () => void;
    closeLabel: string;
    /** Escape, backdrop click and close button close the dialog when true. */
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
      class="dialog {className}"
      {role}
      aria-modal="true"
      aria-labelledby={titleId}
      tabindex="-1"
      {@attach modalAttachment}
    >
      <div class="dialog__header">
        <h2 id={titleId} class="md-typescale-headline-small dialog__title" {title}>
          {title}
        </h2>
        {#if dismissible}
          <IconButton icon="close" label={closeLabel} onclick={onclose} />
        {/if}
      </div>
      <div class="dialog__body md-typescale-body-medium">{@render children()}</div>
      {#if actions !== undefined}
        <footer class="dialog__actions">{@render actions()}</footer>
      {/if}
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 70;
    display: flex;
    align-items: center;
    justify-content: center;
    /* Stay clear of system bars and display cutouts on edge-to-edge windows
       while keeping the usual spacing on desktop. */
    padding-top: max(var(--md-sys-space-4), var(--swarm-safe-top, 0px));
    padding-right: max(var(--md-sys-space-4), var(--swarm-safe-right, 0px));
    padding-bottom: max(var(--md-sys-space-4), var(--swarm-safe-bottom, 0px));
    padding-left: max(var(--md-sys-space-4), var(--swarm-safe-left, 0px));
  }

  .scrim__backdrop {
    position: absolute;
    inset: 0;
    border: none;
    padding: 0;
    background: color-mix(in srgb, var(--md-sys-color-scrim) 40%, transparent);
    cursor: default;
  }

  .dialog {
    position: relative;
    z-index: 1;
    width: min(100%, var(--md-comp-dialog-max-width));
    max-height: calc(100% - var(--md-sys-space-6));
    overflow-y: auto;
    padding: var(--md-sys-space-6);
    border-radius: var(--md-sys-shape-corner-extra-large);
    background: var(--md-sys-color-surface-container-high);
    color: var(--md-sys-color-on-surface);
    box-shadow: var(--md-sys-elevation-level3);
    display: grid;
    gap: var(--md-sys-space-4);
    outline: none;
  }

  .dialog__header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--md-sys-space-3);
  }

  .dialog__title {
    margin: 0;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }

  .dialog__body {
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .dialog__actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--md-sys-space-2);
  }
</style>
