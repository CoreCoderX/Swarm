<script lang="ts">
  import { goto } from "$app/navigation";
  import { resolve } from "$app/paths";
  import { Button, Card } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import { IPC_PROTOCOL_VERSION, getIpcRuntime } from "#lib/ipc/index.ts";

  const runtime = getIpcRuntime();
</script>

<div class="home" data-home>
  <Card variant="filled">
    <h2 class="md-typescale-title-large home__heading">{t("home.statusTitle")}</h2>
    <p class="md-typescale-body-medium home__lede">{t("home.statusLede")}</p>
    <dl class="home__facts">
      <div class="home__fact">
        <dt class="md-typescale-label-medium">{t("shell.runtime.label")}</dt>
        <dd class="md-typescale-body-large">{t(`shell.runtime.${runtime}`)}</dd>
      </div>
      <div class="home__fact">
        <dt class="md-typescale-label-medium">{t("shell.protocolLabel")}</dt>
        <dd class="md-typescale-body-large md-numeric">{IPC_PROTOCOL_VERSION}</dd>
      </div>
    </dl>
    <p class="md-typescale-body-medium home__description">
      {t(`shell.runtime.description.${runtime}`)}
    </p>
    <div class="home__actions">
      <Button icon="bug_report" onclick={() => void goto(resolve("/(app)/diagnostics"))}>
        {t("home.openDiagnostics")}
      </Button>
      <Button variant="tonal" icon="grid_view" onclick={() => void goto(resolve("/gallery"))}>
        {t("home.openGallery")}
      </Button>
    </div>
  </Card>
</div>

<style>
  .home {
    max-width: 52rem;
  }

  .home__heading,
  .home__lede,
  .home__description {
    margin: 0;
  }

  .home__lede,
  .home__description {
    color: var(--md-sys-color-on-surface-variant);
  }

  .home__facts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 12rem), 1fr));
    gap: var(--md-sys-space-4);
    margin: 0;
  }

  .home__fact {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .home__fact dt {
    color: var(--md-sys-color-on-surface-variant);
  }

  .home__fact dd {
    margin: 0;
  }

  .home__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-3);
  }
</style>
