<script lang="ts">
  import {
    Button,
    ButtonGroup,
    Chip,
    Fab,
    FabMenu,
    IconButton,
    SplitButton,
    Toolbar,
    type ButtonGroupItem,
    type FabAction,
    type SplitAction,
  } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";

  let status = $state(t("gallery.actions.none"));
  function announce(action: string): void {
    status = t("gallery.actions.lastAction", { action });
  }

  let selectAll = $state(false);
  let starred = $state(true);

  const filterItems: ButtonGroupItem[] = [
    { id: "all", label: t("gallery.actions.filterAll") },
    { id: "downloading", label: t("gallery.actions.filterDownloading"), icon: "download" },
    { id: "seeding", label: t("gallery.actions.filterSeeding"), icon: "upload" },
    { id: "archived", label: t("gallery.actions.filterArchived"), disabled: true },
  ];
  let filterValue = $state<readonly string[]>(["all"]);
  const filterStatus = $derived(
    t("gallery.actions.filtersStatus", {
      value: filterItems
        .filter((item) => filterValue.includes(item.id))
        .map((item) => item.label)
        .join(", "),
    }),
  );

  const columnItems: ButtonGroupItem[] = [
    { id: "name", label: t("gallery.actions.columnName") },
    { id: "size", label: t("gallery.actions.columnSize") },
    { id: "progress", label: t("gallery.actions.columnProgress") },
  ];
  let columnValue = $state<readonly string[]>(["name", "size"]);
  const columnStatus = $derived(
    t("gallery.actions.columnsStatus", {
      value: columnItems
        .filter((item) => columnValue.includes(item.id))
        .map((item) => item.label)
        .join(", "),
    }),
  );

  const splitActions: SplitAction[] = [
    { id: "start-now", label: t("gallery.actions.startNow"), icon: "play_arrow" },
    { id: "start-sequential", label: t("gallery.actions.startSequentially"), icon: "list" },
    {
      id: "remove-completed",
      label: t("gallery.actions.removeCompleted"),
      icon: "delete",
      disabled: true,
    },
  ];

  const fabMenuActions: FabAction[] = [
    { id: "file", label: t("gallery.actions.fabMenuFile"), icon: "upload" },
    { id: "magnet", label: t("gallery.actions.fabMenuMagnet"), icon: "edit" },
    { id: "feed", label: t("gallery.actions.fabMenuUrl"), icon: "list" },
  ];

  let seedingSelected = $state(true);
  let downloadingSelected = $state(false);
  let inputChipVisible = $state(true);
</script>

