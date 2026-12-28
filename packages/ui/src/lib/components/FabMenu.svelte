<script lang="ts">
  import type { IconName } from "../icons/index.js";
  import Fab from "./Fab.svelte";
  import Menu from "./Menu.svelte";
  import type { ControlSize, FabAction, MenuItem } from "./types.js";

  interface Props {
    icon: IconName;
    /** Accessible name for the FAB trigger. */
    label: string;
    /** Accessible name for the action menu. */
    menuLabel: string;
    actions: readonly FabAction[];
    onselect: (action: FabAction) => void;
    size?: ControlSize;
    color?: "primary" | "secondary" | "tertiary" | "surface";
    class?: string;
  }

  const {
    icon,
    label,
    menuLabel,
    actions,
    onselect,
    size = "md",
    color = "primary",
    class: className = "",
  }: Props = $props();

  let open = $state(false);
  let triggerEl: HTMLSpanElement | undefined = $state();

  const menuItems = $derived<MenuItem[]>(
    actions.map((action) => ({
      id: action.id,
      label: action.label,
      kind: "item",
      ...(action.icon === undefined ? {} : { icon: action.icon }),
      ...(action.disabled === undefined ? {} : { disabled: action.disabled }),
    })),
  );

  function handleSelect(item: MenuItem): void {
    const action = actions.find((candidate) => candidate.id === item.id);
    if (action !== undefined && action.disabled !== true) {
      onselect(action);
      open = false;
    }
  }
</script>

<div class="fab-menu {className}">
  <Menu
    {open}
    items={menuItems}
    label={menuLabel}
    placement="top-end"
    owner={triggerEl ?? null}
    onclose={() => (open = false)}
    onselect={handleSelect}
  />
  <span class="fab-menu__trigger" bind:this={triggerEl}>
    <Fab
      {icon}
      {label}
      {size}
      {color}
      hasPopup="menu"
      expanded={open}
      onclick={() => (open = !open)}
    />
  </span>
</div>

<style>
  .fab-menu {
    position: relative;
    display: inline-flex;
  }

  .fab-menu__trigger {
    display: inline-flex;
  }
</style>
