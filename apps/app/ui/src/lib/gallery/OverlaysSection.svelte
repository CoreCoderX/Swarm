<script lang="ts">
  import {
    BottomSheet,
    Button,
    Chip,
    Dialog,
    IconButton,
    Menu,
    SearchView,
    SideSheet,
    Snackbar,
    Tooltip,
    type MenuItem,
  } from "@swarm/ui";

  import { createSearchItems } from "#lib/gallery/samples.ts";
  import { t } from "#lib/i18n/index.svelte.ts";
  import type { MessageKey } from "#lib/i18n/messages.ts";

  type OverlayPreview =
    | "dialog"
    | "alert"
    | "bottom-sheet"
    | "side-end"
    | "side-start"
    | "menu"
    | "search-results"
    | "search-loading"
    | "search-empty";
  type SnackbarKind = "none" | "status" | "error";

  const previews: readonly { readonly id: OverlayPreview; readonly labelKey: MessageKey }[] = [
    { id: "dialog", labelKey: "gallery.overlays.dialog" },
    { id: "alert", labelKey: "gallery.overlays.alert" },
    { id: "bottom-sheet", labelKey: "gallery.overlays.bottomSheet" },
    { id: "side-end", labelKey: "gallery.overlays.sideEnd" },
    { id: "side-start", labelKey: "gallery.overlays.sideStart" },
    { id: "menu", labelKey: "gallery.overlays.menu" },
    { id: "search-results", labelKey: "gallery.overlays.searchResults" },
    { id: "search-loading", labelKey: "gallery.overlays.searchLoading" },
    { id: "search-empty", labelKey: "gallery.overlays.searchEmpty" },
  ];

  const searchItems = createSearchItems();

  let preview = $state<OverlayPreview | null>(null);
  let searchQuery = $state("");
  let snackbar = $state<SnackbarKind>("none");
  let menuTriggerEl: HTMLSpanElement | undefined = $state();
  let status = $state(t("gallery.overlays.statusNone"));

  function announce(action: string): void {
    status = t("gallery.overlays.statusAction", { action });
  }

  function closePreview(): void {
    preview = null;
  }

  function selectPreview(next: OverlayPreview): void {
    if (preview === next) {
      preview = null;
      return;
    }
    preview = next;
    if (next === "search-results" || next === "search-loading") {
      searchQuery = t("gallery.overlays.searchQueryMovies");
    } else if (next === "search-empty") {
      searchQuery = t("gallery.overlays.searchQueryEmpty");
    }
  }

  const searchResults = $derived.by(() => {
    const needle = searchQuery.trim().toLocaleLowerCase();
    if (needle.length === 0) {
      return [];
    }
    return searchItems.filter((item) =>
      `${item.title} ${item.supporting ?? ""}`.toLocaleLowerCase().includes(needle),
    );
  });

  function handleSearchSelect(id: string): void {
    const item = searchItems.find((candidate) => candidate.id === id);
    preview = null;
    status = t("gallery.overlays.searchOpened", { title: item?.title ?? id });
  }

  let autoStartChecked = $state(true);
  let rateLimitChecked = $state(false);
  const menuItems = $derived<MenuItem[]>([
    { id: "start-now", label: t("gallery.overlays.menuStartNow"), icon: "play_arrow" },
    { id: "copy-magnet", label: t("gallery.overlays.menuCopyMagnet"), icon: "edit" },
    {
      id: "auto-start",
      label: t("gallery.overlays.menuAutoStart"),
      kind: "checkbox",
      checked: autoStartChecked,
    },
    {
      id: "limit-rate",
      label: t("gallery.overlays.menuLimitRate"),
      kind: "checkbox",
      checked: rateLimitChecked,
    },
    { id: "divider", label: "", kind: "divider" },
    {
      id: "remove-completed",
      label: t("gallery.overlays.menuRemoveCompleted"),
      icon: "delete",
    },
    {
      id: "remove-torrent",
      label: t("gallery.overlays.menuRemoveTorrent"),
      icon: "delete",
      disabled: true,
    },
  ]);

  function handleMenuSelect(item: MenuItem): void {
    if (item.id === "auto-start") {
      autoStartChecked = !autoStartChecked;
    } else if (item.id === "limit-rate") {
      rateLimitChecked = !rateLimitChecked;
    }
    announce(item.label);
  }

  function finishDialog(actionLabel: string): void {
    preview = null;
    announce(actionLabel);
  }
