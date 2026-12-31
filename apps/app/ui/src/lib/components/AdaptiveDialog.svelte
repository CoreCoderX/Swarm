<script lang="ts">
  import type { Snippet } from "svelte";

  import { BottomSheet, Dialog } from "@swarm/ui";

  import { viewport } from "#lib/layout/viewport.svelte.ts";

  interface Props {
    open: boolean;
    title: string;
    children: Snippet;
    /** Footer actions rendered in the dialog or bottom sheet. */
    actions?: Snippet;
    onclose: () => void;
    closeLabel: string;
    /** Escape, backdrop press and close button dismiss the surface when true. */
    dismissible?: boolean;
    role?: "dialog" | "alertdialog";
    class?: string;
  }

  const {
    open,
    title,
    children,
    actions,
    onclose,
    closeLabel,
    dismissible = true,
    role = "dialog",
    class: className = "",
  }: Props = $props();
</script>

{#if viewport.size === "compact"}
  <!-- Compact windows get a thumb-reachable bottom sheet instead of a dialog. -->
  <BottomSheet
    {open}
    {title}
    {actions}
    {onclose}
    {closeLabel}
    {dismissible}
    {role}
    class={className}
  >
    {@render children()}
  </BottomSheet>
{:else}
  <Dialog {open} {title} {actions} {onclose} {closeLabel} {dismissible} {role} class={className}>
    {@render children()}
  </Dialog>
{/if}
