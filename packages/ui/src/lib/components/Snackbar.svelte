<script lang="ts">
  import IconButton from "./IconButton.svelte";

  interface Props {
    open: boolean;
    message: string;
    actionLabel?: string;
    onaction?: () => void;
    dismissLabel?: string;
    ondismiss?: () => void;
    /** Errors use `alert` for assertive announcement; status uses `status`. */
    role?: "status" | "alert";
    class?: string;
  }

  const {
    open,
    message,
    actionLabel,
    onaction,
    dismissLabel,
    ondismiss,
    role = "status",
    class: className = "",
  }: Props = $props();
</script>

{#if open}
  <div class="snackbar-host">
    <div
      class="snackbar {className}"
      {role}
      aria-live={role === "alert" ? "assertive" : "polite"}
      aria-atomic="true"
    >
      <p class="snackbar__message md-typescale-body-medium">{message}</p>
      {#if actionLabel !== undefined && onaction !== undefined}
        <button
          type="button"
          class="snackbar__action md-typescale-label-large"
          onclick={() => onaction()}
        >
          {actionLabel}
        </button>
      {/if}
      {#if dismissLabel !== undefined && ondismiss !== undefined}
        <span class="snackbar__dismiss">
          <IconButton icon="close" label={dismissLabel} size="sm" onclick={() => ondismiss()} />
        </span>
      {/if}
    </div>
  </div>
{/if}

<style>
  .snackbar-host {
    position: fixed;
    inset-inline: 0;
    inset-block-end: var(--md-sys-space-5);
    z-index: 80;
    display: flex;
    justify-content: center;
    padding-inline: var(--md-sys-space-4);
    pointer-events: none;
  }

  .snackbar {
    pointer-events: auto;
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-3);
    width: fit-content;
    min-width: min(100%, var(--md-comp-snackbar-min-width));
    max-width: var(--md-comp-snackbar-max-width);
    padding-block: var(--md-sys-space-2);
    padding-inline: var(--md-sys-space-4) var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-extra-small);
    background: var(--md-sys-color-inverse-surface);
    color: var(--md-sys-color-inverse-on-surface);
    box-shadow: var(--md-sys-elevation-level3);
  }

  /* The standard icon button inherits `on-surface-variant`, which disappears
     on the dark inverse-surface snackbar. Use the snackbar's own content
     color for the dismiss control and its state layer. */
  .snackbar__dismiss :global(.icon-button[data-variant="standard"]) {
    --icon-button-fg: var(--md-sys-color-inverse-on-surface);
  }

  .snackbar__message {
    flex: 1;
    margin: 0;
    padding-block: var(--md-sys-space-2);
    overflow-wrap: anywhere;
  }

  .snackbar__action {
    flex: none;
    min-height: var(--md-comp-icon-button-size);
    padding-inline: var(--md-sys-space-3);
    border: none;
    border-radius: var(--md-sys-shape-corner-full);
    background: transparent;
    color: var(--md-sys-color-inverse-primary);
    font-family: inherit;
    cursor: pointer;
  }

  .snackbar__action:hover {
    background: color-mix(
      in srgb,
      currentColor calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }
</style>
