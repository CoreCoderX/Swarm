<script lang="ts">
  import {
    COLOR_ROLES,
    ICON_PATHS,
    Icon,
    Morph,
    MorphPathBuilder,
    SHAPE_SCALE,
    SPRING_CURVES,
    SPRING_SPECS,
    TYPE_SCALE,
    colorVar,
    createMaterialShapes,
    cubicsToSvgPath,
    truncateText,
    type ColorRole,
    type IconName,
    type SpringName,
  } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type { MessageKey } from "#lib/i18n/messages.ts";

  const colorPairs: readonly (readonly [ColorRole, ColorRole])[] = [
    ["primary", "onPrimary"],
    ["primaryContainer", "onPrimaryContainer"],
    ["secondary", "onSecondary"],
    ["secondaryContainer", "onSecondaryContainer"],
    ["tertiary", "onTertiary"],
    ["tertiaryContainer", "onTertiaryContainer"],
    ["error", "onError"],
    ["errorContainer", "onErrorContainer"],
    ["surface", "onSurface"],
    ["surfaceContainer", "onSurface"],
    ["surfaceContainerHighest", "onSurface"],
    ["inverseSurface", "inverseOnSurface"],
  ];

  const typeRoles = Object.keys(TYPE_SCALE) as (keyof typeof TYPE_SCALE)[];
  const shapeRoles = Object.keys(SHAPE_SCALE) as (keyof typeof SHAPE_SCALE)[];
  const iconNames = Object.keys(ICON_PATHS) as IconName[];

  const shapes = createMaterialShapes();
  const shapeNames = Object.keys(shapes) as (keyof typeof shapes)[];
  const shapePaths = shapeNames.map((name) => ({
    name,
    path: cubicsToSvgPath(shapes[name].cubics, (x, y) => ({ x: 4 + x * 40, y: 4 + y * 40 }), 1),
  }));

  const morph = new Morph(shapes.softBurst, shapes.cookie9);
  const builder = new MorphPathBuilder();
  let morphEnd = $state(false);
  const morphPath = $derived(builder.build(morph, morphEnd ? 1 : 0, 6, 84, 2));

  const motionLabels: Record<SpringName, MessageKey> = {
    spatialFast: "gallery.foundations.motionSpatialFast",
    spatialDefault: "gallery.foundations.motionSpatialDefault",
    spatialSlow: "gallery.foundations.motionSpatialSlow",
    effectsFast: "gallery.foundations.motionEffectsFast",
    effectsDefault: "gallery.foundations.motionEffectsDefault",
    effectsSlow: "gallery.foundations.motionEffectsSlow",
  };
  const motionNames = Object.keys(SPRING_SPECS) as SpringName[];
  let motionOn = $state<Partial<Record<SpringName, boolean>>>({});

  function toggleMotion(name: SpringName): void {
    motionOn = { ...motionOn, [name]: !motionOn[name] };
  }

  const truncated = truncateText(t("gallery.foundations.truncateSample"), 24);
</script>

