<script lang="ts">
  import type { Snippet } from "svelte";

  import { Icon, type IconName } from "../icons/index.js";
  import Button from "./Button.svelte";

  interface Props {
    title: string;
    supporting?: string | undefined;
    icon?: IconName | undefined;
    /** Label of the optional action button; renders only with `onaction`. */
    actionLabel?: string | undefined;
    onaction?: (() => void) | undefined;
    children?: Snippet;
    class?: string;
  }

  const {
    title,
    supporting,
    icon,
    actionLabel,
    onaction,
    children,
    class: className = "",
  }: Props = $props();
</script>

<article class="carousel-item {className}">
  {#if icon !== undefined}
    <div class="carousel-item__media" aria-hidden="true">
      <Icon name={icon} size="xl" />
    </div>
  {/if}
  <div class="carousel-item__text">
    <h3 class="carousel-item__title md-typescale-title-large">{title}</h3>
    {#if supporting !== undefined}
      <p class="carousel-item__supporting md-typescale-body-medium">{supporting}</p>
    {/if}
  </div>
  {#if children !== undefined}
    <div class="carousel-item__content">{@render children()}</div>
  {/if}
  {#if actionLabel !== undefined && onaction !== undefined}
    <div class="carousel-item__actions">
      <Button variant="tonal" onclick={() => onaction()}>{actionLabel}</Button>
    </div>
  {/if}
</article>

<style>
  .carousel-item {
    display: flex;
    flex-direction: column;
    gap: var(--md-sys-space-4);
    height: 100%;
    min-height: 14rem;
    padding: var(--md-sys-space-5);
    border-radius: var(--md-sys-shape-corner-extra-large);
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-on-surface);
    overflow-wrap: anywhere;
  }

  .carousel-item__media {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 5rem;
    height: 5rem;
    border-radius: var(--md-sys-shape-corner-large);
    background: var(--md-sys-color-primary-container);
    color: var(--md-sys-color-on-primary-container);
  }

  .carousel-item__text {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .carousel-item__title {
    margin: 0;
  }

  .carousel-item__supporting {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
  }

  .carousel-item__content {
    color: var(--md-sys-color-on-surface-variant);
  }

  .carousel-item__actions {
    margin-block-start: auto;
    display: flex;
    justify-content: flex-end;
  }
</style>
