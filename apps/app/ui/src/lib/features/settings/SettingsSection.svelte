<script lang="ts">
  import type { Snippet } from "svelte";

  import { Button, Card } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";

  interface Props {
    id: string;
    title: string;
    hint: string;
    saving: boolean;
    status: string;
    error: string;
    restartRequired: boolean;
    onsubmit: () => void;
    children: Snippet;
  }

  const { id, title, hint, saving, status, error, restartRequired, onsubmit, children }: Props =
    $props();

  const headingId = $props.id();

  function handleSubmit(event: SubmitEvent): void {
    event.preventDefault();
    if (!saving) {
      onsubmit();
    }
  }
</script>

<section
  class="settings-section"
  data-settings-section={id}
  data-testid={`settings-section-${id}`}
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="settings-section__title md-typescale-title-large">{title}</h2>
    <p class="settings-section__hint md-typescale-body-medium">{hint}</p>
    <form class="settings-section__form" onsubmit={handleSubmit} novalidate>
      {@render children()}
      <div class="settings-section__actions">
        <Button type="submit" icon="check" disabled={saving}>
          {saving ? t("settings.saving") : t("settings.save")}
        </Button>
        <p
          class="settings-section__status md-typescale-body-medium"
          role="status"
          aria-live="polite"
          data-testid={`settings-status-${id}`}
        >
          {status}
        </p>
      </div>
    </form>
    {#if error !== ""}
      <p
        class="settings-section__error md-typescale-body-medium"
        role="alert"
        data-testid={`settings-error-${id}`}
      >
        {error}
      </p>
    {/if}
    {#if restartRequired}
      <p class="settings-section__restart md-typescale-body-small">
        {t("settings.restartRequired")}
      </p>
    {/if}
  </Card>
</section>

<style>
  .settings-section {
    min-width: 0;
  }

  .settings-section__title,
  .settings-section__hint,
  .settings-section__status,
  .settings-section__error,
  .settings-section__restart {
    margin: 0;
  }

  .settings-section__hint,
  .settings-section__restart {
    color: var(--md-sys-color-on-surface-variant);
  }

  .settings-section__form {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .settings-section__actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .settings-section__status {
    color: var(--md-sys-color-primary);
  }

  .settings-section__error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }
</style>
