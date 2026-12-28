<script lang="ts">
  import type { Snippet } from "svelte";

  import { modal } from "../internal/attachments.js";
  import IconButton from "./IconButton.svelte";

  interface Props {
    open: boolean;
    title: string;
    children: Snippet;
    onclose: () => void;
    closeLabel: string;
    dismissible?: boolean;
    class?: string;
  }

  const {
    open,
    title,
    children,
    onclose,
    closeLabel,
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
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      tabindex="-1"
      {@attach modalAttachment}
    >
      <div class="sheet__handle" aria-hidden="true"></div>
      <header class="sheet__header">
        <h2 id={titleId} class="md-typescale-title-large sheet__title">{title}</h2>
        {#if dismissible}
          <IconButton icon="close" label={closeLabel} onclick={onclose} />
        {/if}
      </header>
      <div class="sheet__body md-typescale-body-medium">{@render children()}</div>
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
    overflow-y: auto;
    padding: var(--md-sys-space-2) var(--md-sys-space-5) var(--md-sys-space-6);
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
</style>
