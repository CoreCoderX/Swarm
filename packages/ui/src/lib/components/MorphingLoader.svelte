<script lang="ts">
  import {
    MorphPathBuilder,
    buildMorphSequence,
    createMaterialShapes,
    cubicsToSvgPath,
    DETERMINATE_LOADING_ORDER,
    INDETERMINATE_LOADING_ORDER,
    type Morph,
  } from "../shapes/index.js";
  import { clamp } from "../internal/dom.js";
  import { FramePacer, FULL_FPS } from "../internal/framePacer.js";

  type PacedFps = 60 | 30;
  import { createReducedMotion } from "../internal/media.svelte.js";
  import { determinatePhase, loaderPhase } from "../progress/schedule.js";

  interface Props {
    /** Accessible name of the loading indicator. */
    label: string;
    /** Outer size in CSS pixels (square). */
    size?: number;
    /** Plain shape, or shape contained in a rounded surface. */
    variant?: "plain" | "contained";
    /** Progress in [0, 100]; omit for the looping indeterminate indicator. */
    value?: number;
    class?: string;
  }

  const { label, size = 64, variant = "plain", value, class: className = "" }: Props = $props();

  // Shapes and morph sequences are immutable and expensive to derive, so they
  // are shared across every loader instance.
  const shapes = createMaterialShapes();
  const indeterminateMorphs: readonly Morph[] = buildMorphSequence(
    INDETERMINATE_LOADING_ORDER.map((key) => shapes[key]),
    true,
  );
  const determinateMorphs: readonly Morph[] = buildMorphSequence(
    DETERMINATE_LOADING_ORDER.map((key) => shapes[key]),
    false,
  );
  const staticReducedPath = cubicsToSvgPath(
    shapes.softBurst.cubics,
    (x, y) => ({ x: 6 + x * 88, y: 6 + y * 88 }),
    2,
  );

  const builder = new MorphPathBuilder();
  const reduced = createReducedMotion();

  let pathEl: SVGPathElement | undefined = $state();
  let rotatorEl: HTMLDivElement | undefined = $state();
  let pacedFps = $state<PacedFps>(FULL_FPS);

  const determinate = $derived(value !== undefined);
  const percent = $derived(value === undefined ? 0 : clamp(value, 0, 100));
  const pad = $derived(size * (variant === "contained" ? 0.3 : 0.14));
  const span = $derived(size - pad * 2);

  // Determinate progress renders a static path derived from the reported
  // value: the shape morphs from circle to soft burst and never animates on its
  // own, so it cannot imply progress that was not reported.
  const determinatePath = $derived.by(() => {
    if (!determinate) {
      return "";
    }
    const phase = determinatePhase(percent, determinateMorphs.length);
    const morph = determinateMorphs[phase.morphIndex];
    if (morph === undefined) {
      return "";
    }
    return builder.build(morph, phase.t, pad, span, 2);
  });

  $effect(() => {
    const isReduced = reduced.matches;
    const isDeterminate = determinate;
    const currentPad = pad;
    const currentSpan = span;
    if (isReduced || isDeterminate || typeof requestAnimationFrame !== "function") {
      pacedFps = FULL_FPS;
      return;
    }

    const pacer = new FramePacer();
    let visibleFps: PacedFps = FULL_FPS;
    let raf = 0;
    let startedAt = 0;
    let lastNow = 0;

    const draw = (elapsedMs: number): void => {
      const phase = loaderPhase(elapsedMs);
      const morph = indeterminateMorphs[phase.morphIndex];
      if (morph !== undefined && pathEl !== undefined) {
        pathEl.setAttribute("d", builder.build(morph, phase.t, currentPad, currentSpan, 2));
      }
      if (rotatorEl !== undefined) {
        rotatorEl.style.transform = `rotate(${phase.rotationDeg.toFixed(2)}deg)`;
      }
    };

    const tick = (now: number): void => {
      const elapsed = now - startedAt;
      if (lastNow !== 0) {
        pacer.observeFrame(now - lastNow);
        if (pacer.fps !== visibleFps) {
          visibleFps = pacer.fps;
          pacedFps = visibleFps;
        }
      }
      lastNow = now;
      if (pacer.shouldRender(elapsed)) {
        draw(elapsed);
      }
      raf = requestAnimationFrame(tick);
    };

    pacedFps = FULL_FPS;
    startedAt = performance.now();
    draw(0);
    pacer.shouldRender(0);
    raf = requestAnimationFrame(tick);

    return () => {
      cancelAnimationFrame(raf);
    };
  });
</script>

<div
  class="loader {className}"
  data-component="morphing-loader"
  data-variant={variant}
  data-state={determinate ? "determinate" : "indeterminate"}
  data-reduced-motion={reduced.matches ? "static" : "animated"}
  data-fps={determinate || reduced.matches ? undefined : pacedFps}
  role="progressbar"
  aria-label={label}
  aria-valuemin={0}
  aria-valuemax={100}
  aria-valuenow={determinate ? Math.round(percent) : undefined}
  style:--loader-size={`${size}px`}
>
  {#if determinate}
    <svg class="loader__svg" viewBox={`0 0 ${size} ${size}`} aria-hidden="true" focusable="false">
      <path class="loader__shape" d={determinatePath} />
    </svg>
  {:else if reduced.matches}
    <svg class="loader__svg" viewBox="0 0 100 100" aria-hidden="true" focusable="false">
      <path class="loader__shape" d={staticReducedPath} />
    </svg>
  {:else}
    <div class="loader__rotator" bind:this={rotatorEl}>
      <svg class="loader__svg" viewBox={`0 0 ${size} ${size}`} aria-hidden="true" focusable="false">
        <path class="loader__shape" bind:this={pathEl} />
      </svg>
    </div>
  {/if}
</div>

<style>
  .loader {
    --loader-size: 64px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: var(--loader-size);
    height: var(--loader-size);
    color: var(--md-sys-color-primary);
  }

  .loader[data-variant="contained"] {
    border-radius: var(--md-sys-shape-corner-large);
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
  }

  .loader__rotator {
    width: 100%;
    height: 100%;
    transform-origin: 50% 50%;
    will-change: transform;
  }

  .loader__svg {
    display: block;
    width: 100%;
    height: 100%;
  }

  .loader__shape {
    fill: currentColor;
  }
</style>
