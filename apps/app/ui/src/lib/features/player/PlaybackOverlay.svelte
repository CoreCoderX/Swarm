<script lang="ts">
  import {
    Button,
    Dialog,
    IconButton,
    LinearProgress,
    Menu,
    Slider,
    type MenuItem,
  } from "@swarm/ui";

  import { formatPlaybackTime } from "#lib/format.ts";
  import { t } from "#lib/i18n/index.svelte.ts";
  import type {
    PlaybackErrorDto,
    PlaybackPlaylistEntryDto,
    PlaybackSurfaceRectDto,
    PlaybackTrackDto_Deserialize,
  } from "#lib/ipc/index.ts";
  import { playback, type PlaybackStore } from "#lib/state/playback.svelte.ts";

  import {
    audioChoices,
    availabilityPercent,
    backendLabelKey,
    externalSourceFor,
    hasPlaybackError,
    isNativeSurfaceBackend,
    isTier1Backend,
    playbackErrorKey,
    playbackStatusSummaryKey,
    playlistNeighbors,
    subtitleChoices,
    trackListEntries,
    trackMenuItems,
    type PlaylistNeighbors,
  } from "./playerView.ts";

  // Poll cadence for the native video placeholder rectangle. The interval keeps
  // the Windows libmpv popup glued to the stage while the app window moves,
  // which DOM resize observers alone do not report.
  const NATIVE_SURFACE_POLL_MS = 150;

  interface Props {
    /** Store override used by component tests; defaults to the app singleton. */
    store?: PlaybackStore;
  }

  const { store = playback }: Props = $props();

  // The DOM typings do not expose `HTMLMediaElement.audioTracks`; browsers that
  // implement it expose a list of AudioTrack-like objects with mutable `enabled`.
  interface AudioTrackLike {
    readonly label?: string;
    readonly language?: string;
    enabled?: boolean;
  }

  interface VideoWithAudioTracks extends HTMLVideoElement {
    readonly audioTracks?: ArrayLike<AudioTrackLike>;
  }

  let videoEl: HTMLVideoElement | undefined = $state();
  let surfaceEl: HTMLDivElement | undefined = $state();
  let audioMenuOwner: HTMLSpanElement | undefined = $state();
  let subtitleMenuOwner: HTMLSpanElement | undefined = $state();
  let audioMenuOpen = $state(false);
  let subtitleMenuOpen = $state(false);
  let externalBusy = $state(false);
  let openedExternalFor = $state<string | null>(null);

  // Plain session-scoped trackers guard one-time DOM work (resume seeks,
  // metadata reads, autoplay) without feeding reactive updates.
  let metadataSessionKey = "";
  let lastSeekKey = "";
  let autoplayedKey = "";
  let readyReportedKey = "";

  const snapshot = $derived(store.snapshot);
  const sessionKey = $derived(
    snapshot === null ? "" : `${snapshot.infoHash}:${snapshot.fileIndex}:${snapshot.streamUrl}`,
  );
  const tier1 = $derived(snapshot !== null && isTier1Backend(snapshot.backend));
  const nativeSurface = $derived(snapshot !== null && isNativeSurfaceBackend(snapshot.backend));
  const overlayOpen = $derived(snapshot !== null);
  const neighbors = $derived.by((): PlaylistNeighbors =>
    snapshot === null
      ? { index: -1, previous: null, next: null }
      : playlistNeighbors(snapshot.playlist, snapshot.infoHash, snapshot.fileIndex),
  );
  const audioOptions = $derived(snapshot === null ? [] : audioChoices(snapshot.tracks));
  const audioMenuItems = $derived(trackMenuItems(audioOptions));
  const subtitleOptions = $derived(
    snapshot === null ? [] : subtitleChoices(snapshot.tracks, snapshot.subtitles),
  );
  const subtitleMenuItems = $derived(trackMenuItems(subtitleOptions));
  const trackEntries = $derived(snapshot === null ? [] : trackListEntries(snapshot.tracks));
  const durationMs = $derived(snapshot === null ? 0 : Math.max(0, snapshot.durationMs));
  const positionMs = $derived(snapshot === null ? 0 : Math.max(0, snapshot.positionMs));
  const seekValue = $derived(durationMs > 0 ? Math.min(positionMs, durationMs) : 0);
  const playing = $derived(snapshot?.status === "playing");
  const availabilityPct = $derived(
    snapshot === null ? 0 : availabilityPercent(snapshot.availability),
  );
  const showAvailability = $derived(
    snapshot !== null &&
      (!snapshot.availability.complete ||
        snapshot.status === "loading" ||
        snapshot.status === "buffering"),
  );
  const playbackError = $derived(snapshot !== null && hasPlaybackError(snapshot));
  const errorKey = $derived(
    snapshot === null
      ? "player.error.unknown"
      : (playbackErrorKey(snapshot.error) ?? "player.error.unknown"),
  );
  const displayTitle = $derived(
    snapshot === null || snapshot.title === "" ? t("player.title") : snapshot.title,
  );
  const statusSummary = $derived(snapshot === null ? "" : t(playbackStatusSummaryKey(snapshot)));
  const availabilitySummary = $derived(
    snapshot === null
      ? ""
      : t(
          snapshot.availability.complete
            ? "player.availability.complete"
            : "player.availability.missing",
        ),
  );
  const externalOpened = $derived(snapshot !== null && openedExternalFor === sessionKey);

  $effect(() => {
    // A new session or source starts with fresh menu and metadata state.
    void sessionKey;
    metadataSessionKey = "";
    lastSeekKey = "";
    audioMenuOpen = false;
    subtitleMenuOpen = false;
  });

  $effect(() => {
    // Report the native video placeholder rectangle to the Windows libmpv
    // shell so its popup surface tracks the stage, and hide it on close.
    const open = overlayOpen;
    const native = nativeSurface;
    const element = surfaceEl;
    if (!open || !native || element === undefined) {
      return;
    }
    const sendRect = (): void => {
      const rect = element.getBoundingClientRect();
      // The native surface cannot be clipped by the scrolled DOM, so report
      // only the part of the placeholder inside the WebView viewport. When it
      // is fully scrolled out, report null to hide the surface.
      const left = Math.max(0, rect.left);
      const top = Math.max(0, rect.top);
      const right = Math.min(window.innerWidth, rect.left + rect.width);
      const bottom = Math.min(window.innerHeight, rect.top + rect.height);
      let next: PlaybackSurfaceRectDto | null = null;
      if (right - left >= 1 && bottom - top >= 1) {
        next = {
          left: roundRect(left),
          top: roundRect(top),
          width: roundRect(right - left),
          height: roundRect(bottom - top),
        };
      }
      // Sent on every poll (not only when the CSS rectangle changes): the
      // viewport-relative rectangle is identical after the user moves the app
      // window, but the native surface must be repositioned in screen space.
      void store.surface(next);
    };
    sendRect();
    const observer =
      typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => sendRect());
    observer?.observe(element);
    const timer = setInterval(sendRect, NATIVE_SURFACE_POLL_MS);
    window.addEventListener("resize", sendRect);
    return () => {
      observer?.disconnect();
      clearInterval(timer);
      window.removeEventListener("resize", sendRect);
      void store.surface(null);
    };
  });

  function roundRect(value: number): number {
    return Math.round(value * 100) / 100;
  }

  $effect(() => {
    // Apply resume/seek targets once metadata is known and whenever core bumps
    // the seek generation.
    const current = snapshot;
    const video = videoEl;
    if (current === null || video === undefined || !tier1) {
      return;
    }
    if (metadataSessionKey !== sessionKey) {
      return;
    }
    syncSeek(false);
  });

  $effect(() => {
    // Mirror core-selected audio/subtitle tracks onto the media element.
    const current = snapshot;
    const video = videoEl;
    if (current === null || video === undefined || !tier1) {
      return;
    }
    syncTrackModes();
  });

  function sidecarElements(video: HTMLVideoElement): HTMLTrackElement[] {
    return Array.from(video.querySelectorAll<HTMLTrackElement>("track"));
  }

  function sidecarTextTracks(video: HTMLVideoElement): TextTrack[] {
    const tracks: TextTrack[] = [];
    for (const element of sidecarElements(video)) {
      const track: TextTrack | null | undefined = element.track;
      if (track !== null && track !== undefined) {
        tracks.push(track);
      }
    }
    return tracks;
  }

  function embeddedTextTracks(video: HTMLVideoElement): TextTrack[] {
    const sidecars = sidecarTextTracks(video);
    const result: TextTrack[] = [];
    const list = video.textTracks;
    for (let i = 0; i < list.length; i += 1) {
      const track = list[i];
      if (track === undefined || sidecars.includes(track)) {
        continue;
      }
      if (track.kind === "subtitles" || track.kind === "captions") {
        result.push(track);
      }
    }
    return result;
  }

  function collectTracks(video: HTMLVideoElement): PlaybackTrackDto_Deserialize[] {
    const tracks: PlaybackTrackDto_Deserialize[] = [];
    const audioList = (video as VideoWithAudioTracks).audioTracks;
    if (audioList !== undefined) {
      for (let i = 0; i < audioList.length; i += 1) {
        const track = audioList[i];
        if (track === undefined) {
          continue;
        }
        tracks.push({
          id: `tier1-audio-${i}`,
          kind: "audio",
          label: typeof track.label === "string" ? track.label : "",
          language:
            typeof track.language === "string" && track.language !== "" ? track.language : null,
          codec: null,
          selected: track.enabled === true,
          supported: true,
        });
      }
    }
    embeddedTextTracks(video).forEach((track, index) => {
      tracks.push({
        id: `tier1-text-${index}`,
        kind: "subtitle",
        label: track.label,
        language: track.language === "" ? null : track.language,
        codec: null,
        selected: track.mode === "showing",
        supported: true,
      });
    });
    return tracks;
  }

  function clampMs(value: number): number {
    if (!Number.isFinite(value) || value <= 0) {
      return 0;
    }
    return Math.round(value);
  }

  function mediaPositionMs(video: HTMLVideoElement): number {
    return clampMs(video.currentTime * 1000);
  }

  function mediaDurationMs(video: HTMLVideoElement): number {
    if (Number.isFinite(video.duration) && video.duration > 0) {
      return clampMs(video.duration * 1000);
    }
    return clampMs(snapshot?.durationMs ?? 0);
  }

  function reportTelemetry(status: string, error: PlaybackErrorDto | null): void {
    const current = snapshot;
    const video = videoEl;
    if (current === null || video === undefined || !tier1) {
      return;
    }
    void store.report({
      infoHash: current.infoHash,
      fileIndex: current.fileIndex,
      seekGeneration: current.seekGeneration,
      status,
      positionMs: mediaPositionMs(video),
      durationMs: mediaDurationMs(video),
      tracks: collectTracks(video),
      error,
    });
  }

  function mediaStatus(video: HTMLVideoElement): string {
    if (video.ended) {
      return "ended";
    }
    if (video.paused) {
      return "paused";
    }
    if (snapshot?.status === "buffering" && video.readyState < 3) {
      return "buffering";
    }
    return "playing";
  }

  function errorFromMedia(error: MediaError | null): PlaybackErrorDto {
    switch (error?.code) {
      case 4:
        return { code: "unsupported", unsupported: true };
      case 3:
        return { code: "decode", unsupported: true };
      case 2:
        return { code: "network", unsupported: false };
      case 1:
        return { code: "aborted", unsupported: false };
      default:
        return { code: "unknown", unsupported: false };
    }
  }

  function eventVideo(event: Event): HTMLVideoElement | null {
    const target = event.currentTarget;
    if (!(target instanceof HTMLVideoElement) || videoEl !== target) {
      return null;
    }
    return target;
  }

  function syncSeek(force: boolean): void {
    const current = snapshot;
    const video = videoEl;
    if (current === null || video === undefined || !tier1) {
      return;
    }
    const key = `${sessionKey}:${current.seekGeneration}`;
    if (key === lastSeekKey) {
      return;
    }
    if (!force && metadataSessionKey !== sessionKey) {
      return;
    }
    lastSeekKey = key;
    const targetMs = current.seekGeneration === 0 ? current.resumePositionMs : current.positionMs;
    const knownDurationMs =
      Number.isFinite(video.duration) && video.duration > 0
        ? video.duration * 1000
        : current.durationMs;
    const boundedMs =
      knownDurationMs > 0
        ? Math.min(Math.max(0, targetMs), knownDurationMs)
        : Math.max(0, targetMs);
    video.currentTime = boundedMs / 1000;
  }

  function syncTrackModes(): void {
    const current = snapshot;
    const video = videoEl;
    if (current === null || video === undefined || !tier1) {
      return;
    }
    sidecarElements(video).forEach((element, index) => {
      const subtitle = current.subtitles[index];
      const track: TextTrack | null | undefined = element.track;
      if (subtitle === undefined || track === null || track === undefined) {
        return;
      }
      track.mode = subtitle.selected ? "showing" : "disabled";
    });
    embeddedTextTracks(video).forEach((track, index) => {
      const id = `tier1-text-${index}`;
      const matched = current.tracks.find(
        (trackInfo) => trackInfo.kind === "subtitle" && trackInfo.id === id,
      );
      track.mode = matched?.selected === true ? "showing" : "disabled";
    });
    const audioList = (video as VideoWithAudioTracks).audioTracks;
    if (audioList !== undefined) {
      for (let i = 0; i < audioList.length; i += 1) {
        const track = audioList[i];
        if (track === undefined) {
          continue;
        }
        const matched = current.tracks.find(
          (trackInfo) => trackInfo.kind === "audio" && trackInfo.id === `tier1-audio-${i}`,
        );
        if (matched !== undefined) {
          track.enabled = matched.selected;
        }
      }
    }
  }

  function playVideo(video: HTMLVideoElement, key: string): void {
    const onRejected = (): void => {
      if (sessionKey === key && videoEl === video) {
        reportTelemetry("error", { code: "autoplay", unsupported: false });
      }
    };
    try {
      const result: Promise<void> | undefined = video.play();
      if (result === undefined) {
        return;
      }
      void result.catch(onRejected);
    } catch {
      onRejected();
    }
  }

  function attemptAutoplay(video: HTMLVideoElement): void {
    const current = snapshot;
    if (current === null || !current.autoplay) {
      return;
    }
    const key = sessionKey;
    if (autoplayedKey === key) {
      return;
    }
    autoplayedKey = key;
    playVideo(video, key);
  }

  function reportReadyOnce(): void {
    const current = snapshot;
    if (
      current === null ||
      (current.status !== "loading" && current.status !== "idle") ||
      readyReportedKey === sessionKey
    ) {
      return;
    }
    readyReportedKey = sessionKey;
    reportTelemetry("ready", null);
  }

  function handleLoadedMetadata(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    metadataSessionKey = sessionKey;
    syncSeek(true);
    syncTrackModes();
    reportReadyOnce();
    attemptAutoplay(video);
  }

  function handleCanPlay(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    syncTrackModes();
    reportReadyOnce();
    attemptAutoplay(video);
  }

  function handlePlaying(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    reportTelemetry("playing", null);
  }

  function handlePause(event: Event): void {
    const video = eventVideo(event);
    if (video === null || video.ended) {
      return;
    }
    reportTelemetry("paused", null);
  }

  function handleWaiting(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    reportTelemetry("buffering", null);
  }

  function handleTimeUpdate(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    reportTelemetry(mediaStatus(video), null);
  }

  function handleSeeking(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    reportTelemetry(mediaStatus(video), null);
  }

  function handleSeeked(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    reportTelemetry(mediaStatus(video), null);
  }

  function handleEnded(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    reportTelemetry("ended", null);
  }

  function handleError(event: Event): void {
    const video = eventVideo(event);
    if (video === null) {
      return;
    }
    reportTelemetry("error", errorFromMedia(video.error));
  }

  function handleSourceError(event: Event): void {
    const source = event.currentTarget;
    const video = videoEl;
    if (!(source instanceof HTMLSourceElement) || video === undefined) {
      return;
    }
    // `<source>` failures do not bubble to the `<video>` element, so forward
    // them explicitly and treat a missing MediaError as an unsupported source.
    reportTelemetry(
      "error",
      video.error === null
        ? { code: "unsupported", unsupported: true }
        : errorFromMedia(video.error),
    );
  }

  function togglePlayback(): void {
    const current = snapshot;
    if (current === null) {
      return;
    }
    const video = tier1 ? videoEl : undefined;
    if (playing) {
      if (video !== undefined) {
        video.pause();
      }
      void store.control({ type: "pause" });
      return;
    }
    if (video !== undefined) {
      playVideo(video, sessionKey);
    }
    void store.control({ type: "play" });
  }

  function handleSeekInput(value: number): void {
    const current = snapshot;
    if (current === null) {
      return;
    }
    const max = Math.max(0, current.durationMs);
    if (max <= 0) {
      return;
    }
    const target = Math.min(max, Math.max(0, Math.round(value)));
    if (tier1 && videoEl !== undefined) {
      videoEl.currentTime = target / 1000;
    }
    void store.control({ type: "seek", positionMs: target });
  }

  function openEntry(entry: PlaybackPlaylistEntryDto | null): void {
    if (entry === null) {
      return;
    }
    void store.open(entry.infoHash, entry.fileIndex, true);
  }

  function toggleAudioMenu(): void {
    audioMenuOpen = !audioMenuOpen;
    subtitleMenuOpen = false;
  }

  function toggleSubtitleMenu(): void {
    subtitleMenuOpen = !subtitleMenuOpen;
    audioMenuOpen = false;
  }

  function handleAudioSelect(item: MenuItem): void {
    const choice = audioOptions.find((option) => option.key === item.id);
    audioMenuOpen = false;
    if (choice === undefined || !choice.supported) {
      return;
    }
    void store.control({ type: "select_audio", trackId: choice.trackId });
  }

  function handleSubtitleSelect(item: MenuItem): void {
    const choice = subtitleOptions.find((option) => option.key === item.id);
    subtitleMenuOpen = false;
    if (choice === undefined || !choice.supported) {
      return;
    }
    const trackId = choice.trackId;
    void store.control(
      trackId === null
        ? { type: "select_subtitle", trackId: null }
        : { type: "select_subtitle", trackId },
    );
  }

  async function openExternal(): Promise<void> {
    const current = snapshot;
    if (current === null || externalBusy) {
      return;
    }
    externalBusy = true;
    const key = sessionKey;
    try {
      const handoff = await store.external(
        current.infoHash,
        current.fileIndex,
        externalSourceFor(current),
      );
      if (handoff !== null && sessionKey === key) {
        openedExternalFor = key;
      }
    } finally {
      externalBusy = false;
    }
  }

  function closePlayer(): void {
    void store.close();
  }
