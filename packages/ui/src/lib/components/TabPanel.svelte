<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    /** Same base passed to the owning Tabs component. */
    idBase: string;
    /** Id of the tab this panel belongs to. */
    tabId: string;
    active: boolean;
    children: Snippet;
    class?: string;
  }

  const { idBase, tabId, active, children, class: className = "" }: Props = $props();
</script>

<div
  role="tabpanel"
  id={`${idBase}-panel-${tabId}`}
  aria-labelledby={`${idBase}-tab-${tabId}`}
  hidden={!active}
  tabindex="0"
  class="tab-panel md-typescale-body-large {className}"
>
  {@render children()}
</div>

<style>
  .tab-panel {
    padding-block: var(--md-sys-space-4);
    color: var(--md-sys-color-on-surface);
    outline-offset: var(--md-comp-focus-ring-offset);
    overflow-wrap: anywhere;
  }
</style>
