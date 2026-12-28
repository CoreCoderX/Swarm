// Public prop types shared by @swarm/ui components. Every user-visible string
// is supplied by the caller (usually localized with i18n).

import type { IconName } from "../icons/index.js";

export type ButtonVariant = "filled" | "tonal" | "outlined" | "text" | "elevated";
export type ControlSize = "sm" | "md" | "lg";

export interface ButtonGroupItem {
  readonly id: string;
  readonly label: string;
  readonly icon?: IconName;
  readonly disabled?: boolean;
}

export interface SplitAction {
  readonly id: string;
  readonly label: string;
  readonly icon?: IconName;
  readonly disabled?: boolean;
}

export interface FabAction {
  readonly id: string;
  readonly label: string;
  readonly icon?: IconName;
  readonly disabled?: boolean;
}

export interface MenuItem {
  readonly id: string;
  readonly label: string;
  /** Defaults to `"item"`. Dividers ignore label/icon and are not focusable. */
  readonly kind?: "item" | "divider" | "checkbox" | "radio";
  readonly icon?: IconName;
  readonly disabled?: boolean;
  readonly checked?: boolean;
  readonly danger?: boolean;
}

export interface RadioOption {
  readonly value: string;
  readonly label: string;
  readonly supportingText?: string;
  readonly disabled?: boolean;
}

export interface SearchResultItem {
  readonly id: string;
  readonly title: string;
  readonly supporting?: string;
  readonly icon?: IconName;
}

export interface TabItem {
  readonly id: string;
  readonly label: string;
  readonly icon?: IconName;
  readonly disabled?: boolean;
}

export interface NavigationItem {
  readonly id: string;
  readonly label: string;
  readonly icon: IconName;
  readonly badge?: string;
  readonly disabled?: boolean;
}

export type WindowSizeClass = "compact" | "medium" | "expanded";

export interface CarouselSlide {
  readonly id: string;
  readonly title: string;
  readonly supporting?: string;
  readonly icon?: IconName;
  readonly actionLabel?: string;
}

export interface TableColumn<Row> {
  readonly id: string;
  readonly header: string;
  /** Plain text cell value; untrusted strings are rendered as text nodes. */
  readonly cell: (row: Row) => string;
  readonly numeric?: boolean;
  /** CSS grid track for this column; defaults to `minmax(8rem, 1fr)`. */
  readonly width?: string;
  readonly sortable?: boolean;
  readonly sortValue?: (row: Row) => string | number;
}