</script>

<section class="gallery-section" aria-labelledby="overlays-title" data-gallery-section="overlays">
  <header class="gallery-section__header">
    <h2 id="overlays-title" class="md-typescale-headline-medium gallery-section__title">
      {t("gallery.overlays.title")}
    </h2>
    <p class="md-typescale-body-medium gallery-section__lede">{t("gallery.overlays.lede")}</p>
  </header>

  <p class="gallery-status md-typescale-body-medium" role="status" aria-live="polite">
    {status}
  </p>

  <article class="gallery-panel" data-gallery-component="modals">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.overlays.previewLabel")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.overlays.previewHint")}
    </p>
    <div class="gallery-row" role="group" aria-label={t("gallery.overlays.previewLabel")}>
      {#each previews as entry (entry.id)}
        <Chip
          label={t(entry.labelKey)}
          variant="filter"
          selected={preview === entry.id}
          onclick={() => selectPreview(entry.id)}
        />
      {/each}
    </div>

    <div class="gallery-stage gallery-overlay-stage" data-gallery-overlay-stage>
      {#if preview === null}
        <p class="gallery-overlay-empty md-typescale-body-medium">
          {t("gallery.overlays.stageEmpty")}
        </p>
      {/if}

      <Dialog
        open={preview === "dialog"}
        title={t("gallery.overlays.dialogTitle")}
        closeLabel={t("gallery.overlays.closeLabel")}
        onclose={closePreview}
      >
        {#snippet actions()}
          <Button variant="text" onclick={() => finishDialog(t("gallery.overlays.dialogKeep"))}>
            {t("gallery.overlays.dialogKeep")}
          </Button>
          <Button onclick={() => finishDialog(t("gallery.overlays.dialogRemove"))}>
            {t("gallery.overlays.dialogRemove")}
          </Button>
        {/snippet}
        <p class="gallery-prose">{t("gallery.overlays.dialogBody")}</p>
      </Dialog>

      <Dialog
        open={preview === "alert"}
        role="alertdialog"
        title={t("gallery.overlays.alertTitle")}
        closeLabel={t("gallery.overlays.closeLabel")}
        onclose={closePreview}
      >
        {#snippet actions()}
          <Button onclick={() => finishDialog(t("gallery.overlays.alertAction"))}>
            {t("gallery.overlays.alertAction")}
          </Button>
        {/snippet}
        <p class="gallery-prose">{t("gallery.overlays.alertBody")}</p>
      </Dialog>

      <BottomSheet
        open={preview === "bottom-sheet"}
        title={t("gallery.overlays.bottomTitle")}
        closeLabel={t("gallery.overlays.closeLabel")}
        onclose={closePreview}
      >
        <p class="gallery-prose">{t("gallery.overlays.bottomBody")}</p>
      </BottomSheet>

      <SideSheet
        open={preview === "side-end"}
        side="end"
        title={t("gallery.overlays.sideEndTitle")}
        closeLabel={t("gallery.overlays.closeLabel")}
        onclose={closePreview}
      >
        {#snippet actions()}
          <Button
            variant="tonal"
            icon="edit"
            onclick={() => finishDialog(t("gallery.overlays.copyAnnounce"))}
          >
            {t("gallery.overlays.copyAnnounce")}
          </Button>
          <Button onclick={closePreview}>{t("gallery.overlays.closeSheet")}</Button>
        {/snippet}
        <p class="gallery-prose">{t("gallery.overlays.sideEndBody")}</p>
      </SideSheet>

      <SideSheet
        open={preview === "side-start"}
        side="start"
        title={t("gallery.overlays.sideStartTitle")}
        closeLabel={t("gallery.overlays.closeLabel")}
        onclose={closePreview}
      >
        <p class="gallery-prose">{t("gallery.overlays.sideStartBody")}</p>
      </SideSheet>

      {#if preview === "menu"}
        <div class="gallery-menu-anchor">
          <span bind:this={menuTriggerEl} class="gallery-menu-anchor__trigger">
            <IconButton
              icon="list"
              label={t("gallery.overlays.menuTrigger")}
              variant="tonal"
              hasPopup="menu"
              expanded={preview === "menu"}
              onclick={() => (preview = preview === "menu" ? null : "menu")}
            />
          </span>
          <Menu
            open={preview === "menu"}
            items={menuItems}
            label={t("gallery.overlays.menuListLabel")}
            placement="bottom-start"
            owner={menuTriggerEl ?? null}
            onselect={handleMenuSelect}
            onclose={closePreview}
          />
        </div>
      {/if}

      <SearchView
        open={preview === "search-results" ||
          preview === "search-loading" ||
          preview === "search-empty"}
        query={searchQuery}
        label={t("gallery.overlays.searchLabel")}
        placeholder={t("gallery.overlays.searchPlaceholder")}
        backLabel={t("gallery.overlays.searchBack")}
        clearLabel={t("gallery.overlays.searchClear")}
        results={searchResults}
        emptyText={t("gallery.overlays.searchEmptyText")}
        loading={preview === "search-loading"}
        loadingLabel={t("gallery.overlays.searchLoadingLabel")}
        oninput={(next) => (searchQuery = next)}
        onclose={closePreview}
        onselect={handleSearchSelect}
      />
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="snackbars">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.overlays.snackbars")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.overlays.snackbarsHint")}
    </p>
    <div class="gallery-row">
      <Button variant="tonal" onclick={() => (snackbar = "status")}>
        {t("gallery.overlays.snackShow")}
      </Button>
      <Button variant="outlined" onclick={() => (snackbar = "error")}>
        {t("gallery.overlays.snackErrorShow")}
      </Button>
    </div>
    <div class="gallery-stage gallery-snackbar-stage">
      <Snackbar
        open={snackbar === "status"}
        message={t("gallery.overlays.snackMessage")}
        actionLabel={t("gallery.overlays.snackAction")}
        onaction={() => {
          snackbar = "none";
          status = t("gallery.overlays.snackActionDone");
        }}
        dismissLabel={t("gallery.overlays.snackDismiss")}
        ondismiss={() => (snackbar = "none")}
      />
      <Snackbar
        open={snackbar === "error"}
        role="alert"
        message={t("gallery.overlays.snackError")}
        dismissLabel={t("gallery.overlays.snackErrorDismiss")}
        ondismiss={() => (snackbar = "none")}
      />
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="tooltips">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.overlays.tooltips")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.overlays.tooltipsHint")}
    </p>
    <div class="gallery-grid gallery-grid--narrow">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.overlays.tooltipTopCaption")}
        </span>
        <div class="gallery-tooltip-stage">
          <Tooltip content={t("gallery.overlays.tooltipTopContent")} placement="top">
            <Button
              variant="outlined"
              icon="pause"
              onclick={() => announce(t("gallery.overlays.tooltipTopTrigger"))}
            >
              {t("gallery.overlays.tooltipTopTrigger")}
            </Button>
          </Tooltip>
        </div>
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.overlays.tooltipBottomCaption")}
        </span>
        <div class="gallery-tooltip-stage">
          <Tooltip content={t("gallery.overlays.tooltipBottomContent")} placement="bottom">
            <Button
              variant="outlined"
              icon="edit"
              onclick={() => announce(t("gallery.overlays.tooltipBottomTrigger"))}
            >
              {t("gallery.overlays.tooltipBottomTrigger")}
            </Button>
          </Tooltip>
        </div>
      </div>
    </div>
  </article>
</section>
