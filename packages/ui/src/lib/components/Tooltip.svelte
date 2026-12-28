<script lang="ts">
  import type { Attachment } from "svelte/attachments";
  import type { Snippet } from "svelte";

  function tooltipAnchor(setOpen: (value: boolean) => void): Attachment<HTMLElement> {
    return (node) => {
      const onEnter = (): void => setOpen(true);
      const onLeave = (): void => setOpen(false);
      const onFocusIn = (): void => setOpen(true);
      const onFocusOut = (event: FocusEvent): void => {
        const next = event.relatedTarget;
        if (!(next instanceof Node) || !node.contains(next)) {
          setOpen(false);
        }
      };
      const onKeydown = (event: KeyboardEvent): void => {
        if (event.key === "Escape") {
          setOpen(false);
        }
      };
      node.addEventListener("pointerenter", onEnter);
      node.addEventListener("pointerleave", onLeave);
      node.addEventListener("focusin", onFocusIn);
      node.addEventListener("focusout", onFocusOut);
      node.addEventListener("keydown", onKeydown);
      return () => {
        node.removeEventListener("pointerenter", onEnter);
        node.removeEventListener("pointerleave", onLeave);
        node.removeEventListener("focusin", onFocusIn);
        node.removeEventListener("focusout", onFocusOut);
        node.removeEventListener("keydown", onKeydown);
      };
    };
  }

  interface Props {
    /** Tooltip text; exposed via `aria-describedby` on the trigger while open. */
    content: string;
    placement?: "top" | "bottom";
    children: Snippet;
    class?: string;
  }

  const { content, placement = "top", children, class: className = "" }: Props = $props();

  const uid = $props.id();
  const tooltipId = `${uid}-tooltip`;
  let anchorEl: HTMLSpanElement | undefined = $state();
  let open = $state(false);
  const anchorAttachment = tooltipAnchor((value) => {
    open = value;
  });

  // Link the tooltip to its trigger only while visible so assistive tech never
  // references hidden text; existing descriptions on the trigger are preserved.
  $effect(() => {
    if (!open) {
      return;
    }
    const anchor = anchorEl;
    if (anchor === undefined) {
      return;
    }
    const trigger = anchor.querySelector<HTMLElement>(
      "button, a[href], input, select, textarea, [tabindex]",
    );
    if (trigger === null) {
      return;
    }
    const existing = trigger.getAttribute("aria-describedby");
    const tokens = existing === null ? [] : existing.split(/\s+/).filter(Boolean);
    if (!tokens.includes(tooltipId)) {
      trigger.setAttribute("aria-describedby", [...tokens, tooltipId].join(" "));
    }
    return () => {
      const current = trigger.getAttribute("aria-describedby");
      if (current === null) {
        return;
      }
      const remaining = current.split(/\s+/).filter((token) => token !== "" && token !== tooltipId);
      if (remaining.length === 0) {
        trigger.removeAttribute("aria-describedby");
      } else {
        trigger.setAttribute("aria-describedby", remaining.join(" "));
      }
    };
  });
</script>

<span bind:this={anchorEl} class="tooltip-anchor {className}" {@attach anchorAttachment}>
  {@render children()}
  <span
    class="tooltip"
    id={tooltipId}
    role="tooltip"
    data-open={open ? "true" : "false"}
    data-placement={placement}
  >
    {content}
  </span>
</span>

<style>
  .tooltip-anchor {
    position: relative;
    display: inline-flex;
    vertical-align: middle;
  }

  .tooltip {
    position: absolute;
    z-index: 50;
    inset-inline: 0;
    width: max-content;
    max-width: 16rem;
    margin-inline: auto;
    padding: var(--md-sys-space-2) var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-extra-small);
    background: var(--md-sys-color-inverse-surface);
    color: var(--md-sys-color-inverse-on-surface);
    font-family: inherit;
    font-size: var(--md-sys-typescale-body-small-size);
    line-height: var(--md-sys-typescale-body-small-line-height);
    font-weight: var(--md-sys-typescale-body-small-weight);
    letter-spacing: var(--md-sys-typescale-body-small-tracking);
    text-align: center;
    overflow-wrap: anywhere;
    pointer-events: none;
    opacity: 0;
    visibility: hidden;
    transform: scale(0.9);
    transition:
      opacity var(--md-sys-motion-duration-effects-fast) var(--md-sys-motion-spring-effects-fast),
      transform var(--md-sys-motion-duration-spatial-fast) var(--md-sys-motion-spring-spatial-fast),
      visibility 0s linear var(--md-sys-motion-duration-effects-fast);
  }

  .tooltip[data-placement="top"] {
    inset-block-end: calc(100% + var(--md-sys-space-2));
    transform-origin: bottom center;
  }

  .tooltip[data-placement="bottom"] {
    inset-block-start: calc(100% + var(--md-sys-space-2));
    transform-origin: top center;
  }

  .tooltip[data-open="true"] {
    opacity: 1;
    visibility: visible;
    transform: scale(1);
    transition-delay: 0s;
  }
</style>
