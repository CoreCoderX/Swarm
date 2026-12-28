<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    children: Snippet;
    variant?: "elevated" | "filled" | "outlined";
    /** When set the card is a single button-like surface; avoid nested controls. */
    onclick?: (event: MouseEvent | KeyboardEvent) => void;
    ariaLabel?: string;
    class?: string;
  }

  const {
    children,
    variant = "elevated",
    onclick,
    ariaLabel,
    class: className = "",
  }: Props = $props();

  function handleKeydown(event: KeyboardEvent): void {
    if (onclick === undefined || event.target !== event.currentTarget) {
      return;
    }
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onclick(event);
    }
  }

  function handleClick(event: MouseEvent): void {
    if (onclick === undefined) {
      return;
    }
    const target = event.target;
    const control =
      target instanceof Element
        ? target.closest("button, a[href], input, select, textarea, [role='button']")
        : null;
    if (control !== null && control !== event.currentTarget) {
      // Let nested controls handle their own clicks without activating the card.
      return;
    }
    onclick(event);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (the card acts as a button only when onclick is set) -->
<div
  class="card {className}"
  data-variant={variant}
  data-interactive={onclick !== undefined ? "true" : undefined}
  role={onclick === undefined ? undefined : "button"}
  tabindex={onclick === undefined ? undefined : 0}
  aria-label={ariaLabel}
  onclick={handleClick}
  onkeydown={handleKeydown}
>
  {@render children()}
</div>

<style>
  .card {
    display: grid;
    gap: var(--md-sys-space-3);
    padding: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container-low);
    color: var(--md-sys-color-on-surface);
    overflow: hidden;
  }

  .card[data-variant="elevated"] {
    box-shadow: var(--md-sys-elevation-level1);
  }

  .card[data-variant="filled"] {
    background: var(--md-sys-color-surface-container-highest);
    box-shadow: none;
  }

  /* AMOLED collapses every container role to pure black, so filled cards need
     an outline to stay distinguishable from the surface behind them. */
  :global([data-theme="amoled"]) .card[data-variant="filled"] {
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
  }

  .card[data-variant="outlined"] {
    background: var(--md-sys-color-surface);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
  }

  .card[data-interactive="true"] {
    cursor: pointer;
    transition:
      box-shadow var(--md-sys-motion-duration-effects-fast) var(--md-sys-motion-spring-effects-fast),
      transform var(--md-sys-motion-duration-spatial-fast) var(--md-sys-motion-spring-spatial-fast);
  }

  .card[data-interactive="true"]:hover {
    box-shadow: var(--md-sys-elevation-level2);
  }

  .card[data-interactive="true"]:active {
    transform: scale(0.99);
  }
</style>