<section class="gallery-section" aria-labelledby="actions-title" data-gallery-section="actions">
  <header class="gallery-section__header">
    <h2 id="actions-title" class="md-typescale-headline-medium gallery-section__title">
      {t("gallery.actions.title")}
    </h2>
    <p class="md-typescale-body-medium gallery-section__lede">{t("gallery.actions.lede")}</p>
  </header>

  <p class="gallery-status md-typescale-body-medium" role="status" aria-live="polite">
    {status}
  </p>

  <article class="gallery-panel" data-gallery-component="buttons">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.actions.buttons")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.actions.buttonsHint")}
    </p>
    <div class="gallery-stack">
      <div class="gallery-row">
        <Button icon="download" onclick={() => announce(t("gallery.actions.openTorrent"))}>
          {t("gallery.actions.openTorrent")}
        </Button>
        <Button
          variant="tonal"
          icon="pause"
          onclick={() => announce(t("gallery.actions.pauseAll"))}
        >
          {t("gallery.actions.pauseAll")}
        </Button>
        <Button
          variant="outlined"
          icon="add"
          onclick={() => announce(t("gallery.actions.addFile"))}
        >
          {t("gallery.actions.addFile")}
        </Button>
        <Button variant="text" onclick={() => announce(t("gallery.actions.copyLink"))}>
          {t("gallery.actions.copyLink")}
        </Button>
        <Button
          variant="elevated"
          trailingIcon="chevron_right"
          onclick={() => announce(t("gallery.actions.viewDetails"))}
        >
          {t("gallery.actions.viewDetails")}
        </Button>
      </div>
      <div class="gallery-row">
        <Button
          variant="tonal"
          pressed={selectAll}
          icon={selectAll ? "check" : undefined}
          onclick={() => {
            selectAll = !selectAll;
            announce(t("gallery.actions.selectAll"));
          }}
        >
          {t("gallery.actions.selectAll")}
        </Button>
        <Button variant="outlined" disabled>{t("gallery.actions.unavailable")}</Button>
        <Button variant="outlined" href="https://ubuntu.com/download" trailingIcon="arrow_forward">
          {t("gallery.actions.ubuntuDownloads")}
        </Button>
        <Button size="sm" onclick={() => announce(t("gallery.actions.pauseAll"))}>
          {t("gallery.actions.pauseAll")}
        </Button>
        <Button size="lg" icon="add" onclick={() => announce(t("gallery.actions.openTorrent"))}>
          {t("gallery.actions.openTorrent")}
        </Button>
      </div>
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="icon-buttons">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.actions.iconButtons")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.actions.iconButtonsHint")}
    </p>
    <div class="gallery-row">
      <IconButton
        icon="pause"
        label={t("gallery.actions.iconPause")}
        onclick={() => announce(t("gallery.actions.iconPause"))}
      />
      <IconButton
        icon="play_arrow"
        label={t("gallery.actions.iconResume")}
        variant="filled"
        onclick={() => announce(t("gallery.actions.iconResume"))}
      />
      <IconButton
        icon="star"
        label={t("gallery.actions.iconSelected")}
        variant="tonal"
        selected={starred}
        onclick={() => {
          starred = !starred;
          announce(t("gallery.actions.iconSelected"));
        }}
      />
      <IconButton
        icon="refresh"
        label={t("gallery.actions.iconRefresh")}
        variant="outlined"
        onclick={() => announce(t("gallery.actions.iconRefresh"))}
      />
      <IconButton
        icon="add"
        label={t("gallery.actions.iconAdd")}
        size="lg"
        variant="filled"
        onclick={() => announce(t("gallery.actions.iconAdd"))}
      />
      <IconButton
        icon="more_vert"
        label={t("gallery.actions.iconMore")}
        hasPopup="menu"
        expanded={false}
        onclick={() => announce(t("gallery.actions.iconMore"))}
      />
      <IconButton
        icon="chevron_right"
        label={t("gallery.actions.iconNext")}
        mirror
        onclick={() => announce(t("gallery.actions.iconNext"))}
      />
      <IconButton icon="delete" label={t("gallery.actions.iconDisabled")} disabled />
    </div>
  </article>

  <div class="gallery-columns">
    <article class="gallery-panel" data-gallery-component="button-groups">
      <h3 class="md-typescale-title-large gallery-panel__title">
        {t("gallery.actions.buttonGroups")}
      </h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.actions.buttonGroupsHint")}
      </p>
      <div class="gallery-stack">
        <ButtonGroup
          items={filterItems}
          value={filterValue}
          onchange={(next) => (filterValue = next)}
          label={t("gallery.actions.groupFilterLabel")}
          variant="filled"
        />
        <p class="md-typescale-body-small gallery-panel__hint">{filterStatus}</p>
        <ButtonGroup
          items={columnItems}
          value={columnValue}
          onchange={(next) => (columnValue = next)}
          label={t("gallery.actions.groupColumnsLabel")}
          selection="multiple"
          variant="tonal"
          size="sm"
        />
        <p class="md-typescale-body-small gallery-panel__hint">{columnStatus}</p>
      </div>
    </article>

    <article class="gallery-panel" data-gallery-component="split-buttons">
      <h3 class="md-typescale-title-large gallery-panel__title">
        {t("gallery.actions.splitButton")}
      </h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.actions.splitButtonHint")}
      </p>
      <div class="gallery-stack">
        <div class="gallery-row">
          <SplitButton
            label={t("gallery.actions.startAll")}
            menuLabel={t("gallery.actions.startMenuLabel")}
            menuListLabel={t("gallery.actions.queueMenuLabel")}
            actions={splitActions}
            icon="play_arrow"
            onprimary={() => announce(t("gallery.actions.startAll"))}
            onselect={(action) => announce(action.label)}
          />
          <SplitButton
            label={t("gallery.actions.startAll")}
            menuLabel={t("gallery.actions.startMenuLabel")}
            menuListLabel={t("gallery.actions.queueMenuLabel")}
            actions={splitActions}
            variant="tonal"
            onprimary={() => announce(t("gallery.actions.startAll"))}
            onselect={(action) => announce(action.label)}
          />
        </div>
        <div class="gallery-row">
          <SplitButton
            label={t("gallery.actions.startAll")}
            menuLabel={t("gallery.actions.startMenuLabel")}
            menuListLabel={t("gallery.actions.queueMenuLabel")}
            actions={splitActions}
            variant="outlined"
            onprimary={() => announce(t("gallery.actions.startAll"))}
            onselect={(action) => announce(action.label)}
          />
          <SplitButton
            label={t("gallery.actions.unavailable")}
            menuLabel={t("gallery.actions.startMenuLabel")}
            menuListLabel={t("gallery.actions.queueMenuLabel")}
            actions={splitActions}
            variant="filled"
            disabled
            onprimary={() => announce(t("gallery.actions.startAll"))}
            onselect={(action) => announce(action.label)}
          />
        </div>
      </div>
    </article>
  </div>

  <div class="gallery-columns">
    <article class="gallery-panel" data-gallery-component="fabs">
      <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.actions.fab")}</h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.actions.fabHint")}
      </p>
      <div class="gallery-row">
        <Fab
          icon="add"
          label={t("gallery.actions.fabAdd")}
          onclick={() => announce(t("gallery.actions.fabAdd"))}
        />
        <Fab
          icon="add"
          label={t("gallery.actions.fabCreate")}
          color="secondary"
          size="lg"
          onclick={() => announce(t("gallery.actions.fabCreate"))}
        >
          {t("gallery.actions.fabCreate")}
        </Fab>
        <Fab
          icon="search"
          label={t("gallery.actions.fabSearch")}
          color="tertiary"
          variant="tonal"
          onclick={() => announce(t("gallery.actions.fabSearch"))}
        />
        <Fab
          icon="add"
          label={t("gallery.actions.fabCreate")}
          color="surface"
          variant="tonal"
          disabled
        />
        <FabMenu
          icon="add"
          label={t("gallery.actions.fabMenuLabel")}
          menuLabel={t("gallery.actions.fabMenuListLabel")}
          actions={fabMenuActions}
          onselect={(action) => announce(action.label)}
        />
      </div>
    </article>

    <article class="gallery-panel" data-gallery-component="chips">
      <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.actions.chips")}</h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.actions.chipsHint")}
      </p>
      <div class="gallery-stack">
        <div class="gallery-row">
          <Chip
            label={t("gallery.actions.chipAssist")}
            icon="upload"
            onclick={() => announce(t("gallery.actions.chipAssist"))}
          />
          <Chip
            label={t("gallery.actions.chipFilterSeeding")}
            variant="filter"
            selected={seedingSelected}
            onclick={() => {
              seedingSelected = !seedingSelected;
              announce(t("gallery.actions.chipFilterSeeding"));
            }}
          />
          <Chip
            label={t("gallery.actions.chipFilterDownloading")}
            variant="filter"
            selected={downloadingSelected}
            onclick={() => {
              downloadingSelected = !downloadingSelected;
              announce(t("gallery.actions.chipFilterDownloading"));
            }}
          />
          <Chip label={t("gallery.actions.chipDisabled")} variant="filter" disabled />
          <Chip
            label={t("gallery.actions.chipSuggestion")}
            variant="suggestion"
            icon="play_arrow"
            onclick={() => announce(t("gallery.actions.chipSuggested"))}
          />
        </div>
        <div class="gallery-row">
          {#if inputChipVisible}
            <Chip
              label={t("gallery.actions.chipInput")}
              variant="input"
              icon="download"
              removeLabel={t("gallery.actions.chipRemoveLabel")}
              onremove={() => {
                inputChipVisible = false;
                announce(
                  t("gallery.actions.chipRemoved", { name: t("gallery.actions.chipInput") }),
                );
              }}
            />
          {:else}
            <Button
              variant="text"
              icon="refresh"
              onclick={() => {
                inputChipVisible = true;
                announce(t("gallery.actions.restoreChip"));
              }}
            >
              {t("gallery.actions.restoreChip")}
            </Button>
          {/if}
        </div>
      </div>
    </article>
  </div>

  <article class="gallery-panel" data-gallery-component="toolbars">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.actions.toolbar")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.actions.toolbarHint")}
    </p>
    <div class="gallery-grid gallery-grid--narrow">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.actions.toolbarFloating")}
        </span>
        <Toolbar label={t("gallery.actions.toolbarSelectionLabel")} variant="floating">
          <IconButton
            icon="pause"
            label={t("gallery.actions.toolbarPause")}
            onclick={() => announce(t("gallery.actions.toolbarPause"))}
          />
          <IconButton icon="play_arrow" label={t("gallery.actions.toolbarResume")} disabled />
          <IconButton
            icon="edit"
            label={t("gallery.actions.copyLink")}
            onclick={() => announce(t("gallery.actions.copyLink"))}
          />
          <IconButton
            icon="delete"
            label={t("gallery.actions.toolbarRemove")}
            onclick={() => announce(t("gallery.actions.toolbarRemove"))}
          />
        </Toolbar>
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.actions.toolbarDocked")}
        </span>
        <Toolbar label={t("gallery.actions.toolbarSelectionLabel")} variant="docked">
          <IconButton
            icon="pause"
            label={t("gallery.actions.toolbarPause")}
            onclick={() => announce(t("gallery.actions.toolbarPause"))}
          />
          <IconButton
            icon="edit"
            label={t("gallery.actions.copyLink")}
            onclick={() => announce(t("gallery.actions.copyLink"))}
          />
          <IconButton
            icon="refresh"
            label={t("gallery.actions.iconRefresh")}
            onclick={() => announce(t("gallery.actions.iconRefresh"))}
          />
        </Toolbar>
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.actions.toolbarVertical")}
        </span>
        <Toolbar
          label={t("gallery.actions.toolbarViewLabel")}
          orientation="vertical"
          variant="floating"
        >
          <IconButton
            icon="grid_view"
            label={t("gallery.actions.toolbarGrid")}
            selected={true}
            onclick={() => announce(t("gallery.actions.toolbarGrid"))}
          />
          <IconButton
            icon="list"
            label={t("gallery.actions.toolbarList")}
            selected={false}
            onclick={() => announce(t("gallery.actions.toolbarList"))}
          />
          <IconButton
            icon="tune"
            label={t("gallery.actions.toolbarTune")}
            onclick={() => announce(t("gallery.actions.toolbarTune"))}
          />
        </Toolbar>
      </div>
    </div>
  </article>
</section>
