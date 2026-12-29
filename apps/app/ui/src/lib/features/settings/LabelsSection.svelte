<script lang="ts">
  import { Card, IconButton } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import { describeError } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import { LABEL_FIELD_MAP, fieldErrorsFor } from "./settingsForm.ts";

  interface Props {
    store: SettingsStore;
  }

  const { store }: Props = $props();

  const headingId = $props.id();

  let deleting = $state<string | null>(null);
  let status = $state("");
  let error = $state("");

  async function remove(name: string): Promise<void> {
    if (deleting !== null) {
      return;
    }
    deleting = name;
    status = "";
    error = "";
    const outcome = await store.removeLabel(name);
    deleting = null;
    if (outcome.ok) {
      status = t("settings.labels.deleted", { name });
    } else {
      const mapped = fieldErrorsFor(outcome.error, LABEL_FIELD_MAP);
      error = mapped.labels ?? describeError(outcome.error);
    }
  }
</script>

<section
  class="labels"
  data-settings-section="labels"
  data-testid="settings-section-labels"
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="labels__title md-typescale-title-large">
      {t("settings.section.labels")}
    </h2>
    <p class="labels__hint md-typescale-body-medium">{t("settings.section.labelsHint")}</p>
    {#if store.labels.length === 0}
      <p class="labels__empty md-typescale-body-medium" data-testid="settings-labels-empty">
        {t("settings.labels.empty")}
      </p>
    {:else}
      <ul class="labels__list">
        {#each store.labels as label (label.name)}
          <li class="labels__item" data-label={label.name}>
            <span class="labels__text">
              <span class="labels__name md-typescale-body-large">{label.name}</span>
              <span class="labels__count md-typescale-body-small">
                {t("settings.labels.count", { count: label.count })}
              </span>
            </span>
            <IconButton
              icon="delete"
              label={t("settings.labels.delete", { name: label.name })}
              disabled={deleting === label.name}
              onclick={() => {
                void remove(label.name);
              }}
            />
          </li>
        {/each}
      </ul>
    {/if}
    <p
      class="labels__status md-typescale-body-medium"
      role="status"
      aria-live="polite"
      data-testid="settings-status-labels"
    >
      {status}
    </p>
    {#if error !== ""}
      <p
        class="labels__error md-typescale-body-medium"
        role="alert"
        data-testid="settings-error-labels"
      >
        {error}
      </p>
    {/if}
  </Card>
</section>

<style>
  .labels {
    min-width: 0;
  }

  .labels__title,
  .labels__hint,
  .labels__empty,
  .labels__status,
  .labels__error {
    margin: 0;
  }

  .labels__hint,
  .labels__empty,
  .labels__count {
    color: var(--md-sys-color-on-surface-variant);
  }

  .labels__list {
    display: grid;
    gap: var(--md-sys-space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .labels__item {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .labels__text {
    display: grid;
    flex: 1;
    gap: var(--md-sys-space-1);
    min-width: 0;
  }

  .labels__name {
    overflow-wrap: anywhere;
  }

  .labels__status {
    color: var(--md-sys-color-primary);
  }

  .labels__error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }
</style>
