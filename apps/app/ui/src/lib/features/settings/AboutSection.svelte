<script lang="ts">
  import { Button, Card } from "@swarm/ui";

  import AdaptiveDialog from "#lib/components/AdaptiveDialog.svelte";
  import { t } from "#lib/i18n/index.svelte.ts";
  import {
    describeError,
    getThirdPartyNotices,
    toAppError,
    type AppError,
    type ThirdPartyNoticesDto,
  } from "#lib/ipc/index.ts";

  interface Props {
    /** Overridable in tests; production reads the notices from the shell. */
    loadNotices?: () => Promise<ThirdPartyNoticesDto>;
  }

  const { loadNotices = getThirdPartyNotices }: Props = $props();

  const headingId = $props.id();

  let open = $state(false);
  let loading = $state(false);
  let notices = $state<ThirdPartyNoticesDto | null>(null);
  let error = $state<AppError | null>(null);
  let request = 0;

  async function load(): Promise<void> {
    request += 1;
    const current = request;
    loading = true;
    error = null;
    try {
      const loaded = await loadNotices();
      if (current !== request) {
        return;
      }
      notices = loaded;
    } catch (caught) {
      if (current !== request) {
        return;
      }
      notices = null;
      error = toAppError(caught);
    } finally {
      if (current === request) {
        loading = false;
      }
    }
  }

  function openDialog(): void {
    open = true;
    if (notices === null && !loading) {
      void load();
    }
  }

  function closeDialog(): void {
    open = false;
    request += 1;
    loading = false;
  }
</script>

{#snippet dialogActions()}
  <Button variant="text" onclick={closeDialog}>{t("settings.about.close")}</Button>
{/snippet}

<section
  class="about"
  data-settings-section="about"
  data-testid="settings-section-about"
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="about__title md-typescale-title-large">
      {t("settings.section.about")}
    </h2>
    <p class="about__hint md-typescale-body-medium">
      {t("settings.section.aboutHint")}
    </p>
    <div class="about__actions">
      <Button icon="info" onclick={openDialog}>{t("settings.about.open")}</Button>
    </div>
  </Card>

  <AdaptiveDialog
    {open}
    title={t("settings.about.dialogTitle")}
    closeLabel={t("settings.about.close")}
    onclose={closeDialog}
    actions={dialogActions}
    class="about__dialog"
  >
    {#if loading}
      <p
        class="about__status md-typescale-body-medium"
        role="status"
        aria-live="polite"
        data-testid="about-loading"
      >
        {t("settings.about.loading")}
      </p>
    {:else if error !== null}
      <div class="about__error" data-testid="about-error">
        <p class="about__error-text md-typescale-body-medium" role="alert">
          {describeError(error)}
        </p>
        <Button icon="refresh" onclick={() => void load()}>{t("settings.retry")}</Button>
      </div>
    {:else if notices !== null}
      <p class="about__version md-typescale-title-medium" data-testid="about-version">
        {t("settings.about.version", { version: notices.version })}
      </p>
      <textarea
        class="about__notices"
        aria-label={t("settings.about.noticesLabel")}
        readonly
        spellcheck="false"
        rows="16"
        value={notices.text}
        data-testid="about-notices"></textarea>
    {/if}
  </AdaptiveDialog>
</section>

<style>
  .about {
    min-width: 0;
  }

  .about__title,
  .about__hint,
  .about__status,
  .about__error-text,
  .about__version {
    margin: 0;
  }

  .about__hint,
  .about__status {
    color: var(--md-sys-color-on-surface-variant);
  }

  .about__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-3);
  }

  .about__error {
    display: grid;
    gap: var(--md-sys-space-3);
    justify-items: start;
  }

  .about__error-text {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }

  .about__notices {
    box-sizing: border-box;
    width: 100%;
    min-height: 16rem;
    max-height: 50vh;
    padding: var(--md-sys-space-3);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container-lowest);
    color: var(--md-sys-color-on-surface);
    font-family: var(--md-sys-typescale-font);
    font-size: var(--md-sys-typescale-body-small-size);
    line-height: var(--md-sys-typescale-body-small-line-height);
    resize: none;
  }

  :global(.dialog.about__dialog) {
    width: min(100%, 52rem);
  }
</style>