<section class="foundations" aria-labelledby="foundations-title" data-gallery-section="foundations">
  <h2 id="foundations-title" class="md-typescale-headline-medium">
    {t("gallery.foundations.title")}
  </h2>

  <article class="panel" data-gallery-component="tokens-colors">
    <h3 class="md-typescale-title-large">{t("gallery.foundations.colors")}</h3>
    <p class="hint md-typescale-body-medium">{t("gallery.foundations.colorsHint")}</p>
    <ul class="swatches">
      {#each colorPairs as [background, foreground] (background)}
        <li
          class="swatch"
          style:--swatch={colorVar(background)}
          style:--swatch-on={colorVar(foreground)}
        >
          <span class="swatch__name md-typescale-label-medium">{background}</span>
          <span class="swatch__sample md-typescale-body-small">{foreground}</span>
        </li>
      {/each}
      {#each ["outline", "outlineVariant", "scrim", "shadow"] as const as role (role)}
        <li class="swatch-item">
          <span class="swatch swatch--strip" style:--swatch={colorVar(role)} aria-hidden="true"
          ></span>
          <span class="swatch-item__name md-typescale-label-medium">{role}</span>
        </li>
      {/each}
    </ul>
    <p class="role-count md-typescale-body-small">
      {t("gallery.foundations.roleCount", { roles: COLOR_ROLES.length })}
    </p>
  </article>

  <article class="panel" data-gallery-component="tokens-typescale">
    <h3 class="md-typescale-title-large">{t("gallery.foundations.typescale")}</h3>
    <ul class="type-list">
      {#each typeRoles as role (role)}
        <li class="type-row">
          <span class="type-meta md-typescale-label-medium">{role}</span>
          <span class={`md-typescale-${role} type-sample`}>
            {t("gallery.foundations.typescaleSample")}
          </span>
        </li>
      {/each}
    </ul>
  </article>

  <article class="panel" data-gallery-component="tokens-shapes">
    <h3 class="md-typescale-title-large">{t("gallery.foundations.shapes")}</h3>
    <p class="hint md-typescale-body-medium">{t("gallery.foundations.shapesHint")}</p>
    <ul class="shape-scale">
      {#each shapeRoles as name (name)}
        <li class="shape-item">
          <span
            class="shape-block"
            style:border-radius={`var(--md-sys-shape-corner-${name})`}
            aria-hidden="true"
          ></span>
          <span class="md-typescale-label-medium">{name}</span>
        </li>
      {/each}
    </ul>
    <ul class="shape-grid">
      {#each shapePaths as shape (shape.name)}
        <li class="shape-card">
          <svg viewBox="0 0 48 48" class="shape-svg" aria-hidden="true">
            <path d={shape.path} />
          </svg>
          <span class="md-typescale-label-small">{shape.name}</span>
        </li>
      {/each}
    </ul>
  </article>

  <article class="panel" data-gallery-component="tokens-icons">
    <h3 class="md-typescale-title-large">{t("gallery.foundations.icons")}</h3>
    <p class="hint md-typescale-body-medium">{t("gallery.foundations.iconsHint")}</p>
    <ul class="icon-grid">
      {#each iconNames as name (name)}
        <li class="icon-item">
          <Icon {name} />
          <span class="md-typescale-label-small">{name}</span>
        </li>
      {/each}
    </ul>
  </article>

  <article class="panel" data-gallery-component="tokens-motion">
    <h3 class="md-typescale-title-large">{t("gallery.foundations.motion")}</h3>
    <p class="hint md-typescale-body-medium">{t("gallery.foundations.motionHint")}</p>
    <ul class="motion-list">
      {#each motionNames as name (name)}
        <li class="motion-row" data-spring={name}>
          <div class="motion-meta">
            <span class="md-typescale-label-large">{t(motionLabels[name])}</span>
            <span class="md-typescale-body-small motion-values md-numeric">
              ζ {SPRING_SPECS[name].dampingRatio} · k {SPRING_SPECS[name].stiffness} · {SPRING_CURVES[
                name
              ].durationMs} ms
            </span>
          </div>
          <div class="motion-track" aria-hidden="true">
            <span class="motion-dot" data-on={motionOn[name] ? "true" : "false"}></span>
          </div>
          <button
            type="button"
            class="demo-button md-typescale-label-large"
            onclick={() => toggleMotion(name)}
          >
            {motionOn[name]
              ? t("gallery.foundations.motionReplay")
              : t("gallery.foundations.motionPlay")}
          </button>
        </li>
      {/each}
    </ul>
  </article>

  <div class="two-col">
    <article class="panel" data-gallery-component="shapes-morph">
      <h3 class="md-typescale-title-large">{t("gallery.foundations.morphing")}</h3>
      <p class="hint md-typescale-body-medium">{t("gallery.foundations.morphingHint")}</p>
      <div class="morph-stage">
        <svg viewBox="0 0 96 96" class="morph-svg" aria-hidden="true">
          <path d={morphPath} />
        </svg>
        <button
          type="button"
          class="demo-button md-typescale-label-large"
          onclick={() => (morphEnd = !morphEnd)}
        >
          {t("gallery.foundations.morphToggle")}
        </button>
        <span class="md-typescale-body-small">
          {morphEnd ? t("gallery.foundations.morphEnd") : t("gallery.foundations.morphStart")}
        </span>
      </div>
    </article>

    <article class="panel" data-gallery-component="text-truncate">
      <h3 class="md-typescale-title-large">{t("gallery.foundations.text")}</h3>
      <p class="md-typescale-body-medium">{truncated}</p>
      <p class="hint md-typescale-body-small">{t("gallery.foundations.truncated")}</p>
    </article>
  </div>
</section>

<style>
  .foundations {
    display: grid;
    gap: var(--md-sys-space-5);
  }

  .panel {
    background: var(--md-sys-color-surface-container-low);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    border-radius: var(--md-sys-shape-corner-large);
    padding: var(--md-sys-space-5);
    display: grid;
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  h2,
  h3,
  p,
  ul {
    margin: 0;
  }

  .hint {
    color: var(--md-sys-color-on-surface-variant);
  }

  .swatches {
    list-style: none;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(10.5rem, 1fr));
    gap: var(--md-sys-space-3);
  }

  .swatch {
    display: flex;
    flex-direction: column;
    gap: var(--md-sys-space-1);
    padding: var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--swatch);
    color: var(--swatch-on);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    overflow-wrap: anywhere;
  }

  .swatch-item {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .swatch--strip {
    min-height: var(--md-sys-space-8);
    background: var(--swatch);
  }

  .swatch-item__name {
    color: var(--md-sys-color-on-surface);
  }

  .role-count {
    color: var(--md-sys-color-on-surface-variant);
  }

  .type-list {
    list-style: none;
    padding: 0;
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .type-row {
    display: grid;
    grid-template-columns: minmax(8rem, 11rem) 1fr;
    align-items: baseline;
    gap: var(--md-sys-space-3);
    padding-block: var(--md-sys-space-1);
    border-block-end: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
  }

  .type-meta {
    color: var(--md-sys-color-on-surface-variant);
  }

  .type-sample {
    overflow-wrap: anywhere;
  }

  .shape-scale {
    list-style: none;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(5.5rem, 1fr));
    gap: var(--md-sys-space-3);
  }

  .shape-item {
    display: grid;
    justify-items: center;
    gap: var(--md-sys-space-1);
  }

  .shape-block {
    width: var(--md-sys-space-10);
    height: var(--md-sys-space-10);
    background: var(--md-sys-color-primary-container);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline);
  }

  .shape-grid {
    list-style: none;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(5rem, 1fr));
    gap: var(--md-sys-space-2);
  }

  .shape-card {
    display: grid;
    justify-items: center;
    gap: var(--md-sys-space-1);
    padding: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-primary);
    overflow-wrap: anywhere;
    text-align: center;
  }

  .shape-card span {
    color: var(--md-sys-color-on-surface-variant);
  }

  .shape-svg {
    width: var(--md-sys-space-10);
    height: var(--md-sys-space-10);
    fill: currentColor;
  }

  .icon-grid {
    list-style: none;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr));
    gap: var(--md-sys-space-2);
  }

  .icon-item {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-2);
    min-width: 0;
    padding: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container);
    overflow-wrap: break-word;
  }

  .motion-list {
    list-style: none;
    padding: 0;
    display: grid;
    gap: var(--md-sys-space-3);
  }

  .motion-row {
    display: grid;
    grid-template-columns: minmax(11rem, 16rem) 1fr auto;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .motion-meta {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .motion-values {
    color: var(--md-sys-color-on-surface-variant);
  }

  .motion-track {
    --motion-travel: calc(100% - var(--md-sys-space-10));
    position: relative;
    height: var(--md-sys-space-8);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-surface-container-highest);
    overflow: hidden;
  }

  .motion-dot {
    position: absolute;
    inset-block: var(--md-sys-space-1);
    inset-inline-start: var(--md-sys-space-1);
    width: var(--md-sys-space-6);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
    transform: translateX(0);
    transition-property: transform;
    transition-timing-function: var(--md-sys-motion-spring-spatial-default);
    transition-duration: var(--md-sys-motion-duration-spatial-default);
  }

  [data-spring="spatialFast"] .motion-dot {
    transition-timing-function: var(--md-sys-motion-spring-spatial-fast);
    transition-duration: var(--md-sys-motion-duration-spatial-fast);
  }

  [data-spring="spatialSlow"] .motion-dot {
    transition-timing-function: var(--md-sys-motion-spring-spatial-slow);
    transition-duration: var(--md-sys-motion-duration-spatial-slow);
  }

  [data-spring="effectsFast"] .motion-dot {
    transition-timing-function: var(--md-sys-motion-spring-effects-fast);
    transition-duration: var(--md-sys-motion-duration-effects-fast);
  }

  [data-spring="effectsDefault"] .motion-dot {
    transition-timing-function: var(--md-sys-motion-spring-effects-default);
    transition-duration: var(--md-sys-motion-duration-effects-default);
  }

  [data-spring="effectsSlow"] .motion-dot {
    transition-timing-function: var(--md-sys-motion-spring-effects-slow);
    transition-duration: var(--md-sys-motion-duration-effects-slow);
  }

  [data-spring="spatialFast"] .motion-dot[data-on="true"],
  [data-spring="spatialDefault"] .motion-dot[data-on="true"],
  [data-spring="spatialSlow"] .motion-dot[data-on="true"],
  [data-spring="effectsFast"] .motion-dot[data-on="true"],
  [data-spring="effectsDefault"] .motion-dot[data-on="true"],
  [data-spring="effectsSlow"] .motion-dot[data-on="true"] {
    transform: translateX(var(--motion-travel));
  }

  :global([dir="rtl"]) .motion-dot[data-on="true"] {
    transform: translateX(calc(var(--motion-travel) * -1));
  }

  .demo-button {
    min-height: var(--md-sys-space-8);
    padding-inline: var(--md-sys-space-4);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
    font-family: inherit;
    cursor: pointer;
  }

  .two-col {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(16rem, 1fr));
    gap: var(--md-sys-space-5);
  }

  .morph-stage {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-3);
    flex-wrap: wrap;
  }

  .morph-svg {
    width: var(--md-sys-space-10);
    height: var(--md-sys-space-10);
    fill: var(--md-sys-color-tertiary);
  }

  @media (max-width: 36rem) {
    .motion-row {
      grid-template-columns: 1fr;
    }

    .type-row {
      grid-template-columns: 1fr;
      gap: var(--md-sys-space-1);
    }
  }
</style>
