<script lang="ts">
  import { formatError, runSampleRoundtrip, type SampleRun } from "#lib/ipc/index.ts";

  let sampleBusy = $state(false);
  let sampleRun = $state<SampleRun | null>(null);
  let sampleError = $state<string | null>(null);

  async function handleSampleRun(): Promise<void> {
    sampleBusy = true;
    sampleError = null;
    try {
      sampleRun = await runSampleRoundtrip({ label: "swarm", increment: 7 });
    } catch (error) {
      sampleRun = null;
      sampleError = formatError(error);
    } finally {
      sampleBusy = false;
    }
  }
</script>

<main class="shell">
  <header>
    <h1>Swarm</h1>
    <p class="subtitle">Desktop shell · headless engine core</p>
  </header>

  <section class="card">
    <h2>IPC contract self-test</h2>
    <p class="muted">
      Runs the generated sample command and projects its snapshot and delta envelopes. Engine
      controls arrive with the desktop wiring in Phase 3.
    </p>
    <div class="actions">
      <button type="button" onclick={() => void handleSampleRun()} disabled={sampleBusy}>
        Run sample command
      </button>
    </div>
    {#if sampleError}
      <p class="inline-error" role="alert">{sampleError}</p>
    {/if}
    {#if sampleRun}
      <dl class="facts">
        <dt>Projection</dt>
        <dd>
          {sampleRun.projection.status}{sampleRun.rejection === null
            ? ""
            : ` (${sampleRun.rejection})`}
        </dd>
        <dt>Label</dt>
        <dd>{sampleRun.projection.label ?? "—"}</dd>
        <dt>Counter</dt>
        <dd>{sampleRun.projection.counter ?? "—"}</dd>
        <dt>Last sequence</dt>
        <dd>{sampleRun.projection.lastSeq}</dd>
        <dt>Attempts / envelopes</dt>
        <dd>{sampleRun.attempts} / {sampleRun.events}</dd>
      </dl>
    {/if}
  </section>
</main>

<style>
  .shell {
    max-width: 46rem;
    margin: 0 auto;
    padding: 1.5rem 1rem 4rem;
    font-family: system-ui, sans-serif;
    line-height: 1.45;
  }

  header {
    margin-bottom: 1rem;
  }

  h1 {
    font-size: 1.75rem;
    margin: 0 0 0.25rem;
  }

  h2 {
    font-size: 1.05rem;
    margin: 0 0 0.75rem;
    letter-spacing: 0.01em;
  }

  .subtitle,
  .muted {
    color: #cac4d0;
  }

  .subtitle {
    margin: 0;
  }

  .card {
    background: #1d1b20;
    border: 1px solid #322f37;
    border-radius: 0.75rem;
    padding: 1rem;
    margin: 0 0 1rem;
  }

  .inline-error {
    color: #ffb4ab;
    margin: 0.75rem 0 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
    margin: 0.5rem 0 1rem;
  }

  button {
    background: #d0bcff;
    color: #381e72;
    border: none;
    border-radius: 999px;
    padding: 0.5rem 1rem;
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }

  button:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .facts {
    display: grid;
    grid-template-columns: minmax(8rem, 12rem) 1fr;
    gap: 0.3rem 0.75rem;
    margin: 0 0 0.75rem;
  }

  .facts dt {
    color: #cac4d0;
    font-size: 0.88rem;
  }

  .facts dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  @media (max-width: 30rem) {
    .facts {
      grid-template-columns: 1fr;
      gap: 0.1rem;
    }

    .facts dd {
      margin-bottom: 0.45rem;
    }
  }
</style>
