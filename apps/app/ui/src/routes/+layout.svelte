<script lang="ts">
  import "@swarm/ui/styles.css";

  import type { LayoutProps } from "./$types";

  const { children }: LayoutProps = $props();
</script>

{@render children()}
