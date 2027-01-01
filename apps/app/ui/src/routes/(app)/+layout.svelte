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
    applyDesignAttributes,
    type NavigationItem,
    type RadioOption,
  } from "@swarm/ui";

  import AdaptiveSheet from "#lib/components/AdaptiveSheet.svelte";
  import PlaybackOverlay from "#lib/features/player/PlaybackOverlay.svelte";
  import ErrorToastHost from "#lib/features/shell/ErrorToastHost.svelte";
  import { desktopLabels } from "#lib/i18n/desktopLabels.ts";
  import { i18n, t } from "#lib/i18n/index.svelte.ts";
  import {
    getAppPlatform,
    getDynamicColor,
    getSettings,
    setDesktopLabels,
    toAppError,
    type AppPlatformDto,
  } from "#lib/ipc/index.ts";
  import { viewport } from "#lib/layout/viewport.svelte.ts";
  import { appearance } from "#lib/state/appearance.svelte.ts";
  import { dynamicColor } from "#lib/state/dynamicColor.svelte.ts";
  import { errorToasts } from "#lib/state/errors.svelte.ts";
  import { externalSources, supportsExternalSources } from "#lib/state/externalSources.svelte.ts";
  import { playback } from "#lib/state/playback.svelte.ts";
  import { applyPersistedAppearance, persistAppearance } from "#lib/state/uiAppearance.ts";
  import { applyDynamicColor, watchDynamicColor } from "#lib/theme/dynamicColor.ts";

  const { children } = $props();

  const size = $derived(viewport.size);
  let appearanceOpen = $state(false);
  let platform = $state<AppPlatformDto | null>(null);
  const desktopShell = $derived(platform === "desktop" || platform === "flatpak");

  $effect(() => {
    applyDesignAttributes(document.documentElement, appearance.current);
  });

  $effect(() => {
    const theme = appearance.current.theme;
    applyDynamicColor(document.documentElement, dynamicColor.current, theme);
    return () => {
      applyDynamicColor(document.documentElement, null, theme);
    };
  });

  $effect(() => {
    // `desktopLabels()` reads the catalog without reactive arguments, so read
    // the locale here to resend labels whenever the active locale changes.
    const locale = i18n.locale;
    if (!desktopShell) {
      return;
    }
    void setDesktopLabels(desktopLabels()).catch((error: unknown) => {
      errorToasts.push(toAppError(error));
    });
    void locale;
  });

  $effect(() => {
    if (externalSources.next !== undefined && page.url.pathname !== "/") {
      void goto(resolve("/(app)"));
    }
  });

  onMount(() => {
    let cancelled = false;
    void playback.start();
    const stopDynamicColor = watchDynamicColor(window, getDynamicColor, (selection) => {
      dynamicColor.set(selection);
    });
    void getAppPlatform()
      .then((value) => {
        if (cancelled) {
          return;
        }
        platform = value;
        if (supportsExternalSources(value)) {
          externalSources.start();
        }
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          errorToasts.push(toAppError(error));
        }
      });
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
      stopDynamicColor();
      externalSources.stop();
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

  <AdaptiveSheet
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
  </AdaptiveSheet>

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
    /* The app bar owns the top inset and the navigation owns its own edges;
       the main region clears side cutouts and, on wide layouts, the bottom
       system bar. The compact navigation bar already sits below this region. */
    padding-top: var(--md-sys-space-5);
    padding-right: calc(var(--md-sys-space-5) + var(--swarm-safe-right, 0px));
    padding-bottom: calc(var(--md-sys-space-5) + var(--swarm-safe-bottom, 0px));
    padding-left: calc(var(--md-sys-space-5) + var(--swarm-safe-left, 0px));
  }

  .shell[data-size="compact"] .shell__main {
    padding-top: var(--md-sys-space-4);
    padding-right: calc(var(--md-sys-space-4) + var(--swarm-safe-right, 0px));
    padding-bottom: var(--md-sys-space-4);
    padding-left: calc(var(--md-sys-space-4) + var(--swarm-safe-left, 0px));
  }

  .appearance {
    display: grid;
    gap: var(--md-sys-space-5);
  }
</style>
