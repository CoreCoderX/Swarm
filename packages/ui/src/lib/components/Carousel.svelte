<script lang="ts">
  import { clamp, isRtl } from "../internal/dom.js";
  import CarouselItem from "./CarouselItem.svelte";
  import IconButton from "./IconButton.svelte";
  import type { CarouselSlide } from "./types.js";

  interface Props {
    /** Accessible name of the carousel region. */
    label: string;
    previousLabel: string;
    nextLabel: string;
    slides: readonly CarouselSlide[];
    onaction?: (slide: CarouselSlide) => void;
    /** Wrap from the last slide to the first and back. */
    loop?: boolean;
    class?: string;
  }

  const {
    label,
    previousLabel,
    nextLabel,
    slides,
    onaction,
    loop = false,
    class: className = "",
  }: Props = $props();

  let index = $state(0);
  let carouselEl: HTMLElement | undefined = $state();

  const count = $derived(slides.length);
  const current = $derived(count === 0 ? -1 : clamp(index, 0, count - 1));
  const atStart = $derived(!loop && current <= 0);
  const atEnd = $derived(!loop && current >= count - 1);

  function go(next: number): void {
    if (count === 0) {
      return;
    }
    if (loop) {
      index = ((next % count) + count) % count;
    } else {
      index = clamp(next, 0, count - 1);
    }
  }

  function handleKeydown(event: KeyboardEvent): void {
    if (event.altKey || event.ctrlKey || event.metaKey) {
      return;
    }
    const rtl = isRtl(carouselEl ?? null);
    switch (event.key) {
      case "ArrowRight":
        event.preventDefault();
        go(current + (rtl ? -1 : 1));
        break;
      case "ArrowLeft":
        event.preventDefault();
        go(current + (rtl ? 1 : -1));
        break;
      case "Home":
        event.preventDefault();
        go(0);
        break;
      case "End":
        event.preventDefault();
        go(count - 1);
        break;
      default:
        break;
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (arrow keys work while focus is inside the carousel) -->
<section
  bind:this={carouselEl}
  class="carousel {className}"
  aria-roledescription="carousel"
  aria-label={label}
  onkeydown={handleKeydown}
>
  <div class="carousel__viewport">
    <ul class="carousel__track" style:--carousel-index={current} aria-live="off">
      {#each slides as slide, slideIndex (slide.id)}
        <li class="carousel__slide" inert={slideIndex !== current}>
          <CarouselItem
            title={slide.title}
            supporting={slide.supporting}
            icon={slide.icon}
            actionLabel={slide.actionLabel}
            onaction={onaction === undefined ? undefined : () => onaction(slide)}
          />
        </li>
      {/each}
    </ul>
  </div>
  <div class="carousel__controls">
    <IconButton
      icon="chevron_left"
      label={previousLabel}
      mirror
      disabled={atStart}
      onclick={() => go(current - 1)}
    />
    <p class="carousel__status md-typescale-label-medium md-numeric" aria-live="polite">
      {count === 0 ? 0 : current + 1} / {count}
    </p>
    <IconButton
      icon="chevron_right"
      label={nextLabel}
      mirror
      disabled={atEnd}
      onclick={() => go(current + 1)}
    />
  </div>
</section>

<style>
  .carousel {
    display: grid;
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  .carousel__viewport {
    overflow: hidden;
    border-radius: var(--md-sys-shape-corner-extra-large);
  }

  .carousel__track {
    --carousel-index: 0;
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    transform: translateX(calc(var(--carousel-index) * -100%));
    transition: transform var(--md-sys-motion-duration-spatial-default)
      var(--md-sys-motion-spring-spatial-default);
  }

  :global([dir="rtl"]) .carousel__track {
    transform: translateX(calc(var(--carousel-index) * 100%));
  }

  .carousel__slide {
    flex: 0 0 100%;
    min-width: 0;
  }

  .carousel__controls {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--md-sys-space-4);
  }

  .carousel__status {
    margin: 0;
    min-width: 3rem;
    text-align: center;
    color: var(--md-sys-color-on-surface-variant);
  }
</style>
