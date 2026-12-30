<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { resolve } from "$app/paths";
  import { page } from "$app/state";

  import {
    AppBar,
    Button,
    IconButton,
    Navigation,
    RadioGroup,
    SideSheet,
    applyDesignAttributes,
    type NavigationItem,
    type RadioOption,
  } from "@swarm/ui";

  import PlaybackOverlay from "#lib/features/player/PlaybackOverlay.svelte";
  import ErrorToastHost from "#lib/features/shell/ErrorToastHost.svelte";
  import { t } from "#lib/i18n/index.svelte.ts";
  import { getSettings, toAppError } from "#lib/ipc/index.ts";
  import { windowSizeClass } from "#lib/layout/windowSize.ts";
  import { appearance } from "#lib/state/appearance.svelte.ts";
  import { errorToasts } from "#lib/state/errors.svelte.ts";
  import { playback } from "#lib/state/playback.svelte.ts";
  import { applyPersistedAppearance, persistAppearance } from "#lib/state/uiAppearance.ts";

  const { children } = $props();

  let width = $state(typeof window === "undefined" ? 1280 : window.innerWidth);
  const size = $derived(windowSizeClass(width));
  let appearanceOpen = $state(false);

  $effect(() => {
    applyDesignAttributes(document.documentElement, appearance.current);
  });

  $effect(() => {
    const update = (): void => {
      width = window.innerWidth;
    };
    window.addEventListener("resize", update);
    update();
    return () => {
      window.removeEventListener("resize", update);
    };
  });

  onMount(() => {
    let cancelled = false;
    void playback.start();
    void getSettings()
      .then((settings) => {
        if (!cancelled) {
          applyPersistedAppearance(settings.ui);
        }
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          errorToasts.push(toAppError(error));
        }
      });
    return () => {
      cancelled = true;
      playback.stop();
    };
  });

  const navItems = $derived<NavigationItem[]>([
    { id: "torrents", label: t("shell.nav.torrents"), icon: "download" },
    { id: "search", label: t("shell.nav.search"), icon: "search" },
    { id: "settings", label: t("shell.nav.settings"), icon: "settings" },
    { id: "gallery", label: t("shell.nav.gallery"), icon: "grid_view" },
    { id: "diagnostics", label: t("shell.nav.diagnostics"), icon: "bug_report" },
  ]);

  const onDiagnostics = $derived(page.url.pathname.startsWith("/diagnostics"));
  const onGallery = $derived(page.url.pathname.startsWith("/gallery"));
  const onSearch = $derived(page.url.pathname.startsWith("/search"));
  const onSettings = $derived(page.url.pathname.startsWith("/settings"));

  const activeId = $derived(
    onDiagnostics
      ? "diagnostics"
      : onGallery
        ? "gallery"
        : onSearch
          ? "search"
          : onSettings
            ? "settings"
            : "torrents",
  );

  const screenTitle = $derived(
    onDiagnostics
      ? t("diagnostics.title")
      : onSearch
        ? t("search.title")
        : onSettings
          ? t("settings.title")
          : t("torrents.title"),
  );
  const screenSubtitle = $derived(
    onDiagnostics
      ? t("diagnostics.appBarSubtitle")
      : onSearch
        ? t("search.subtitle")
        : onSettings
          ? t("settings.subtitle")
          : t("torrents.subtitle"),
  );
  const documentTitle = $derived(
    onDiagnostics
      ? t("diagnostics.documentTitle")
      : onSearch
        ? t("search.documentTitle")
        : onSettings
          ? t("settings.documentTitle")
          : t("torrents.documentTitle"),
  );

  const themeOptions = $derived<RadioOption[]>([
    { value: "light", label: t("shell.appearance.theme.light") },
    { value: "dark", label: t("shell.appearance.theme.dark") },
    { value: "amoled", label: t("shell.appearance.theme.amoled") },
  ]);
  const densityOptions = $derived<RadioOption[]>([
    { value: "comfortable", label: t("shell.appearance.density.comfortable") },
    { value: "compact", label: t("shell.appearance.density.compact") },
  ]);
  const directionOptions = $derived<RadioOption[]>([
    { value: "ltr", label: t("shell.appearance.direction.ltr") },
    { value: "rtl", label: t("shell.appearance.direction.rtl") },
  ]);

  function navigate(id: string): void {
    switch (id) {
      case "torrents":
        void goto(resolve("/(app)"));
        break;
      case "search":
        void goto(resolve("/(app)/search"));
        break;
      case "settings":
        void goto(resolve("/(app)/settings"));
        break;
      case "gallery":
        void goto(resolve("/gallery"));
        break;
      case "diagnostics":
        void goto(resolve("/(app)/diagnostics"));
        break;
      default:
        break;
    }
  }
</script>

{#snippet appBarActions()}
  <IconButton
    icon="contrast"
    label={t("shell.appearance.open")}
    onclick={() => {
      appearanceOpen = true;
    }}
  />
{/snippet}

{#snippet sheetActions()}
  <Button
    variant="text"
    onclick={() => {
      appearance.reset();
      persistAppearance();
    }}
  >
    {t("shell.appearance.reset")}
  </Button>
  <Button
    onclick={() => {
      appearanceOpen = false;
    }}
  >
    {t("shell.appearance.done")}
  </Button>
{/snippet}

<svelte:head>
  <title>{documentTitle}</title>
</svelte:head>

<div class="shell" data-size={size} data-shell>
  <div class="shell__nav">
    <Navigation
      {size}
      items={navItems}
      value={activeId}
      onchange={navigate}
      label={t("shell.nav.label")}
    />
  </div>
  <div class="shell__content">
    <AppBar
      title={screenTitle}
      subtitle={screenSubtitle}
      headingLevel={1}
      actions={appBarActions}
    />
    <main class="shell__main">
      {@render children()}
    </main>
  </div>

  <SideSheet
    open={appearanceOpen}
    title={t("shell.appearance.title")}
    closeLabel={t("shell.appearance.close")}
    onclose={() => {
      appearanceOpen = false;
    }}
    actions={sheetActions}
  >
    <div class="appearance">
      <RadioGroup
        name="shell-theme"
        label={t("shell.appearance.theme")}
        options={themeOptions}
        value={appearance.current.theme}
        onchange={(value) => {
          appearance.setTheme(value);
          persistAppearance();
        }}
      />
      <RadioGroup
        name="shell-density"
        label={t("shell.appearance.density")}
        options={densityOptions}
        value={appearance.current.density}
        onchange={(value) => {
          appearance.setDensity(value);
          persistAppearance();
        }}
      />
      <RadioGroup
        name="shell-direction"
        label={t("shell.appearance.direction")}
        options={directionOptions}
        value={appearance.current.direction}
        onchange={(value) => {
          appearance.setDirection(value);
          persistAppearance();
        }}
      />
    </div>
  </SideSheet>

  <PlaybackOverlay />
  <ErrorToastHost />
</div>

<style>
  .shell {
    display: flex;
    height: 100vh;
    height: 100dvh;
    overflow: hidden;
    background: var(--md-sys-color-surface);
    color: var(--md-sys-color-on-surface);
  }

  .shell[data-size="compact"] {
    flex-direction: column-reverse;
  }

  .shell__nav {
    flex: none;
    overflow: auto;
  }

  .shell__content {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .shell__main {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: var(--md-sys-space-5);
  }

  .appearance {
    display: grid;
    gap: var(--md-sys-space-5);
  }
</style>