</script>

<Dialog
  open={snapshot !== null}
  title={displayTitle}
  closeLabel={t("player.close")}
  onclose={closePlayer}
  class="player"
>
  {#if snapshot !== null}
    <div
      class="player__body"
      data-player-backend={snapshot.backend}
      data-player-status={snapshot.status}
    >
      {#if tier1}
        <div class="player__stage">
          {#key sessionKey}
            <video
              bind:this={videoEl}
              class="player__video"
              preload="metadata"
              playsinline
              crossorigin="anonymous"
              onloadedmetadata={handleLoadedMetadata}
              oncanplay={handleCanPlay}
              onplaying={handlePlaying}
              onpause={handlePause}
              onwaiting={handleWaiting}
              ontimeupdate={handleTimeUpdate}
              onseeking={handleSeeking}
              onseeked={handleSeeked}
              onended={handleEnded}
              onerror={handleError}
            >
              <source
                src={snapshot.streamUrl}
                type={snapshot.contentType}
                onerror={handleSourceError}
              />
              {#each snapshot.subtitles as subtitle (subtitle.id)}
                <track
                  kind="subtitles"
                  src={subtitle.url}
                  srclang={subtitle.language ?? ""}
                  label={subtitle.label}
                />
              {/each}
            </video>
          {/key}
        </div>
      {:else}
        {#if nativeSurface}
          <div
            bind:this={surfaceEl}
            class="player__stage player__stage--native"
            data-native-surface
          ></div>
        {/if}
        <div class="player__native" data-native-player>
          <p class="player__native-title md-typescale-title-medium">
            {t(backendLabelKey(snapshot.backend))}
          </p>
          <p class="player__native-notice md-typescale-body-medium">
            {t("player.backend.nativeNotice")}
          </p>
          {#if trackEntries.length > 0}
            <div class="player__tracks">
              <p class="player__tracks-label md-typescale-label-medium">
                {t("player.tracks.label")}
              </p>
              <ul class="player__track-list" aria-label={t("player.tracks.label")}>
                {#each trackEntries as entry (entry.key)}
                  <li class="player__track" data-selected={entry.selected ? "true" : undefined}>
                    <span class="player__track-kind md-typescale-label-small">
                      {entry.kindLabel}
                    </span>
                    <span class="player__track-name md-typescale-body-medium">
                      {entry.label}
                    </span>
                    {#if entry.meta.length > 0}
                      <span class="player__track-meta md-typescale-body-small">
                        {entry.meta}
                      </span>
                    {/if}
                    {#if entry.selected}
                      <span class="player__track-state md-typescale-label-small">
                        {t("player.track.selected")}
                      </span>
                    {/if}
                    {#if !entry.supported}
                      <span class="player__track-state md-typescale-label-small">
                        {t("player.track.notSupported")}
                      </span>
                    {/if}
                  </li>
                {/each}
              </ul>
            </div>
          {/if}
        </div>
      {/if}

      <div class="player__status-area">
        <p
          class="player__status md-typescale-label-large"
          role="status"
          aria-live="polite"
          data-player-status-text
        >
          {statusSummary}
        </p>
        {#if snapshot.path !== ""}
          <p class="player__path md-typescale-body-small">{snapshot.path}</p>
        {/if}
        {#if showAvailability}
          <div class="player__availability">
            <p class="player__availability-text md-typescale-body-small">
              {availabilitySummary}
            </p>
            <LinearProgress
              label={t("player.availability.label")}
              value={availabilityPct}
              showValue
            />
          </div>
        {/if}
      </div>

      {#if playbackError}
        <div class="player__error" role="alert" data-player-error>
          <p class="player__error-title md-typescale-title-medium">
            {t("player.error.fallbackTitle")}
          </p>
          <p class="player__error-message md-typescale-body-medium">{t(errorKey)}</p>
          <p class="player__error-hint md-typescale-body-small">
            {t("player.error.fallbackHint")}
          </p>
        </div>
      {/if}

      <div class="player__controls">
        {#if snapshot.playlist.length > 1}
          <IconButton
            icon="chevron_left"
            label={t("player.control.previous")}
            variant="standard"
            mirror
            disabled={neighbors.previous === null}
            onclick={() => openEntry(neighbors.previous)}
          />
        {/if}
        <IconButton
          icon={playing ? "pause" : "play_arrow"}
          label={playing ? t("player.control.pause") : t("player.control.play")}
          variant="filled"
          onclick={togglePlayback}
        />
        {#if snapshot.playlist.length > 1}
          <IconButton
            icon="chevron_right"
            label={t("player.control.next")}
            variant="standard"
            mirror
            disabled={neighbors.next === null}
            onclick={() => openEntry(neighbors.next)}
          />
        {/if}

        <div class="player__seek">
          <div class="player__slider">
            <Slider
              value={seekValue}
              label={t("player.control.seek")}
              min={0}
              max={durationMs > 0 ? durationMs : 0}
              step={1000}
              disabled={durationMs <= 0}
              formatValue={formatPlaybackTime}
              onchange={handleSeekInput}
            />
          </div>
          <span class="player__time md-typescale-label-medium md-numeric">
            {formatPlaybackTime(seekValue)} / {formatPlaybackTime(durationMs)}
          </span>
        </div>

        {#if audioOptions.length > 0}
          <span class="player__menu-anchor" bind:this={audioMenuOwner}>
            <IconButton
              icon="tune"
              label={t("player.control.audio")}
              variant="standard"
              hasPopup="menu"
              expanded={audioMenuOpen}
              onclick={toggleAudioMenu}
            />
            <Menu
              open={audioMenuOpen}
              items={audioMenuItems}
              label={t("player.control.audio")}
              placement="top-end"
              owner={audioMenuOwner ?? null}
              onclose={() => (audioMenuOpen = false)}
              onselect={handleAudioSelect}
            />
          </span>
        {/if}

        {#if subtitleOptions.length > 1}
          <span class="player__menu-anchor" bind:this={subtitleMenuOwner}>
            <IconButton
              icon="list"
              label={t("player.control.subtitles")}
              variant="standard"
              hasPopup="menu"
              expanded={subtitleMenuOpen}
              onclick={toggleSubtitleMenu}
            />
            <Menu
              open={subtitleMenuOpen}
              items={subtitleMenuItems}
              label={t("player.control.subtitles")}
              placement="top-end"
              owner={subtitleMenuOwner ?? null}
              onclose={() => (subtitleMenuOpen = false)}
              onselect={handleSubtitleSelect}
            />
          </span>
        {/if}

        <span class="player__external">
          <Button variant="tonal" disabled={externalBusy} onclick={() => void openExternal()}>
            {t("player.action.openExternal")}
          </Button>
        </span>
      </div>

      {#if externalOpened}
        <p class="player__external-note md-typescale-body-small" role="status">
          {t("player.action.openedExternal")}
        </p>
      {/if}
    </div>
  {/if}
</Dialog>

<style>
  :global(.dialog.player) {
    width: min(100%, 60rem);
  }

  .player__body {
    display: grid;
    gap: var(--md-sys-space-4);
    min-width: 0;
  }

  .player__stage {
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container-lowest);
  }

  .player__stage--native {
    width: 100%;
    aspect-ratio: 16 / 9;
    max-height: 60vh;
    background: var(--md-sys-color-scrim);
  }

  .player__video {
    display: block;
    width: 100%;
    max-height: 60vh;
    background: var(--md-sys-color-surface-container-lowest);
  }

  .player__native {
    display: grid;
    gap: var(--md-sys-space-2);
    padding: var(--md-sys-space-4);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container);
  }

  .player__native-title,
  .player__native-notice,
  .player__status,
  .player__path,
  .player__availability-text,
  .player__tracks-label,
  .player__error-title,
  .player__error-message,
  .player__error-hint,
  .player__external-note {
    margin: 0;
  }

  .player__native-title {
    color: var(--md-sys-color-on-surface);
  }

  .player__native-notice {
    color: var(--md-sys-color-on-surface-variant);
  }

  .player__tracks {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .player__tracks-label {
    color: var(--md-sys-color-on-surface-variant);
  }

  .player__track-list {
    display: grid;
    gap: var(--md-sys-space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .player__track {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--md-sys-space-2);
    padding: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container-high);
  }

  .player__track[data-selected="true"] {
    box-shadow: inset var(--md-comp-focus-ring-width) 0 0 var(--md-sys-color-primary);
  }

  .player__track-kind,
  .player__track-meta,
  .player__track-state {
    color: var(--md-sys-color-on-surface-variant);
  }

  .player__track-name {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .player__status-area {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .player__status {
    color: var(--md-sys-color-on-surface);
  }

  .player__path {
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .player__availability {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .player__availability-text {
    color: var(--md-sys-color-on-surface-variant);
  }

  .player__error {
    display: grid;
    gap: var(--md-sys-space-1);
    padding: var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-error-container);
    color: var(--md-sys-color-on-error-container);
  }

  .player__controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-2);
  }

  .player__seek {
    display: flex;
    flex: 1 1 16rem;
    align-items: center;
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  .player__slider {
    flex: 1;
    min-width: 0;
  }

  .player__time {
    flex: none;
    color: var(--md-sys-color-on-surface-variant);
    white-space: nowrap;
  }

  .player__menu-anchor {
    position: relative;
    display: inline-flex;
  }

  .player__external {
    display: inline-flex;
    margin-inline-start: auto;
  }

  .player__external-note {
    color: var(--md-sys-color-on-surface-variant);
  }
</style>
