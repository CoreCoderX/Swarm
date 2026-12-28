<script lang="ts">
  import { t } from "#lib/i18n/index.svelte.ts";
</script>

<main class="home">
  <h1 class="md-typescale-headline-large">{t("app.name")}</h1>
  <p class="md-typescale-body-large home__tagline">{t("app.tagline")}</p>
</main>

<style>
  .home {
    max-width: 46rem;
    margin-inline: auto;
    padding: var(--md-sys-space-6) var(--md-sys-space-4);
    display: grid;
    gap: var(--md-sys-space-2);
  }

  h1 {
    margin: 0;
  }

  .home__tagline {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
  }
</style>
