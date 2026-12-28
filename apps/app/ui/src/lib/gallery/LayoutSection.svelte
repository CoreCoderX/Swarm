<script lang="ts">
  import {
    AppBar,
    Button,
    Card,
    Carousel,
    IconButton,
    List,
    ListItem,
    Navigation,
    NavigationDrawer,
    type CarouselSlide,
    type NavigationItem,
  } from "@swarm/ui";

  import { createMovieSlides } from "#lib/gallery/samples.ts";
  import { t } from "#lib/i18n/index.svelte.ts";

  const navItems: NavigationItem[] = [
    {
      id: "torrents",
      label: t("gallery.layout.navTorrents"),
      icon: "download",
      badge: t("gallery.layout.navBadge"),
    },
    { id: "search", label: t("gallery.layout.navSearch"), icon: "search" },
    { id: "feeds", label: t("gallery.layout.navFeeds"), icon: "list" },
    { id: "settings", label: t("gallery.layout.navSettings"), icon: "settings" },
  ];
  let navPage = $state("torrents");
  let status = $state(t("gallery.layout.carouselIdle"));

  function announce(message: string): void {
    status = message;
  }

  function changePage(id: string): void {
    navPage = id;
    const item = navItems.find((candidate) => candidate.id === id);
    status = t("gallery.layout.navAction", { page: item?.label ?? id });
  }

  const movieSlides: readonly CarouselSlide[] = createMovieSlides();

  function openMovie(slide: CarouselSlide): void {
    status = t("gallery.layout.carouselSelected", { title: slide.title });
  }
</script>

