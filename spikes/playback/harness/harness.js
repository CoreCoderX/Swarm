// T0.4 playback capability harness. Runs every clip in matrix.json through one
// <video> element, records what the engine reports, and POSTs the JSON result
// to the loopback server under the same token prefix.
(() => {
  "use strict";

  const params = new URLSearchParams(location.search);
  const label = params.get("label") || "unknown";
  const autorun = params.get("autorun") !== "0";
  const video = document.getElementById("player");
  const statusEl = document.getElementById("status");
  const envEl = document.getElementById("env");
  const rowsEl = document.getElementById("rows");

  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const round = (n) =>
    typeof n === "number" && Number.isFinite(n) ? Math.round(n * 1000) / 1000 : null;

  function waitEvent(el, names, timeoutMs) {
    return new Promise((resolve) => {
      let done = false;
      const finish = (value) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        for (const name of names) el.removeEventListener(name, onEvent);
        resolve(value);
      };
      const onEvent = (event) => finish({ event: event.type, timedOut: false });
      const timer = setTimeout(() => finish({ event: "timeout", timedOut: true }), timeoutMs);
      for (const name of names) el.addEventListener(name, onEvent);
    });
  }

  function readError(v) {
    const err = v.error;
    if (!err) return null;
    return { code: err.code, message: err.message || "" };
  }

  function readQuality(v) {
    if (typeof v.getVideoPlaybackQuality === "function") {
      const q = v.getVideoPlaybackQuality();
      return { totalVideoFrames: q.totalVideoFrames, droppedVideoFrames: q.droppedVideoFrames };
    }
    if ("webkitDecodedFrameCount" in v) {
      return {
        webkitDecodedFrameCount: v.webkitDecodedFrameCount,
        webkitDroppedFrameCount: v.webkitDroppedFrameCount,
      };
    }
    return null;
  }

  function samplePixel(v) {
    if (!v.videoWidth || !v.videoHeight) return { error: "no video dimensions" };
    const canvas = document.createElement("canvas");
    canvas.width = 16;
    canvas.height = 9;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) return { error: "no 2d context" };
    try {
      ctx.drawImage(v, 0, 0, 16, 9);
      const data = ctx.getImageData(0, 0, 16, 9).data;
      let nonBlack = 0;
      let sum = 0;
      for (let i = 0; i < data.length; i += 4) {
        const value = data[i] + data[i + 1] + data[i + 2];
        sum += value;
        if (value > 24) nonBlack += 1;
      }
      return { nonBlack, total: 144, mean: round(sum / 144 / 3) };
    } catch (err) {
      return { error: String(err) };
    }
  }

  function collectAudioTracks(v) {
    const list = v.audioTracks;
    if (!list) return { supported: false };
    const tracks = [];
    for (let i = 0; i < list.length; i += 1) {
      const t = list[i];
      tracks.push({
        index: i,
        id: t.id,
        kind: t.kind,
        label: t.label,
        language: t.language,
        enabled: t.enabled,
      });
    }
    return { supported: true, length: list.length, tracks };
  }

  function collectTextTracks(v, excludeTrack) {
    const list = v.textTracks;
    if (!list) return [];
    const out = [];
    for (let i = 0; i < list.length; i += 1) {
      const t = list[i];
      if (excludeTrack && t === excludeTrack) continue;
      out.push({
        index: i,
        kind: t.kind,
        label: t.label,
        language: t.language,
        mode: t.mode,
        cues: t.cues ? t.cues.length : null,
      });
    }
    return out;
  }

  async function probeEmbeddedText(v, excludeTrack) {
    const list = v.textTracks;
    const out = [];
    if (!list) return out;
    for (let i = 0; i < list.length; i += 1) {
      const t = list[i];
      if (excludeTrack && t === excludeTrack) continue;
      let modeError = null;
      try {
        t.mode = "showing";
      } catch (err) {
        modeError = String(err);
      }
      await sleep(150);
      out.push({
        index: i,
        kind: t.kind,
        label: t.label,
        language: t.language,
        mode: t.mode,
        modeError,
        cueCount: t.cues ? t.cues.length : null,
        activeCues: t.activeCues ? t.activeCues.length : null,
      });
    }
    return out;
  }

  async function trySwitchAudio(v) {
    const list = v.audioTracks;
    if (!list) return { switched: false, reason: "audioTracks unsupported" };
    if (list.length < 2) {
      return { switched: false, reason: "fewer than 2 audio tracks exposed", length: list.length };
    }
    const before = [];
    for (let i = 0; i < list.length; i += 1) {
      before.push({
        index: i,
        label: list[i].label,
        language: list[i].language,
        enabled: list[i].enabled,
      });
    }
    const posBefore = v.currentTime;
    for (let i = 0; i < list.length; i += 1) list[i].enabled = i === 1;
    await sleep(600);
    const after = [];
    for (let i = 0; i < list.length; i += 1) {
      after.push({
        index: i,
        label: list[i].label,
        language: list[i].language,
        enabled: list[i].enabled,
      });
    }
    return {
      switched: true,
      before,
      after,
      posBefore: round(posBefore),
      posAfter: round(v.currentTime),
      advanced: v.currentTime > posBefore,
      error: readError(v),
    };
  }

  async function probeExternalTrack(trackEl, v) {
    const deadline = performance.now() + 3000;
    let preloadModeError = null;
    try {
      if (trackEl.track) trackEl.track.mode = "showing";
    } catch (err) {
      preloadModeError = String(err);
    }
    while (trackEl.readyState < 2 && performance.now() < deadline) await sleep(50);
    const t = trackEl.track;
    if (!t) return { present: false, preloadModeError };
    let modeError = null;
    try {
      t.mode = "showing";
    } catch (err) {
      modeError = String(err);
    }
    await sleep(250);
    let cues = null;
    if (t.cues) {
      cues = [];
      for (let i = 0; i < t.cues.length; i += 1) {
        const c = t.cues[i];
        cues.push({ start: round(c.startTime), end: round(c.endTime), text: c.text });
      }
    }
    return {
      present: true,
      readyState: trackEl.readyState,
      mode: t.mode,
      modeError,
      preloadModeError,
      kind: t.kind,
      label: t.label,
      language: t.language,
      cueCount: cues ? cues.length : null,
      cues,
      playingAtProbe: round(v.currentTime),
    };
  }

  async function testClip(clip) {
    const rec = {
      id: clip.id,
      container: clip.container,
      video: clip.video,
      audio: clip.audio,
      kind: clip.kind,
      subtitle: clip.subtitle || null,
      externalSubs: clip.externalSubs || null,
      mime: clip.mime,
      canPlayType: video.canPlayType(clip.mime),
    };

    video.pause();
    while (video.firstChild) video.removeChild(video.firstChild);
    video.removeAttribute("src");
    video.load();

    let trackEl = null;
    if (clip.externalSubs) {
      trackEl = document.createElement("track");
      trackEl.kind = "subtitles";
      trackEl.label = "English";
      trackEl.srclang = "en";
      trackEl.src = clip.externalSubs;
      trackEl.default = true;
      video.appendChild(trackEl);
    }

    const meta = await (async () => {
      const wait = waitEvent(video, ["loadedmetadata", "error"], 6000);
      video.src = clip.file;
      video.load();
      return wait;
    })();
    rec.metadataEvent = meta.event;
    if (meta.event !== "loadedmetadata") {
      rec.error = readError(video);
      rec.played = false;
      return rec;
    }

    const externalTrack = trackEl ? trackEl.track : null;
    rec.width = video.videoWidth;
    rec.height = video.videoHeight;
    rec.duration = round(video.duration);
    rec.audioTracksBefore = collectAudioTracks(video);
    rec.embeddedTextTracks = collectTextTracks(video, externalTrack);

    let playRejection = null;
    try {
      await video.play();
    } catch (err) {
      playRejection = String((err && err.name) || err);
    }
    rec.playPromise = playRejection ? `rejected: ${playRejection}` : "resolved";

    let vfcFrames = 0;
    let vfcActive = false;
    const onFrame = () => {
      vfcFrames += 1;
      if (vfcActive) video.requestVideoFrameCallback(onFrame);
    };
    if (typeof video.requestVideoFrameCallback === "function") {
      vfcActive = true;
      video.requestVideoFrameCallback(onFrame);
    }

    const started = performance.now();
    while (performance.now() - started < 5000) {
      if (video.error) break;
      if (video.currentTime >= 0.5 || video.ended) break;
      await sleep(100);
    }
    vfcActive = false;

    rec.currentTime = round(video.currentTime);
    rec.ended = video.ended;
    rec.paused = video.paused;
    rec.readyState = video.readyState;
    rec.error = readError(video);
    rec.vfcFrames = vfcFrames;
    rec.quality = readQuality(video);
    rec.audioDecodedBytes =
      "webkitAudioDecodedByteCount" in video ? video.webkitAudioDecodedByteCount : null;
    rec.videoDecodedBytes =
      "webkitVideoDecodedByteCount" in video ? video.webkitVideoDecodedByteCount : null;
    rec.pixel = samplePixel(video);
    rec.audioTracks = collectAudioTracks(video);
    rec.textTracksAfter = collectTextTracks(video, externalTrack);

    if (clip.kind === "multi-audio") {
      rec.audioTrackSwitch = await trySwitchAudio(video);
    }
    if (rec.embeddedTextTracks.length > 0) {
      rec.embeddedTextProbe = await probeEmbeddedText(video, externalTrack);
    }
    if (trackEl) {
      rec.externalSubsResult = await probeExternalTrack(trackEl, video);
      rec.textTracksAfterExternal = collectTextTracks(video, externalTrack);
    }

    rec.played =
      rec.currentTime >= 0.4 &&
      !rec.error &&
      ((rec.quality && rec.quality.totalVideoFrames > 0) ||
        (rec.quality && rec.quality.webkitDecodedFrameCount > 0) ||
        vfcFrames > 0 ||
        (rec.pixel && rec.pixel.nonBlack > 0));
    return rec;
  }

  function addRow(rec) {
    const tr = document.createElement("tr");
    const cells = [
      rec.id,
      rec.kind,
      rec.metadataEvent,
      rec.played ? "yes" : "no",
      rec.currentTime === undefined ? "-" : String(rec.currentTime),
      rec.quality
        ? `${rec.quality.totalVideoFrames ?? rec.quality.webkitDecodedFrameCount ?? "?"} / ${rec.pixel ? rec.pixel.nonBlack : "?"}`
        : rec.pixel
          ? `? / ${rec.pixel.nonBlack}`
          : "-",
      rec.audioTracks && rec.audioTracks.supported ? String(rec.audioTracks.length) : "unsupported",
      rec.embeddedTextTracks
        ? `${rec.embeddedTextTracks.length} embedded${rec.externalSubsResult ? `, ext cues ${rec.externalSubsResult.cueCount}` : ""}`
        : "-",
      rec.error ? `code ${rec.error.code}` : "-",
    ];
    cells.forEach((text, index) => {
      const td = document.createElement("td");
      td.textContent = text;
      if (index === 3) td.className = rec.played ? "ok" : "fail";
      tr.appendChild(td);
    });
    rowsEl.appendChild(tr);
  }

  async function postResults(results) {
    const response = await fetch(`api/results?label=${encodeURIComponent(label)}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(results),
    });
    return response.status;
  }

  async function main() {
    const env = {
      label,
      userAgent: navigator.userAgent,
      platform: navigator.platform || "",
      vendor: navigator.vendor || "",
      language: navigator.language,
      devicePixelRatio: window.devicePixelRatio,
      secureContext: window.isSecureContext,
      hasAudioTracks: "audioTracks" in HTMLVideoElement.prototype,
      hasRequestVideoFrameCallback: "requestVideoFrameCallback" in HTMLVideoElement.prototype,
      hasVideoPlaybackQuality:
        typeof HTMLVideoElement.prototype.getVideoPlaybackQuality === "function",
      canPlayType: {},
      startedAt: new Date().toISOString(),
    };
    for (const probe of [
      "video/mp4",
      'video/mp4; codecs="avc1.42E01E"',
      'video/mp4; codecs="hvc1.1.6.L30.B0"',
      'video/mp4; codecs="vp09.00.10.08"',
      'video/mp4; codecs="av01.0.05M.08"',
      'video/mp4; codecs="ac-3"',
      'video/mp4; codecs="opus"',
      "video/x-matroska",
      "video/webm",
      'video/webm; codecs="vp9, opus"',
      'video/webm; codecs="av01.0.05M.08, opus"',
      'audio/mp4; codecs="ac-3"',
      'audio/mp4; codecs="opus"',
    ]) {
      env.canPlayType[probe] = video.canPlayType(probe);
    }

    const results = { label, env, clips: [] };
    envEl.textContent = JSON.stringify(env, null, 2);

    if (!autorun) {
      statusEl.textContent = "idle (?autorun=0)";
      window.__SWARM_RESULTS__ = results;
      return;
    }

    try {
      const matrixResponse = await fetch("matrix.json", { cache: "no-store" });
      const matrix = await matrixResponse.json();
      results.matrixClips = matrix.clips.length;
      statusEl.textContent = `running ${matrix.clips.length} clips on ${label}…`;
      for (const clip of matrix.clips) {
        let rec;
        try {
          rec = await testClip(clip);
        } catch (err) {
          rec = { id: clip.id, kind: clip.kind, harnessError: String(err) };
        }
        results.clips.push(rec);
        addRow(rec);
        statusEl.textContent = `running ${matrix.clips.length} clips on ${label}… ${results.clips.length}/${matrix.clips.length}`;
      }
      results.finishedAt = new Date().toISOString();
      results.postStatus = await postResults(results);
      const played = results.clips.filter((c) => c.played).length;
      statusEl.textContent = `done: ${played}/${results.clips.length} played on ${label}`;
    } catch (err) {
      results.fatal = String(err);
      statusEl.textContent = `fatal: ${err}`;
      try {
        results.postStatus = await postResults(results);
      } catch (postErr) {
        results.postError = String(postErr);
      }
    }

    window.__SWARM_RESULTS__ = results;
    document.title = `DONE ${label}`;
    if (window.chrome && window.chrome.webview) {
      window.chrome.webview.postMessage(JSON.stringify({ done: true, label }));
    }
  }

  main();
})();
