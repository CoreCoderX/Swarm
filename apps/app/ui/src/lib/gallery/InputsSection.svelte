<script lang="ts">
  import {
    Checkbox,
    RadioGroup,
    SearchBar,
    Slider,
    Switch,
    TabPanel,
    Tabs,
    TextField,
    type RadioOption,
    type TabItem,
  } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";

  let wifi = $state(false);
  let autoStart = $state(true);
  let notifications = $state(false);
  let showCompleted = $state(false);

  let startNow = $state(true);
  let notifyFinished = $state(false);
  const allFiles = $derived<boolean | "indeterminate">(notifyFinished ? true : "indeterminate");

  const radioOptions: RadioOption[] = [
    {
      value: "all",
      label: t("gallery.inputs.radioAll"),
      supportingText: t("gallery.inputs.radioAllSupporting"),
    },
    { value: "video", label: t("gallery.inputs.radioVideo") },
    { value: "none", label: t("gallery.inputs.radioNone") },
    { value: "custom", label: t("gallery.inputs.radioCustom"), disabled: true },
  ];
  let downloadSelection = $state("all");
  const radioStatus = $derived(
    t("gallery.inputs.radioStatus", {
      value: radioOptions.find((option) => option.value === downloadSelection)?.label ?? "",
    }),
  );

  const speedFormat = (value: number): string => t("gallery.inputs.speedFormat", { value });
  let downloadLimit = $state(20);
  let uploadLimit = $state(5);

  let savePath = $state(t("gallery.inputs.fieldSaveValue"));
  let prowlarrUrl = $state("http://127.0.0.1");
  let displayName = $state(t("gallery.inputs.fieldDisplayNameValue"));
  const apiKey = t("gallery.inputs.fieldApiKeyValue");
  const watchFolder = t("gallery.inputs.fieldWatchFolderValue");

  let searchEmptyValue = $state("");
  let searchValue = $state(t("gallery.inputs.searchQuery"));
  let searchMessage = $state(t("gallery.inputs.searchIdle"));
  function submitSearch(query: string): void {
    const trimmed = query.trim();
    searchMessage =
      trimmed.length === 0
        ? t("gallery.inputs.searchIdle")
        : t("gallery.inputs.searchSubmitted", { query: trimmed });
  }

  const primaryTabs: TabItem[] = [
    { id: "general", label: t("gallery.inputs.tabGeneral"), icon: "info" },
    { id: "files", label: t("gallery.inputs.tabFiles"), icon: "folder" },
    { id: "peers", label: t("gallery.inputs.tabPeers"), icon: "grid_view" },
    { id: "trackers", label: t("gallery.inputs.tabTrackers"), icon: "warning", disabled: true },
  ];
  const primaryBodies: Record<string, string> = {
    general: t("gallery.inputs.tabGeneralBody"),
    files: t("gallery.inputs.tabFilesBody"),
    peers: t("gallery.inputs.tabPeersBody"),
  };
  let primarySelected = $state("general");

  const secondaryTabs: TabItem[] = [
    { id: "general", label: t("gallery.inputs.tabGeneral") },
    { id: "files", label: t("gallery.inputs.tabFiles") },
    { id: "speed", label: t("gallery.inputs.tabSpeed"), icon: "refresh" },
  ];
  const secondaryBodies: Record<string, string> = {
    general: t("gallery.inputs.tabGeneralBody"),
    files: t("gallery.inputs.tabFilesBody"),
    speed: t("gallery.inputs.tabSpeedBody"),
  };
  let secondarySelected = $state("speed");
</script>

