<script lang="ts">
  import { resolve } from "$app/paths";
  import { page } from "$app/state";

  import {
    applyDesignAttributes,
    DESIGN_DENSITIES,
    DESIGN_DIRECTIONS,
    DESIGN_THEMES,
    Icon,
  } from "@swarm/ui";

  import "#lib/gallery/gallery.css";

  import ActionsSection from "#lib/gallery/ActionsSection.svelte";
  import DataSection from "#lib/gallery/DataSection.svelte";
  import FoundationsSection from "#lib/gallery/FoundationsSection.svelte";
  import InputsSection from "#lib/gallery/InputsSection.svelte";
  import LayoutSection from "#lib/gallery/LayoutSection.svelte";
  import OverlaysSection from "#lib/gallery/OverlaysSection.svelte";
  import { currentDocumentAppearance, parseAppearance } from "#lib/gallery/appearance.ts";
  import { t } from "#lib/i18n/index.svelte.ts";

  const appearance = $state(parseAppearance(page.url.searchParams, currentDocumentAppearance()));

  $effect(() => {
    applyDesignAttributes(document.documentElement, appearance);
  });
</script>

<svelte:head>
  <title>{t("app.name")} · {t("gallery.title")}</title>
</svelte:head>

<main class="gallery" data-gallery-root>
  <header class="gallery__header">
    <div class="gallery__intro">
      <a class="gallery__back md-typescale-label-large" href={resolve("/(app)")}>
        <Icon name="arrow_back" size="sm" mirror />
        <span>{t("gallery.backToApp")}</span>
      </a>
      <h1 class="md-typescale-headline-large">{t("gallery.title")}</h1>
      <p class="md-typescale-body-medium gallery__lede">{t("gallery.lede")}</p>
    </div>
    <div class="gallery__controls" role="group" aria-label={t("gallery.title")}>
      <label class="gallery__control md-typescale-label-medium">
        <span>{t("gallery.theme")}</span>
        <select bind:value={appearance.theme}>
          {#each DESIGN_THEMES as theme (theme)}
            <option value={theme}>{t(`gallery.theme.${theme}`)}</option>
          {/each}
        </select>
      </label>
      <label class="gallery__control md-typescale-label-medium">
        <span>{t("gallery.density")}</span>
        <select bind:value={appearance.density}>
          {#each DESIGN_DENSITIES as density (density)}
            <option value={density}>{t(`gallery.density.${density}`)}</option>
          {/each}
        </select>
      </label>
      <label class="gallery__control md-typescale-label-medium">
        <span>{t("gallery.direction")}</span>
        <select bind:value={appearance.direction}>
          {#each DESIGN_DIRECTIONS as direction (direction)}
            <option value={direction}>{t(`gallery.direction.${direction}`)}</option>
          {/each}
        </select>
      </label>
    </div>
  </header>

  <FoundationsSection />
  <ActionsSection />
  <InputsSection />
  <OverlaysSection />
  <LayoutSection />
  <DataSection />
</main>

<style>
  .gallery {
    max-width: 82rem;
    margin-inline: auto;
    padding: var(--md-sys-space-5) var(--md-sys-space-5) var(--md-sys-space-10);
    display: grid;
    gap: var(--md-sys-space-5);
    background: var(--md-sys-color-surface);
    color: var(--md-sys-color-on-surface);
  }

  .gallery__header {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    justify-content: space-between;
    gap: var(--md-sys-space-4);
  }

  .gallery__intro {
    display: grid;
    gap: var(--md-sys-space-1);
    max-width: 44rem;
  }

  .gallery__back {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-1);
    justify-self: start;
    min-height: var(--md-comp-icon-button-size);
    padding-inline: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-full);
    color: var(--md-sys-color-primary);
    text-decoration: none;
  }

  .gallery__back:hover {
    background: color-mix(
      in srgb,
      currentColor calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .gallery__lede {
    color: var(--md-sys-color-on-surface-variant);
  }

  h1 {
    margin: 0;
  }

  .gallery__controls {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-3);
  }

  .gallery__control {
    display: grid;
    gap: var(--md-sys-space-1);
    color: var(--md-sys-color-on-surface-variant);
  }

  select {
    min-height: var(--md-comp-field-height);
    min-width: 9rem;
    padding-inline: var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-small);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline);
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-on-surface);
    font: inherit;
  }
</style>
