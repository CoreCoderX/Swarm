<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    /** Accessible name of the list. */
    label?: string;
    children: Snippet;
    class?: string;
  }

  const { label, children, class: className = "" }: Props = $props();
</script>

<ul class="list {className}" aria-label={label}>
  {@render children()}
</ul>

<style>
  .list {
    list-style: none;
    margin: 0;
    padding: var(--md-sys-space-2) 0;
    display: grid;
    background: var(--md-sys-color-surface);
  }
</style>