<section class="gallery-section" aria-labelledby="inputs-title" data-gallery-section="inputs">
  <header class="gallery-section__header">
    <h2 id="inputs-title" class="md-typescale-headline-medium gallery-section__title">
      {t("gallery.inputs.title")}
    </h2>
    <p class="md-typescale-body-medium gallery-section__lede">{t("gallery.inputs.lede")}</p>
  </header>

  <article class="gallery-panel" data-gallery-component="switches">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.inputs.switches")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.inputs.switchesHint")}
    </p>
    <div class="gallery-grid">
      <div class="gallery-stack">
        <Switch
          checked={wifi}
          label={t("gallery.inputs.switchWifi")}
          onchange={(next) => (wifi = next)}
        />
        <Switch
          checked={autoStart}
          label={t("gallery.inputs.switchAuto")}
          onchange={(next) => (autoStart = next)}
        />
        <Switch
          checked={notifications}
          label={t("gallery.inputs.switchNotifications")}
          onchange={(next) => (notifications = next)}
        />
      </div>
      <div class="gallery-stack">
        <Switch
          checked={showCompleted}
          label={t("gallery.inputs.switchHidden")}
          hideLabel
          onchange={(next) => (showCompleted = next)}
        />
        <Switch
          checked={true}
          label={t("gallery.inputs.switchDisabled")}
          disabled
          onchange={() => undefined}
        />
      </div>
    </div>
  </article>

  <div class="gallery-columns">
    <article class="gallery-panel" data-gallery-component="checkboxes">
      <h3 class="md-typescale-title-large gallery-panel__title">
        {t("gallery.inputs.checkboxes")}
      </h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.inputs.checkboxesHint")}
      </p>
      <div class="gallery-stack">
        <Checkbox
          checked={startNow}
          label={t("gallery.inputs.checkStart")}
          supportingText={t("gallery.inputs.checkStartSupporting")}
          onchange={(next) => (startNow = next)}
        />
        <Checkbox
          checked={allFiles}
          label={t("gallery.inputs.checkAll")}
          onchange={(next) => (notifyFinished = next)}
        />
        <Checkbox
          checked={notifyFinished}
          label={t("gallery.inputs.checkNotify")}
          onchange={(next) => (notifyFinished = next)}
        />
        <Checkbox
          checked={false}
          label={t("gallery.inputs.checkDisabled")}
          supportingText={t("gallery.inputs.checkDisabledSupporting")}
          disabled
          onchange={() => undefined}
        />
      </div>
    </article>

    <article class="gallery-panel" data-gallery-component="radio-groups">
      <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.inputs.radios")}</h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.inputs.radiosHint")}
      </p>
      <div class="gallery-stack">
        <RadioGroup
          name="gallery-download-selection"
          label={t("gallery.inputs.radioGroupLabel")}
          options={radioOptions}
          value={downloadSelection}
          onchange={(next) => (downloadSelection = next)}
        />
        <p class="md-typescale-body-small gallery-panel__hint" aria-live="polite">
          {radioStatus}
        </p>
      </div>
    </article>
  </div>

  <article class="gallery-panel" data-gallery-component="sliders">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.inputs.sliders")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.inputs.slidersHint")}
    </p>
    <div class="gallery-grid">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.sliderDownloadCaption")}
        </span>
        <Slider
          value={downloadLimit}
          label={t("gallery.inputs.sliderDownload")}
          min={0}
          max={100}
          showValue
          formatValue={speedFormat}
          onchange={(next) => (downloadLimit = next)}
        />
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.sliderUpload")}
        </span>
        <Slider
          value={uploadLimit}
          label={t("gallery.inputs.sliderUpload")}
          min={0}
          max={50}
          showValue
          formatValue={speedFormat}
          onchange={(next) => (uploadLimit = next)}
        />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.sliderDisabledCaption")}
        </span>
        <Slider
          value={2}
          label={t("gallery.inputs.sliderDisabled")}
          min={0}
          max={5}
          step={0.5}
          disabled
          onchange={() => undefined}
        />
      </div>
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="text-fields">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.inputs.textFields")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.inputs.textFieldsHint")}
    </p>
    <div class="gallery-grid">
      <div class="gallery-stack">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.fieldSaveCaption")}
        </span>
        <TextField
          value={savePath}
          label={t("gallery.inputs.fieldSavePath")}
          supportingText={t("gallery.inputs.fieldSavePathSupporting")}
          leadingIcon="folder"
          clearable
          clearLabel={t("gallery.inputs.fieldClearSavePath")}
          oninput={(next) => (savePath = next)}
        />
      </div>
      <div class="gallery-stack">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.fieldErrorCaption")}
        </span>
        <TextField
          value={prowlarrUrl}
          label={t("gallery.inputs.fieldProwlarr")}
          variant="outlined"
          type="url"
          errorText={t("gallery.inputs.fieldProwlarrError")}
          required
          oninput={(next) => (prowlarrUrl = next)}
        />
      </div>
      <div class="gallery-stack">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.fieldReadonlyCaption")}
        </span>
        <TextField
          value={apiKey}
          label={t("gallery.inputs.fieldApiKey")}
          supportingText={t("gallery.inputs.fieldApiKeySupporting")}
          leadingIcon="settings"
          readonly
        />
      </div>
      <div class="gallery-stack">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.fieldDisabledCaption")}
        </span>
        <TextField
          value={watchFolder}
          label={t("gallery.inputs.fieldWatchFolder")}
          supportingText={t("gallery.inputs.fieldWatchFolderSupporting")}
          leadingIcon="folder"
          disabled
        />
      </div>
      <div class="gallery-stack">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.fieldRequiredCaption")}
        </span>
        <TextField
          value={displayName}
          label={t("gallery.inputs.fieldDisplayName")}
          variant="outlined"
          supportingText={t("gallery.inputs.fieldDisplayNameSupporting")}
          clearable
          clearLabel={t("gallery.inputs.fieldClearDisplayName")}
          required
          oninput={(next) => (displayName = next)}
        />
      </div>
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="search-bars">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.inputs.searchBar")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.inputs.searchBarHint")}
    </p>
    <div class="gallery-stack gallery-stack--stretch">
      <div class="gallery-grid">
        <div class="gallery-stack">
          <span class="gallery-specimen__label md-typescale-label-medium">
            {t("gallery.inputs.searchEmptyCaption")}
          </span>
          <SearchBar
            value={searchEmptyValue}
            label={t("gallery.inputs.searchLabel")}
            placeholder={t("gallery.inputs.searchPlaceholder")}
            clearLabel={t("gallery.inputs.searchClearLabel")}
            oninput={(next) => (searchEmptyValue = next)}
            onsubmit={submitSearch}
          />
        </div>
        <div class="gallery-stack">
          <span class="gallery-specimen__label md-typescale-label-medium">
            {t("gallery.inputs.searchPopulatedCaption")}
          </span>
          <SearchBar
            value={searchValue}
            label={t("gallery.inputs.searchLabelPopulated")}
            placeholder={t("gallery.inputs.searchPlaceholder")}
            clearLabel={t("gallery.inputs.searchClearLabel")}
            oninput={(next) => (searchValue = next)}
            onsubmit={submitSearch}
          />
        </div>
        <div class="gallery-stack">
          <span class="gallery-specimen__label md-typescale-label-medium">
            {t("gallery.inputs.searchDisabledCaption")}
          </span>
          <SearchBar
            value={t("gallery.inputs.searchDisabledValue")}
            label={t("gallery.inputs.searchDisabledLabel")}
            placeholder={t("gallery.inputs.searchPlaceholder")}
            disabled
          />
        </div>
      </div>
      <p class="gallery-status md-typescale-body-medium" role="status" aria-live="polite">
        {searchMessage}
      </p>
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="tabs">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.inputs.tabs")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.inputs.tabsHint")}
    </p>
    <div class="gallery-grid">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.tabsPrimaryCaption")}
        </span>
        <Tabs
          idBase="gallery-tabs-primary"
          tabs={primaryTabs}
          selected={primarySelected}
          onselect={(id) => (primarySelected = id)}
          label={t("gallery.inputs.tabsLabel")}
          variant="primary"
        />
        {#each primaryTabs as tab (tab.id)}
          {#if tab.disabled !== true}
            <TabPanel
              idBase="gallery-tabs-primary"
              tabId={tab.id}
              active={primarySelected === tab.id}
            >
              {primaryBodies[tab.id]}
            </TabPanel>
          {/if}
        {/each}
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.inputs.tabsSecondaryCaption")}
        </span>
        <Tabs
          idBase="gallery-tabs-secondary"
          tabs={secondaryTabs}
          selected={secondarySelected}
          onselect={(id) => (secondarySelected = id)}
          label={t("gallery.inputs.tabsLabel")}
          variant="secondary"
          size="sm"
        />
        {#each secondaryTabs as tab (tab.id)}
          <TabPanel
            idBase="gallery-tabs-secondary"
            tabId={tab.id}
            active={secondarySelected === tab.id}
          >
            {secondaryBodies[tab.id]}
          </TabPanel>
        {/each}
      </div>
    </div>
  </article>
</section>
