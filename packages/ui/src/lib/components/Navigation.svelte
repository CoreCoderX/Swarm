<script lang="ts">
  import NavigationBar from "./NavigationBar.svelte";
  import NavigationDrawer from "./NavigationDrawer.svelte";
  import NavigationRail from "./NavigationRail.svelte";
  import type { NavigationItem, WindowSizeClass } from "./types.js";

  interface Props {
    /** Window size class: compact uses a bar, medium a rail, expanded a drawer. */
    size: WindowSizeClass;
    items: readonly NavigationItem[];
    value: string;
    onchange: (id: string) => void;
    label: string;
    class?: string;
  }

  const { size, items, value, onchange, label, class: className = "" }: Props = $props();
</script>

{#if size === "compact"}
  <NavigationBar {items} {value} {onchange} {label} class={className} />
{:else if size === "medium"}
  <NavigationRail {items} {value} {onchange} {label} class={className} />
{:else}
  <NavigationDrawer {items} {value} {onchange} {label} class={className} />
{/if}
