<script lang="ts">
  import { onMount } from "svelte";

  import { Button, Card, LinearProgress, Slider, TextField } from "@swarm/ui";

  import { formatNumber, t } from "#lib/i18n/index.svelte.ts";
  import { IPC_PROTOCOL_VERSION, getIpcRuntime } from "#lib/ipc/index.ts";
  import { sampleStore } from "#lib/state/sample.svelte.ts";

  const runtime = getIpcRuntime();
  let label = $state(t("diagnostics.defaultLabel"));
  let increment = $state(7);

  const statusLabel = $derived(
    sampleStore.projection.status === "current"
      ? t("diagnostics.status.current")
      : sampleStore.projection.status === "stale"
        ? t("diagnostics.status.stale")
        : t("diagnostics.status.idle"),
  );

  const errorSummary = $derived(
    sampleStore.error === null
      ? null
      : t("diagnostics.errorSummary", {
          code: sampleStore.error.code,
          message: sampleStore.errorMessage ?? "",
        }),
  );

  function run(): void {
    void sampleStore.run({ label, increment });
  }

  function testError(): void {
    void sampleStore.run({ label: "", increment: 0 });
  }

  onMount(() => {
    run();
  });
</script>

<div class="diagnostics" data-diagnostics>
  <p class="diagnostics__lede md-typescale-body-medium">{t("diagnostics.lede")}</p>

  <div class="diagnostics__grid">
    <Card variant="outlined">
      <h2 class="md-typescale-title-large diagnostics__heading">{t("diagnostics.formTitle")}</h2>
      <form
        class="diagnostics__form"
        onsubmit={(event) => {
          event.preventDefault();
          run();
        }}
      >
        <TextField
          label={t("diagnostics.label")}
          supportingText={t("diagnostics.labelSupporting")}
          value={label}
          clearable
          clearLabel={t("diagnostics.clearLabel")}
          oninput={(value) => {
            label = value;
          }}
        />
        <div class="diagnostics__field">
          <span class="diagnostics__slider-label md-typescale-label-medium">
            {t("diagnostics.increment")}
          </span>
          <Slider
            label={t("diagnostics.increment")}
            value={increment}
            min={1}
            max={1000}
            showValue
            formatValue={(value) => formatNumber(value)}
            onchange={(value) => {
              increment = value;
            }}
          />
          <p class="diagnostics__hint md-typescale-body-small">
            {t("diagnostics.incrementHint")}
          </p>
        </div>
        <div class="diagnostics__actions">
          <Button type="submit" icon="play_arrow" disabled={sampleStore.running}>
            {t("diagnostics.run")}
          </Button>
          <Button
            variant="outlined"
            icon="warning"
            disabled={sampleStore.running}
            onclick={testError}
          >
            {t("diagnostics.testError")}
          </Button>
        </div>
        <p class="diagnostics__hint md-typescale-body-small">
          {t("diagnostics.testErrorHint")}
        </p>
      </form>
      {#if sampleStore.running}
        <div class="diagnostics__progress">
          <LinearProgress label={t("diagnostics.running")} />
          <span class="md-typescale-body-small">{t("diagnostics.running")}</span>
        </div>
      {/if}
    </Card>

    <Card variant="filled">
      <h2 class="md-typescale-title-large diagnostics__heading">{t("diagnostics.resultsTitle")}</h2>
      <dl class="diagnostics__facts">
        <div class="diagnostics__fact">
          <dt class="md-typescale-label-medium">{t("diagnostics.statusLabel")}</dt>
          <dd class="md-typescale-body-large" data-projection-status>{statusLabel}</dd>
        </div>
        <div class="diagnostics__fact">
          <dt class="md-typescale-label-medium">{t("diagnostics.label")}</dt>
          <dd class="md-typescale-body-large" data-projection-label>
            {sampleStore.projection.label ?? t("diagnostics.emptyValue")}
          </dd>
        </div>
        <div class="diagnostics__fact">
          <dt class="md-typescale-label-medium">{t("diagnostics.counter")}</dt>
          <dd class="md-typescale-body-large md-numeric" data-projection-counter>
            {sampleStore.projection.counter === null
              ? t("diagnostics.emptyValue")
              : formatNumber(sampleStore.projection.counter)}
          </dd>
        </div>
        <div class="diagnostics__fact">
          <dt class="md-typescale-label-medium">{t("diagnostics.lastSeq")}</dt>
          <dd class="md-typescale-body-large md-numeric" data-projection-last-seq>
            {formatNumber(sampleStore.projection.lastSeq)}
          </dd>
        </div>
      </dl>

      {#if sampleStore.lastRun !== null}
        <h3 class="md-typescale-title-medium diagnostics__subheading">
          {t("diagnostics.lastRunTitle")}
        </h3>
        <dl class="diagnostics__facts">
          <div class="diagnostics__fact">
            <dt class="md-typescale-label-medium">{t("diagnostics.attempts")}</dt>
            <dd class="md-typescale-body-large md-numeric" data-last-run-attempts>
              {formatNumber(sampleStore.lastRun.attempts)}
            </dd>
          </div>
          <div class="diagnostics__fact">
            <dt class="md-typescale-label-medium">{t("diagnostics.events")}</dt>
            <dd class="md-typescale-body-large md-numeric" data-last-run-events>
              {formatNumber(sampleStore.lastRun.events)}
            </dd>
          </div>
          <div class="diagnostics__fact">
            <dt class="md-typescale-label-medium">{t("diagnostics.rejection")}</dt>
            <dd class="md-typescale-body-large" data-last-run-rejection>
              {sampleStore.lastRun.rejection ?? t("diagnostics.rejectionNone")}
            </dd>
          </div>
          <div class="diagnostics__fact">
            <dt class="md-typescale-label-medium">{t("diagnostics.response")}</dt>
            <dd class="md-typescale-body-large md-numeric" data-last-run-response>
              {t("diagnostics.responseSummary", {
                counter: sampleStore.lastRun.response.counter,
                snapshotSeq: sampleStore.lastRun.response.snapshotSeq,
                deltaSeq: sampleStore.lastRun.response.deltaSeq,
              })}
            </dd>
          </div>
        </dl>
      {/if}

      {#if errorSummary !== null}
        <p class="diagnostics__error md-typescale-body-medium" data-projection-error>
          <strong>{t("diagnostics.lastError")}:</strong>
          {errorSummary}
        </p>
      {/if}

      {#if sampleStore.lastRun === null && sampleStore.error === null && !sampleStore.running}
        <p class="md-typescale-body-medium">{t("diagnostics.resultsEmpty")}</p>
      {/if}

      <div class="diagnostics__meta md-typescale-body-small">
        <p class="diagnostics__meta-line">
          {t("diagnostics.runtimeValue", { runtime: t(`shell.runtime.${runtime}`) })}
        </p>
        <p class="diagnostics__meta-line">
          {t("diagnostics.protocolValue", { version: IPC_PROTOCOL_VERSION })}
        </p>
      </div>
    </Card>
  </div>
</div>

<style>
  .diagnostics {
    display: grid;
    gap: var(--md-sys-space-4);
    max-width: 72rem;
  }

  .diagnostics__lede,
  .diagnostics__heading,
  .diagnostics__subheading,
  .diagnostics__hint,
  .diagnostics__meta-line,
  .diagnostics__error {
    margin: 0;
  }

  .diagnostics__lede,
  .diagnostics__hint,
  .diagnostics__meta {
    color: var(--md-sys-color-on-surface-variant);
  }

  .diagnostics__grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 22rem), 1fr));
    gap: var(--md-sys-space-4);
    align-items: start;
  }

  .diagnostics__form {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .diagnostics__field {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .diagnostics__slider-label {
    color: var(--md-sys-color-on-surface-variant);
  }

  .diagnostics__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-3);
  }

  .diagnostics__progress {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .diagnostics__facts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 10rem), 1fr));
    gap: var(--md-sys-space-4);
    margin: 0;
  }

  .diagnostics__fact {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .diagnostics__fact dt {
    color: var(--md-sys-color-on-surface-variant);
  }

  .diagnostics__fact dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .diagnostics__error {
    padding: var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-error-container);
    color: var(--md-sys-color-on-error-container);
    overflow-wrap: anywhere;
  }

  .diagnostics__meta {
    display: grid;
    gap: var(--md-sys-space-1);
  }
</style>
