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
    supportingText?: string | undefined;
    /** When set, replaces supporting text and marks the field invalid. */
    errorText?: string | undefined;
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
    {#if showClear || trailingIcon !== undefined}
      <span class="field__trailing">
        {#if showClear}
          <IconButton icon="close" label={clearLabel ?? label} size="sm" onclick={clear} />
        {:else if trailingIcon !== undefined}
          <span class="field__icon" aria-hidden="true"><Icon name={trailingIcon} /></span>
        {/if}
      </span>
    {/if}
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
    /* The leading icon and the trailing control are flex siblings of the
       input, so they already occupy their own slots in the box. The label is
       absolutely positioned and therefore uses the full text start, while the
       input only adds the small gap left between its own flex edge and that
       same text start (or the default inline padding when no icon exists). */
    --field-icon-slot: var(--md-comp-icon-button-size);
    --field-label-start: var(--md-sys-space-4);
    /* Offset that lifts the 24px label line to a 4px inset above the input. */
    --field-float-shift: calc(0.25rem - (var(--md-comp-field-height) - 1.5rem) / 2);
    /* Outlined field notches paint the label background; hosts on container
       surfaces override this token so the notch blends with the panel. */
    --field-label-bg: var(--md-sys-color-surface);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-1);
    min-width: 0;
  }

  .field[data-has-leading="true"] {
    --field-label-start: calc(
      var(--md-sys-space-3) + var(--field-icon-slot) + var(--md-sys-space-1)
    );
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
    align-self: stretch;
    min-width: 0;
    margin: 0;
    padding-block: calc(var(--md-comp-field-height) * 0.36) calc(var(--md-comp-field-height) * 0.12);
    padding-inline: var(--md-sys-space-4);
    border: none;
    background: transparent;
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    outline: none;
  }

  .field[data-has-leading="true"] .field__input {
    padding-inline-start: var(--md-sys-space-1);
  }

  .field[data-has-trailing="true"] .field__input {
    padding-inline-end: var(--md-sys-space-2);
  }

  .field[data-variant="outlined"] .field__input {
    padding-block: 0;
  }

  .field__label {
    position: absolute;
    inset-block-start: calc((var(--md-comp-field-height) - 1.5rem) / 2);
    inset-inline-start: var(--field-label-start);
    max-width: calc(100% - var(--field-label-start) - var(--md-sys-space-2));
    overflow: hidden;
    color: var(--md-sys-color-on-surface-variant);
    line-height: 1.5rem;
    white-space: nowrap;
    text-overflow: ellipsis;
    pointer-events: none;
    transform-origin: left top;
    transition:
      transform var(--md-sys-motion-duration-spatial-fast) var(--md-sys-motion-spring-spatial-fast),
      color var(--md-sys-motion-duration-effects-fast) var(--md-sys-motion-spring-effects-fast);
  }

  :global([dir="rtl"]) .field__label {
    transform-origin: right top;
  }

  .field__input:focus + .field__label,
  .field__input:not(:placeholder-shown) + .field__label {
    transform: translateY(var(--field-float-shift)) scale(0.75);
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
    max-width: calc(100% - var(--field-label-start) - var(--md-sys-space-3));
    padding-inline: var(--md-sys-space-1);
    border-radius: var(--md-sys-shape-corner-extra-small);
    background: var(--field-label-bg);
    transform: translateY(-50%);
  }

  .field[data-variant="outlined"] .field__input:focus + .field__label,
  .field[data-variant="outlined"] .field__input:not(:placeholder-shown) + .field__label {
    transform: translateY(calc(-50% - var(--md-comp-field-height) / 2 + 0.1875rem)) scale(0.75);
  }

  .field__icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: var(--field-icon-slot);
    height: var(--field-icon-slot);
    color: var(--md-sys-color-on-surface-variant);
  }

  .field__icon--leading {
    margin-inline-start: var(--md-sys-space-3);
  }

  .field__trailing {
    display: inline-flex;
    align-items: center;
    flex: none;
    margin-inline-end: var(--md-sys-space-2);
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
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-container-opacity) * 100%),
      transparent
    );
    border-color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-container-opacity) * 100%),
      transparent
    );
  }
</style>
