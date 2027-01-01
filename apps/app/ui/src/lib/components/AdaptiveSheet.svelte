<script lang="ts">
  import type { Snippet } from "svelte";

  import { BottomSheet, SideSheet } from "@swarm/ui";

  import { viewport } from "#lib/layout/viewport.svelte.ts";

  interface Props {
    open: boolean;
    title: string;
    children: Snippet;
    /** Footer actions rendered in the sheet. */
    actions?: Snippet;
    onclose: () => void;
    closeLabel: string;
    /** Logical edge for the side sheet on larger windows; ignored on compact. */
    side?: "start" | "end";
    dismissible?: boolean;
    class?: string;
  }

  const {
    open,
    title,
    children,
    actions,
    onclose,
    closeLabel,
    side = "end",
    dismissible = true,
    class: className = "",
  }: Props = $props();
</script>

{#if viewport.size === "compact"}
  <!-- Compact windows cannot fit a side panel comfortably, so the same content
       opens as a bottom sheet. -->
  <BottomSheet {open} {title} {actions} {onclose} {closeLabel} {dismissible} class={className}>
    {@render children()}
  </BottomSheet>
{:else}
  <SideSheet {open} {title} {actions} {onclose} {closeLabel} {side} {dismissible} class={className}>
    {@render children()}
  </SideSheet>
{/if}
