// English message catalog (the first shipped locale). All user-facing text in
// the app and gallery comes from these keys; @swarm/ui components receive text
// through props so the design system stays locale-agnostic.

export const enMessages = {
  "app.name": "Swarm",
  "app.tagline": "Open-source BitTorrent client",

  "error.ipc.internal": "Something went wrong inside the app.",
  "error.ipc.unavailable": "The app shell is not reachable. Restart Swarm and try again.",
  "error.ipc.invalid_request": "The request was not valid.",

  "gallery.title": "Component gallery",
  "gallery.lede":
    "Every @swarm/ui component, state, theme, and density. Switch appearance axes to review tokens and specimens.",
  "gallery.theme": "Theme",
  "gallery.density": "Density",
  "gallery.direction": "Direction",
  "gallery.theme.light": "Light",
  "gallery.theme.dark": "Dark",
  "gallery.theme.amoled": "AMOLED",
  "gallery.density.comfortable": "Comfortable",
  "gallery.density.compact": "Compact",
  "gallery.direction.ltr": "Left to right",
  "gallery.direction.rtl": "Right to left",

  "gallery.foundations.title": "Foundations",
  "gallery.foundations.colors": "Color roles",
  "gallery.foundations.colorsHint":
    "Roles generated with Material Color Utilities SchemeExpressive from one jade seed; AMOLED pins surface roles to black.",
  "gallery.foundations.roleCount": "{roles} roles across 3 themes",
  "gallery.foundations.typescale": "Type scale",
  "gallery.foundations.typescaleSample": "Ubuntu 24.04.1 Desktop amd64 · 5.8 GB",
  "gallery.foundations.shapes": "Shape scale and material shapes",
  "gallery.foundations.shapesHint":
    "Corner radii come from the M3 shape scale; the morph library supplies the Material shapes.",
  "gallery.foundations.icons": "Icons",
  "gallery.foundations.iconsHint":
    "Self-hosted Material Symbols Rounded subset, 24 px grid, filled weight 400.",
  "gallery.foundations.motion": "Spring motion",
  "gallery.foundations.motionHint":
    "Expressive spring tokens sampled to CSS linear() easings and settle durations.",
  "gallery.foundations.motionPlay": "Play motion",
  "gallery.foundations.motionReplay": "Replay",
  "gallery.foundations.motionSpatialFast": "Spatial fast",
  "gallery.foundations.motionSpatialDefault": "Spatial default",
  "gallery.foundations.motionSpatialSlow": "Spatial slow",
  "gallery.foundations.motionEffectsFast": "Effects fast",
  "gallery.foundations.motionEffectsDefault": "Effects default",
  "gallery.foundations.motionEffectsSlow": "Effects slow",
  "gallery.foundations.morphing": "Morphing",
  "gallery.foundations.morphingHint":
    "Interpolated outline between two Material shapes using the T0.6 morph engine.",
  "gallery.foundations.morphToggle": "Toggle morph",
  "gallery.foundations.morphStart": "Soft burst",
  "gallery.foundations.morphEnd": "Cookie 9",
  "gallery.foundations.text": "Text utilities",
  "gallery.foundations.truncateSample":
    "ubuntu-24.04.1-desktop-amd64-with-a-deliberately-long-file-name-for-truncation.iso",
  "gallery.foundations.truncated": "Truncated at 24 characters",
} as const;

export type MessageKey = keyof typeof enMessages;
