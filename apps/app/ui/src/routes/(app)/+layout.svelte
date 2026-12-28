<script lang="ts">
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

  import ErrorToastHost from "#lib/features/shell/ErrorToastHost.svelte";
  import { t } from "#lib/i18n/index.svelte.ts";
  import { windowSizeClass } from "#lib/layout/windowSize.ts";
  import { appearance } from "#lib/state/appearance.svelte.ts";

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

  const navItems = $derived<NavigationItem[]>([
    { id: "home", label: t("shell.nav.home"), icon: "home" },
    { id: "gallery", label: t("shell.nav.gallery"), icon: "grid_view" },
    { id: "diagnostics", label: t("shell.nav.diagnostics"), icon: "bug_report" },
  ]);

  const activeId = $derived(
    page.url.pathname.startsWith("/diagnostics")
      ? "diagnostics"
      : page.url.pathname.startsWith("/gallery")
        ? "gallery"
        : "home",
  );

  const onDiagnostics = $derived(page.url.pathname.startsWith("/diagnostics"));
  const screenTitle = $derived(onDiagnostics ? t("diagnostics.title") : t("app.name"));
  const screenSubtitle = $derived(
    onDiagnostics ? t("diagnostics.appBarSubtitle") : t("app.tagline"),
  );
  const documentTitle = $derived(onDiagnostics ? t("diagnostics.documentTitle") : t("app.name"));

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
      case "home":
        void goto(resolve("/(app)"));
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
  <Button variant="text" onclick={() => appearance.reset()}>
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
        onchange={(value) => appearance.setTheme(value)}
      />
      <RadioGroup
        name="shell-density"
        label={t("shell.appearance.density")}
        options={densityOptions}
        value={appearance.current.density}
        onchange={(value) => appearance.setDensity(value)}
      />
      <RadioGroup
        name="shell-direction"
        label={t("shell.appearance.direction")}
        options={directionOptions}
        value={appearance.current.direction}
        onchange={(value) => appearance.setDirection(value)}
      />
    </div>
  </SideSheet>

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