<section class="gallery-section" aria-labelledby="layout-title" data-gallery-section="layout">
  <header class="gallery-section__header">
    <h2 id="layout-title" class="md-typescale-headline-medium gallery-section__title">
      {t("gallery.layout.title")}
    </h2>
    <p class="md-typescale-body-medium gallery-section__lede">{t("gallery.layout.lede")}</p>
  </header>

  <p class="gallery-status md-typescale-body-medium" role="status" aria-live="polite">
    {status}
  </p>

  <article class="gallery-panel" data-gallery-component="navigation">
    <h3 class="md-typescale-title-large gallery-panel__title">
      {t("gallery.layout.navigation")}
    </h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.layout.navigationHint")}
    </p>
    <div class="gallery-grid gallery-grid--wide">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.layout.navCompact")}
        </span>
        <div class="gallery-stage gallery-nav-stage" data-size="compact">
          <Navigation
            size="compact"
            items={navItems}
            value={navPage}
            onchange={changePage}
            label={t("gallery.layout.navLabelCompact")}
          />
        </div>
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.layout.navMedium")}
        </span>
        <div class="gallery-stage gallery-nav-stage" data-size="medium">
          <Navigation
            size="medium"
            items={navItems}
            value={navPage}
            onchange={changePage}
            label={t("gallery.layout.navLabelMedium")}
          />
        </div>
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.layout.navExpanded")}
        </span>
        <div class="gallery-stage gallery-nav-stage" data-size="expanded">
          <Navigation
            size="expanded"
            items={navItems}
            value={navPage}
            onchange={changePage}
            label={t("gallery.layout.navLabelExpanded")}
          />
        </div>
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.layout.navDrawerSlots")}
        </span>
        <div class="gallery-stage gallery-nav-stage" data-size="expanded">
          <NavigationDrawer
            items={navItems}
            value={navPage}
            onchange={changePage}
            label={t("gallery.layout.navLabelDrawer")}
          >
            {#snippet headline()}
              <span class="gallery-nav-headline md-typescale-title-medium">{t("app.name")}</span>
            {/snippet}
            {#snippet footer()}
              <span class="gallery-nav-version md-typescale-label-medium">
                {t("gallery.layout.version")}
              </span>
            {/snippet}
          </NavigationDrawer>
        </div>
      </div>
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="app-bars">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.layout.appBar")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.layout.appBarHint")}
    </p>
    <div class="gallery-stack gallery-stack--stretch">
      <div class="gallery-stack gallery-stack--stretch">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.layout.appBarSmall")}
        </span>
        <div class="gallery-stage">
          <AppBar
            size="small"
            headingLevel={3}
            color="surface"
            title={t("gallery.layout.appBarSmallTitle")}
            subtitle={t("gallery.layout.appBarSmallSubtitle")}
          >
            {#snippet leading()}
              <IconButton
                icon="menu"
                label={t("gallery.layout.appBarMenu")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.appBarMenu") }),
                  )}
              />
            {/snippet}
            {#snippet actions()}
              <IconButton
                icon="refresh"
                label={t("gallery.layout.appBarRefresh")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.appBarRefresh") }),
                  )}
              />
              <IconButton
                icon="tune"
                label={t("gallery.layout.appBarTune")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.appBarTune") }),
                  )}
              />
            {/snippet}
          </AppBar>
        </div>
      </div>
      <div class="gallery-stack gallery-stack--stretch">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.layout.appBarMedium")}
        </span>
        <div class="gallery-stage">
          <AppBar
            size="medium"
            headingLevel={3}
            color="secondary"
            title={t("gallery.layout.appBarMediumTitle")}
            subtitle={t("gallery.layout.appBarMediumSubtitle")}
          >
            {#snippet leading()}
              <IconButton
                icon="menu"
                label={t("gallery.layout.appBarMenu")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.appBarMenu") }),
                  )}
              />
            {/snippet}
            {#snippet actions()}
              <IconButton
                icon="search"
                label={t("gallery.layout.navSearch")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.navSearch") }),
                  )}
              />
            {/snippet}
          </AppBar>
        </div>
      </div>
      <div class="gallery-stack gallery-stack--stretch">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.layout.appBarLarge")}
        </span>
        <div class="gallery-stage">
          <AppBar
            size="large"
            headingLevel={3}
            color="primary"
            title={t("gallery.layout.appBarLargeTitle")}
            subtitle={t("gallery.layout.appBarLargeSubtitle")}
          >
            {#snippet leading()}
              <IconButton
                icon="menu"
                label={t("gallery.layout.appBarMenu")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.appBarMenu") }),
                  )}
              />
            {/snippet}
            {#snippet actions()}
              <IconButton
                icon="tune"
                label={t("gallery.layout.appBarTune")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.appBarTune") }),
                  )}
              />
              <IconButton
                icon="more_vert"
                label={t("gallery.layout.appBarMore")}
                onclick={() =>
                  announce(
                    t("gallery.layout.appBarAction", { action: t("gallery.layout.appBarMore") }),
                  )}
              />
            {/snippet}
          </AppBar>
        </div>
      </div>
    </div>
  </article>

  <div class="gallery-columns">
    <article class="gallery-panel" data-gallery-component="lists">
      <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.layout.lists")}</h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.layout.listsHint")}
      </p>
      <div class="gallery-stage">
        <List label={t("gallery.layout.listLabel")}>
          <ListItem
            leadingIcon="download"
            overline={t("gallery.layout.listOverlineDownloading")}
            headline={t("gallery.layout.listUbuntu")}
            supporting={t("gallery.layout.listUbuntuSupporting")}
            trailingText={t("gallery.layout.listUbuntuSize")}
            onclick={() =>
              announce(t("gallery.layout.listOpened", { name: t("gallery.layout.listUbuntu") }))}
          />
          <ListItem
            leadingIcon="play_arrow"
            overline={t("gallery.layout.listOverlineQueued")}
            headline={t("gallery.layout.listBunny")}
            supporting={t("gallery.layout.listBunnySupporting")}
            trailingText={t("gallery.layout.listBunnySize")}
            selected
            onclick={() =>
              announce(t("gallery.layout.listOpened", { name: t("gallery.layout.listBunny") }))}
          />
          <ListItem
            leadingIcon="download"
            overline={t("gallery.layout.listOverlineCompleted")}
            headline={t("gallery.layout.listFedora")}
            supporting={t("gallery.layout.listFedoraSupporting")}
            trailingText={t("gallery.layout.listFedoraSize")}
            onclick={() =>
              announce(t("gallery.layout.listOpened", { name: t("gallery.layout.listFedora") }))}
          />
          <ListItem
            leadingIcon="folder"
            headline={t("gallery.layout.listDebianLink")}
            supporting={t("gallery.layout.listDebianLinkSupporting")}
            href="https://www.debian.org/download"
          />
          <ListItem
            leadingIcon="pause"
            headline={t("gallery.layout.listArch")}
            supporting={t("gallery.layout.listArchSupporting")}
            disabled
            onclick={() =>
              announce(t("gallery.layout.listOpened", { name: t("gallery.layout.listArch") }))}
          />
          <ListItem
            leadingIcon="star"
            headline={t("gallery.layout.listMint")}
            supporting={t("gallery.layout.listMintSupporting")}
          >
            {#snippet trailing()}
              <IconButton
                icon="more_vert"
                label={t("gallery.layout.listMore", { name: t("gallery.layout.listMint") })}
                onclick={() =>
                  announce(t("gallery.layout.listMore", { name: t("gallery.layout.listMint") }))}
              />
            {/snippet}
          </ListItem>
        </List>
      </div>
    </article>

    <article class="gallery-panel" data-gallery-component="cards">
      <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.layout.cards")}</h3>
      <p class="gallery-panel__hint md-typescale-body-medium">
        {t("gallery.layout.cardsHint")}
      </p>
      <div class="gallery-grid">
        <Card variant="elevated">
          <h4 class="md-typescale-title-medium gallery-card-title">
            {t("gallery.layout.cardElevatedTitle")}
          </h4>
          <p class="md-typescale-body-medium gallery-card-body">
            {t("gallery.layout.cardElevatedBody")}
          </p>
          <div class="gallery-card-actions">
            <Button
              variant="tonal"
              onclick={() =>
                announce(
                  t("gallery.layout.cardActivated", {
                    name: t("gallery.layout.cardElevatedTitle"),
                  }),
                )}
            >
              {t("gallery.layout.cardElevatedAction")}
            </Button>
          </div>
        </Card>
        <Card variant="filled">
          <h4 class="md-typescale-title-medium gallery-card-title">
            {t("gallery.layout.cardFilledTitle")}
          </h4>
          <p class="md-typescale-body-medium gallery-card-body">
            {t("gallery.layout.cardFilledBody")}
          </p>
        </Card>
        <Card variant="outlined">
          <h4 class="md-typescale-title-medium gallery-card-title">
            {t("gallery.layout.cardOutlinedTitle")}
          </h4>
          <p class="md-typescale-body-medium gallery-card-body">
            {t("gallery.layout.cardOutlinedBody")}
          </p>
        </Card>
        <Card
          variant="outlined"
          onclick={() =>
            announce(
              t("gallery.layout.cardActivated", { name: t("gallery.layout.cardOutlinedTitle") }),
            )}
        >
          <h4 class="md-typescale-title-medium gallery-card-title">
            {t("gallery.layout.cardOutlinedTitle")}
          </h4>
          <p class="md-typescale-body-medium gallery-card-body">
            {t("gallery.layout.cardOutlinedBody")}
          </p>
        </Card>
      </div>
    </article>
  </div>

  <article class="gallery-panel" data-gallery-component="carousel">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.layout.carousel")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.layout.carouselHint")}
    </p>
    <Carousel
      label={t("gallery.layout.carouselLabel")}
      previousLabel={t("gallery.layout.carouselPrevious")}
      nextLabel={t("gallery.layout.carouselNext")}
      slides={movieSlides}
      onaction={openMovie}
      loop
    />
  </article>
</section>
