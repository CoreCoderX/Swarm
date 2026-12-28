<script lang="ts">
  import { ICON_PATHS, type IconName } from "./paths.js";

  interface Props {
    /** Material Symbols name from the self-hosted subset. */
    name: IconName;
    /** Accessible label; omit for decorative icons (rendered `aria-hidden`). */
    label?: string;
    /** Icon size token. */
    size?: "sm" | "md" | "lg" | "xl";
    /** Mirror horizontally in RTL layouts (directional glyphs only). */
    mirror?: boolean;
    class?: string;
  }

  const { name, label, size = "md", mirror = false, class: className = "" }: Props = $props();
</script>

<svg
  class="md-icon {className}"
  data-size={size}
  data-mirror={mirror ? "true" : undefined}
  viewBox="0 -960 960 960"
  role={label === undefined ? undefined : "img"}
  aria-label={label}
  aria-hidden={label === undefined ? "true" : undefined}
  focusable="false"
>
  <path d={ICON_PATHS[name]} />
</svg>
