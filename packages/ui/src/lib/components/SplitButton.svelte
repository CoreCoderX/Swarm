<script lang="ts">
  import type { IconName } from "../icons/index.js";
  import Button from "./Button.svelte";
  import IconButton from "./IconButton.svelte";
  import Menu from "./Menu.svelte";
  import type { ButtonVariant, ControlSize, MenuItem, SplitAction } from "./types.js";

  interface Props {
    /** Label of the primary action. */
    label: string;
    /** Accessible name for the menu trigger (e.g. "More actions"). */
    menuLabel: string;
    /** Accessible name for the opened menu. */
    menuListLabel: string;
    actions: readonly SplitAction[];
    onprimary: () => void;
    onselect: (action: SplitAction) => void;
    icon?: IconName;
    variant?: ButtonVariant;
    size?: ControlSize;
    disabled?: boolean;
    class?: string;
  }

  const {
    label,
    menuLabel,
    menuListLabel,
    actions,
    onprimary,
    onselect,
    icon,
    variant = "filled",
    size = "md",
    disabled = false,
    class: className = "",
  }: Props = $props();

  let open = $state(false);
  let triggerEl: HTMLSpanElement | undefined = $state();

  const menuButtonVariant = $derived<"filled" | "outlined" | "standard">(
    variant === "outlined" ? "outlined" : variant === "text" ? "standard" : "filled",
  );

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

<div class="split-button {className}">
  <Button
    {variant}
    {size}
    {disabled}
    {icon}
    class="split-button__primary"
    onclick={() => onprimary()}
  >
    {label}
  </Button>
  <span class="split-button__trigger" bind:this={triggerEl}>
    <IconButton
      icon={open ? "expand_less" : "expand_more"}
      label={menuLabel}
      variant={menuButtonVariant}
      {size}
      {disabled}
      hasPopup="menu"
      expanded={open}
      class="split-button__menu"
      onclick={() => (open = !open)}
    />
  </span>
  <Menu
    {open}
    items={menuItems}
    label={menuListLabel}
    placement="bottom-end"
    owner={triggerEl ?? null}
    onclose={() => (open = false)}
    onselect={handleSelect}
  />
</div>

<style>
  .split-button {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-1);
  }

  .split-button :global(.split-button__primary) {
    border-start-end-radius: var(--md-sys-shape-corner-extra-small);
    border-end-end-radius: var(--md-sys-shape-corner-extra-small);
  }

  .split-button :global(.split-button__menu) {
    border-start-start-radius: var(--md-sys-shape-corner-extra-small);
    border-end-start-radius: var(--md-sys-shape-corner-extra-small);
  }

  .split-button__trigger {
    display: inline-flex;
  }

  .split-button :global(.split-button__menu) {
    width: var(--md-comp-icon-button-size);
    height: var(--md-comp-icon-button-size);
  }

  .split-button :global(.split-button__menu[data-variant="outlined"]) {
    border-color: var(--md-sys-color-outline);
    color: var(--md-sys-color-primary);
  }

  .split-button :global(.split-button__menu[data-variant="standard"]) {
    color: var(--md-sys-color-primary);
  }
</style>
