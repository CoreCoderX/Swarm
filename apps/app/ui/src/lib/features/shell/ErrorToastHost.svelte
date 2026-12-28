<script lang="ts">
  import { Snackbar } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import { errorToasts } from "#lib/state/errors.svelte.ts";

  const current = $derived(errorToasts.latest);
</script>

{#if current !== undefined}
  <Snackbar
    open={true}
    role="alert"
    message={current.message}
    dismissLabel={t("errors.dismiss")}
    ondismiss={() => errorToasts.dismiss(current.code)}
  />
{/if}
