<script lang="ts">
  import { Icon, type IconName } from "../icons/index.js";
  import IconButton from "./IconButton.svelte";

  interface Props {
    /** Controlled text value; update it from `oninput`. */
    value?: string;
    /** Visible label and accessible name of the input. */
    label: string;
    variant?: "filled" | "outlined";
    type?: "text" | "email" | "password" | "search" | "url" | "number" | "tel";
    supportingText?: string;
    /** When set, replaces supporting text and marks the field invalid. */
    errorText?: string;
    disabled?: boolean;
    readonly?: boolean;
    required?: boolean;
    leadingIcon?: IconName;
    trailingIcon?: IconName;
    clearable?: boolean;
    clearLabel?: string;
    oninput?: (value: string) => void;
    class?: string;
  }

  const {
    value = "",
    label,
    variant = "filled",
    type = "text",
    supportingText,
    errorText,
    disabled = false,
    readonly = false,
    required = false,
    leadingIcon,
    trailingIcon,
    clearable = false,
    clearLabel,
    oninput,
    class: className = "",
  }: Props = $props();

  const uid = $props.id();
  const message = $derived(errorText ?? supportingText);
  const messageId = `${uid}-message`;
  const showClear = $derived(clearable && value.length > 0 && !disabled && !readonly);

  function handleInput(event: Event & { currentTarget: HTMLInputElement }): void {
    oninput?.(event.currentTarget.value);
  }

  function clear(): void {
    oninput?.("");
  }
</script>

<div
  class="field {className}"
  data-variant={variant}
  data-disabled={disabled ? "true" : undefined}
  data-invalid={errorText !== undefined ? "true" : undefined}
  data-has-leading={leadingIcon !== undefined ? "true" : undefined}
  data-has-trailing={trailingIcon !== undefined || showClear ? "true" : undefined}
>
  <div class="field__box">
    {#if leadingIcon !== undefined}
      <span class="field__icon field__icon--leading" aria-hidden="true">
        <Icon name={leadingIcon} />
      </span>
    {/if}
    <input
      id={uid}
      class="field__input md-typescale-body-large"
      {type}
      placeholder=" "
      {disabled}
      {readonly}
      {required}
      {value}
      aria-invalid={errorText !== undefined ? true : undefined}
      aria-describedby={message === undefined ? undefined : messageId}
      oninput={handleInput}
    />
    <label class="field__label md-typescale-body-large" for={uid}>{label}</label>
    <span class="field__trailing">
      {#if showClear}
        <IconButton icon="close" label={clearLabel ?? label} size="sm" onclick={clear} />
      {:else if trailingIcon !== undefined}
        <span class="field__icon" aria-hidden="true"><Icon name={trailingIcon} /></span>
      {/if}
    </span>
  </div>
  {#if message !== undefined}
    <p
      id={messageId}
      class="field__message md-typescale-body-small {errorText !== undefined
        ? 'field__message--error'
        : ''}"
    >
      {message}
    </p>
  {/if}
</div>

<style>
  .field {
    display: grid;
    gap: var(--md-sys-space-1);
    min-width: 0;
  }

  .field__box {
    position: relative;
    display: flex;
    align-items: center;
    min-height: var(--md-comp-field-height);
    border-start-start-radius: var(--md-sys-shape-corner-extra-small);
    border-start-end-radius: var(--md-sys-shape-corner-extra-small);
    background: var(--md-sys-color-surface-container-highest);
    border-block-end: var(--md-comp-outline-width) solid var(--md-sys-color-on-surface-variant);
    transition: border-color var(--md-sys-motion-duration-effects-fast)
      var(--md-sys-motion-spring-effects-fast);
  }

  .field[data-variant="outlined"] .field__box {
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline);
    border-radius: var(--md-sys-shape-corner-extra-small);
    background: transparent;
  }

  .field[data-variant="filled"] .field__box:focus-within {
    border-block-end-width: 2px;
    border-block-end-color: var(--md-sys-color-primary);
  }

  .field[data-variant="outlined"] .field__box:focus-within {
    border-width: 2px;
    border-color: var(--md-sys-color-primary);
  }

  .field[data-invalid="true"] .field__box {
    border-color: var(--md-sys-color-error);
  }

  .field__input {
    flex: 1;
    min-width: 0;
    height: var(--md-comp-field-height);
    padding-block: var(--md-sys-space-5) var(--md-sys-space-2);
    padding-inline: var(--md-sys-space-4);
    border: none;
    background: transparent;
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    outline: none;
  }

  .field[data-has-leading="true"] .field__input {
    padding-inline-start: var(--md-sys-space-2);
  }

  .field[data-has-trailing="true"] .field__input {
    padding-inline-end: var(--md-sys-space-2);
  }

  .field__label {
    position: absolute;
    inset-inline-start: var(--md-sys-space-4);
    inset-block-start: var(--md-sys-space-4);
    color: var(--md-sys-color-on-surface-variant);
    pointer-events: none;
    transform-origin: inset-inline-start top;
    transition:
      transform var(--md-sys-motion-duration-spatial-fast) var(--md-sys-motion-spring-spatial-fast),
      color var(--md-sys-motion-duration-effects-fast) var(--md-sys-motion-spring-effects-fast);
  }

  .field[data-has-leading="true"] .field__label {
    inset-inline-start: var(--md-sys-space-2);
  }

  .field__input:focus + .field__label,
  .field__input:not(:placeholder-shown) + .field__label {
    transform: translateY(-0.75rem) scale(0.75);
  }

  .field__input:focus + .field__label {
    color: var(--md-sys-color-primary);
  }

  .field[data-invalid="true"] .field__input:focus + .field__label,
  .field[data-invalid="true"] .field__label {
    color: var(--md-sys-color-error);
  }

  .field[data-variant="outlined"] .field__label {
    inset-block-start: 50%;
    transform: translateY(-50%);
    padding-inline: var(--md-sys-space-1);
    background: var(--md-sys-color-surface);
  }

  .field[data-variant="outlined"] .field__input:focus + .field__label,
  .field[data-variant="outlined"] .field__input:not(:placeholder-shown) + .field__label {
    inset-block-start: 0;
    transform: translateY(-50%) scale(0.85);
  }

  .field__icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: var(--md-comp-icon-button-size);
    height: var(--md-comp-icon-button-size);
    color: var(--md-sys-color-on-surface-variant);
  }

  .field__icon--leading {
    margin-inline-start: var(--md-sys-space-3);
  }

  .field__trailing {
    display: inline-flex;
    align-items: center;
    margin-inline-end: var(--md-sys-space-2);
  }

  .field[data-has-trailing="false"] .field__trailing {
    display: none;
  }

  .field__message {
    margin: 0;
    padding-inline: var(--md-sys-space-4);
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .field__message--error {
    color: var(--md-sys-color-error);
  }

  /* Dim the control box only; supporting text keeps its normal foreground so
     it stays readable against the surface (disabled fields are exempt from
     contrast rules for the control itself, not for adjacent help text). */
  .field[data-disabled="true"] .field__box {
    opacity: var(--md-sys-state-disabled-content-opacity);
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) var(--md-sys-state-disabled-container-opacity),
      transparent
    );
    border-color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) var(--md-sys-state-disabled-container-opacity),
      transparent
    );
  }
</style>
