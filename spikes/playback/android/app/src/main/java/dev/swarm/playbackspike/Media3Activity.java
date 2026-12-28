package dev.swarm.playbackspike;

import android.app.Activity;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.Gravity;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.WindowManager;
import android.widget.FrameLayout;

import androidx.media3.common.C;
import androidx.media3.common.Format;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MediaLibraryInfo;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.TrackSelectionOverride;
import androidx.media3.common.TrackSelectionParameters;
import androidx.media3.common.Tracks;
import androidx.media3.exoplayer.ExoPlayer;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.Callable;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/**
 * T0.4 spike: reads the matrix from the loopback server, plays every clip with
 * Media3 ExoPlayer on a SurfaceView, reports tracks, switches the second audio
 * track where present, selects a text track where present, and posts the JSON
 * result back to the server.
 */
public final class Media3Activity extends Activity {
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final CountDownLatch surfaceReady = new CountDownLatch(1);
    private SurfaceView surfaceView;

    private static final class Probe {
        final CountDownLatch ready = new CountDownLatch(1);
        final List<String> events = Collections.synchronizedList(new ArrayList<>());
        volatile PlaybackException error;
        volatile boolean ended;
        ExoPlayer player;
        Player.Listener listener;
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);
        surfaceView = new SurfaceView(this);
        root.addView(
                surfaceView,
                new FrameLayout.LayoutParams(
                        FrameLayout.LayoutParams.MATCH_PARENT,
                        FrameLayout.LayoutParams.MATCH_PARENT,
                        Gravity.CENTER));
        setContentView(root);
        surfaceView.getHolder().addCallback(new SurfaceHolder.Callback() {
            @Override
            public void surfaceCreated(SurfaceHolder holder) {
                surfaceReady.countDown();
            }

            @Override
            public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {}

            @Override
            public void surfaceDestroyed(SurfaceHolder holder) {}
        });

        final String base = getIntent().getStringExtra("base");
        final String label = getIntent().getStringExtra("label");
        if (base == null || base.isEmpty() || label == null || label.isEmpty()) {
            finish();
            return;
        }
        Thread worker = new Thread(() -> runSuite(base, label), "media3-suite");
        worker.start();
    }

    private void runSuite(String base, String label) {
        JSONObject result = new JSONObject();
        try {
            result.put("label", label);
            result.put("library", "androidx.media3 " + MediaLibraryInfo.VERSION);
            JSONObject env = new JSONObject();
            env.put("manufacturer", Build.MANUFACTURER);
            env.put("model", Build.MODEL);
            env.put("device", Build.DEVICE);
            env.put("androidRelease", Build.VERSION.RELEASE);
            env.put("sdkInt", Build.VERSION.SDK_INT);
            result.put("env", env);
            result.put("surfaceReady", surfaceReady.await(10, TimeUnit.SECONDS));
            JSONObject matrix = new JSONObject(httpGet(base + "/matrix.json"));
            JSONArray clips = matrix.getJSONArray("clips");
            result.put("matrixClips", clips.length());
            JSONArray out = new JSONArray();
            result.put("clips", out);
            for (int i = 0; i < clips.length(); i++) {
                JSONObject clip = clips.getJSONObject(i);
                JSONObject rec;
                try {
                    rec = testClip(base, clip);
                } catch (Throwable failure) {
                    rec = new JSONObject();
                    rec.put("id", clip.optString("id", "unknown"));
                    rec.put("harnessError", failure.toString());
                }
                out.put(rec);
            }
            result.put("finishedAtMs", System.currentTimeMillis());
        } catch (Throwable failure) {
            try {
                result.put("fatal", failure.toString());
            } catch (Exception ignored) {
                // The failure is already being reported through the outer catch.
            }
        }
        String json = result.toString();
        try {
            File dir = getExternalFilesDir(null);
            if (dir != null) {
                try (FileOutputStream fos = new FileOutputStream(new File(dir, label + ".json"))) {
                    fos.write(json.getBytes(StandardCharsets.UTF_8));
                }
            }
            result.put("postStatus", httpPost(base + "/api/results?label=" + label, json));
        } catch (Throwable failure) {
            try {
                result.put("postError", failure.toString());
            } catch (Exception ignored) {
                // Nothing else can be reported once JSONObject refuses the value.
            }
        }
        runOnUiThread(this::finish);
    }

    private JSONObject testClip(String base, JSONObject clip) throws Exception {
        final String kind = clip.optString("kind", "");
        final String externalSubs = clip.optString("externalSubs", "");
        JSONObject rec = new JSONObject();
        rec.put("id", clip.getString("id"));
        rec.put("container", clip.optString("container"));
        rec.put("video", clip.optString("video"));
        rec.put("audio", clip.optString("audio"));
        rec.put("kind", kind);
        rec.put("subtitle", clip.optString("subtitle", ""));
        rec.put("externalSubs", externalSubs);

        final Probe probe = new Probe();
        onMain(() -> {
            ExoPlayer player = new ExoPlayer.Builder(this).build();
            player.setVideoSurfaceView(surfaceView);
            Player.Listener listener = new Player.Listener() {
                @Override
                public void onPlaybackStateChanged(int state) {
                    probe.events.add("state:" + state);
                    if (state == Player.STATE_READY) {
                        probe.ready.countDown();
                    }
                    if (state == Player.STATE_ENDED) {
                        probe.ended = true;
                    }
                }

                @Override
                public void onPlayerError(PlaybackException error) {
                    probe.error = error;
                    probe.events.add("error:" + error.getErrorCodeName());
                    probe.ready.countDown();
                }

                @Override
                public void onTracksChanged(Tracks tracks) {
                    probe.events.add("tracks:" + tracks.getGroups().size());
                }
            };
            player.addListener(listener);
            probe.player = player;
            probe.listener = listener;
            MediaItem.Builder item = new MediaItem.Builder().setUri(base + "/" + clip.getString("file"));
            if (!externalSubs.isEmpty()) {
                MediaItem.SubtitleConfiguration subtitle =
                        new MediaItem.SubtitleConfiguration.Builder(Uri.parse(base + "/" + externalSubs))
                                .setMimeType(MimeTypes.TEXT_VTT)
                                .setLanguage("en")
                                .setLabel("English")
                                .build();
                item.setSubtitleConfigurations(Collections.singletonList(subtitle));
            }
            player.setMediaItem(item.build());
            player.prepare();
            player.play();
            return null;
        });

        boolean ready = probe.ready.await(12, TimeUnit.SECONDS);
        rec.put("ready", ready);
        if (ready && probe.error == null) {
            final long deadline = SystemClock.uptimeMillis() + 6000;
            while (SystemClock.uptimeMillis() < deadline && probe.error == null && !probe.ended) {
                long[] state = onMain(() -> new long[] {
                    probe.player.getCurrentPosition(), probe.player.getPlaybackState()
                });
                if (state[0] >= 500 || state[1] == Player.STATE_ENDED) {
                    break;
                }
                Thread.sleep(100);
            }
        }
        JSONObject snapshot = snapshot(probe);
        rec.put("snapshot", snapshot);
        rec.put("events", new JSONArray(probe.events));
        JSONObject playerState = snapshot.getJSONObject("player");
        long position = playerState.optLong("currentPosition", 0);
        boolean played = ready
                && probe.error == null
                && (position >= 400 || playerState.optInt("playbackState") == Player.STATE_ENDED);
        rec.put("played", played);

        if (ready && probe.error == null) {
            if ("multi-audio".equals(kind)) {
                rec.put("selectionSwitch", switchAudio(probe));
            }
            if ("embedded-subs".equals(kind) || !externalSubs.isEmpty()) {
                rec.put("textSelection", selectText(probe));
            }
        }

        onMain(() -> {
            probe.player.removeListener(probe.listener);
            probe.player.release();
            return null;
        });
        return rec;
    }

    private JSONObject snapshot(final Probe probe) throws Exception {
        return onMain(() -> {
            JSONObject out = new JSONObject();
            JSONObject playerState = new JSONObject();
            playerState.put("playbackState", probe.player.getPlaybackState());
            playerState.put("isPlaying", probe.player.isPlaying());
            playerState.put("currentPosition", probe.player.getCurrentPosition());
            playerState.put("duration", probe.player.getDuration());
            playerState.put("bufferedPosition", probe.player.getBufferedPosition());
            out.put("player", playerState);
            out.put("error", errorJson(probe.error));
            out.put("tracks", tracksJson(probe.player.getCurrentTracks()));
            return out;
        });
    }

    private static JSONObject errorJson(PlaybackException error) throws Exception {
        if (error == null) {
            return null;
        }
        JSONObject err = new JSONObject();
        err.put("code", error.errorCode);
        err.put("codeName", error.getErrorCodeName());
        err.put("message", String.valueOf(error.getMessage()));
        err.put("cause", error.getCause() != null ? error.getCause().toString() : "");
        return err;
    }

    private static JSONObject tracksJson(Tracks tracks) throws Exception {
        JSONObject out = new JSONObject();
        JSONArray groupsOut = new JSONArray();
        List<Tracks.Group> groups = tracks.getGroups();
        for (int g = 0; g < groups.size(); g++) {
            Tracks.Group group = groups.get(g);
            JSONObject groupOut = new JSONObject();
            groupOut.put("group", g);
            groupOut.put("type", typeName(group.getType()));
            groupOut.put("groupSelected", group.isSelected());
            groupOut.put("groupSupported", group.isSupported());
            JSONArray tracksOut = new JSONArray();
            for (int t = 0; t < group.length; t++) {
                Format format = group.getTrackFormat(t);
                JSONObject trackOut = formatJson(format);
                trackOut.put("index", t);
                trackOut.put("supported", group.isTrackSupported(t));
                trackOut.put("selected", group.isTrackSelected(t));
                tracksOut.put(trackOut);
            }
            groupOut.put("tracks", tracksOut);
            groupsOut.put(groupOut);
        }
        out.put("groups", groupsOut);
        return out;
    }

    private static JSONObject formatJson(Format format) throws Exception {
        JSONObject out = new JSONObject();
        out.put("mime", nullToEmpty(format.sampleMimeType));
        out.put("codecs", nullToEmpty(format.codecs));
        out.put("language", nullToEmpty(format.language));
        out.put("label", nullToEmpty(format.label));
        out.put("width", format.width);
        out.put("height", format.height);
        out.put("channelCount", format.channelCount);
        out.put("bitrate", format.bitrate);
        return out;
    }

    private static String typeName(int type) {
        switch (type) {
            case C.TRACK_TYPE_VIDEO:
                return "video";
            case C.TRACK_TYPE_AUDIO:
                return "audio";
            case C.TRACK_TYPE_TEXT:
                return "text";
            default:
                return "other:" + type;
        }
    }

    private static String nullToEmpty(String value) {
        return value == null ? "" : value;
    }

    private JSONObject switchAudio(final Probe probe) throws Exception {
        JSONObject out = new JSONObject();
        long positionBefore = onMain(() -> probe.player.getCurrentPosition());
        out.put("before", groupedTracks(probe, C.TRACK_TYPE_AUDIO));
        String target = onMain(() -> {
            Tracks tracks = probe.player.getCurrentTracks();
            List<Tracks.Group> groups = tracks.getGroups();
            for (int g = 0; g < groups.size(); g++) {
                Tracks.Group group = groups.get(g);
                if (group.getType() != C.TRACK_TYPE_AUDIO) {
                    continue;
                }
                for (int t = 0; t < group.length; t++) {
                    if (!group.isTrackSelected(t) && group.isTrackSupported(t)) {
                        TrackSelectionOverride override =
                                new TrackSelectionOverride(group.getMediaTrackGroup(), t);
                        TrackSelectionParameters params = probe.player
                                .getTrackSelectionParameters()
                                .buildUpon()
                                .setOverrideForType(override)
                                .build();
                        probe.player.setTrackSelectionParameters(params);
                        Format format = group.getTrackFormat(t);
                        return "group " + g + " track " + t + " " + format.language + " " + format.sampleMimeType;
                    }
                }
            }
            return null;
        });
        if (target == null) {
            out.put("switched", false);
            out.put("reason", "no supported unselected audio track in current tracks");
            return out;
        }
        Thread.sleep(900);
        long positionAfter = onMain(() -> probe.player.getCurrentPosition());
        out.put("switched", true);
        out.put("target", target);
        out.put("after", groupedTracks(probe, C.TRACK_TYPE_AUDIO));
        out.put("positionBefore", positionBefore);
        out.put("positionAfter", positionAfter);
        out.put("advancedAfterSwitch", positionAfter > positionBefore);
        out.put("error", errorJson(probe.error));
        return out;
    }

    private JSONObject selectText(final Probe probe) throws Exception {
        JSONObject out = new JSONObject();
        String target = onMain(() -> {
            Tracks tracks = probe.player.getCurrentTracks();
            List<Tracks.Group> groups = tracks.getGroups();
            for (int g = 0; g < groups.size(); g++) {
                Tracks.Group group = groups.get(g);
                if (group.getType() != C.TRACK_TYPE_TEXT) {
                    continue;
                }
                TrackSelectionOverride override =
                        new TrackSelectionOverride(group.getMediaTrackGroup(), 0);
                TrackSelectionParameters params = probe.player
                        .getTrackSelectionParameters()
                        .buildUpon()
                        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                        .setOverrideForType(override)
                        .build();
                probe.player.setTrackSelectionParameters(params);
                Format format = group.getTrackFormat(0);
                return "group " + g + " " + format.language + " " + format.label + " " + format.sampleMimeType;
            }
            return null;
        });
        if (target == null) {
            out.put("selected", false);
            out.put("reason", "no text track group in current tracks");
            return out;
        }
        Thread.sleep(400);
        out.put("selected", true);
        out.put("target", target);
        out.put("after", groupedTracks(probe, C.TRACK_TYPE_TEXT));
        return out;
    }

    private JSONObject groupedTracks(final Probe probe, final int type) throws Exception {
        return onMain(() -> {
            JSONObject out = new JSONObject();
            JSONArray groupsOut = new JSONArray();
            List<Tracks.Group> groups = probe.player.getCurrentTracks().getGroups();
            for (int g = 0; g < groups.size(); g++) {
                Tracks.Group group = groups.get(g);
                if (group.getType() != type) {
                    continue;
                }
                JSONObject groupOut = new JSONObject();
                groupOut.put("group", g);
                groupOut.put("selected", group.isSelected());
                JSONArray tracksOut = new JSONArray();
                for (int t = 0; t < group.length; t++) {
                    JSONObject trackOut = formatJson(group.getTrackFormat(t));
                    trackOut.put("index", t);
                    trackOut.put("supported", group.isTrackSupported(t));
                    trackOut.put("selected", group.isTrackSelected(t));
                    tracksOut.put(trackOut);
                }
                groupOut.put("tracks", tracksOut);
                groupsOut.put(groupOut);
            }
            out.put("groups", groupsOut);
            return out;
        });
    }

    private <T> T onMain(Callable<T> task) throws Exception {
        FutureTask<T> future = new FutureTask<>(task);
        mainHandler.post(future);
        try {
            return future.get(20, TimeUnit.SECONDS);
        } catch (ExecutionException error) {
            Throwable cause = error.getCause();
            if (cause instanceof Exception) {
                throw (Exception) cause;
            }
            throw error;
        }
    }

    private static String httpGet(String url) throws Exception {
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(10_000);
        connection.setReadTimeout(20_000);
        connection.setRequestMethod("GET");
        try {
            int code = connection.getResponseCode();
            if (code != HttpURLConnection.HTTP_OK) {
                throw new IllegalStateException("GET " + url + " -> " + code);
            }
            try (InputStream in = connection.getInputStream();
                    BufferedReader reader =
                            new BufferedReader(new InputStreamReader(in, StandardCharsets.UTF_8))) {
                StringBuilder text = new StringBuilder();
                String line;
                while ((line = reader.readLine()) != null) {
                    text.append(line).append('\n');
                }
                return text.toString();
            }
        } finally {
            connection.disconnect();
        }
    }

    private static int httpPost(String url, String body) throws Exception {
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(10_000);
        connection.setReadTimeout(20_000);
        connection.setRequestMethod("POST");
        connection.setDoOutput(true);
        connection.setRequestProperty("Content-Type", "application/json");
        byte[] bytes = body.getBytes(StandardCharsets.UTF_8);
        connection.setFixedLengthStreamingMode(bytes.length);
        try {
            try (OutputStream out = connection.getOutputStream()) {
                out.write(bytes);
            }
            return connection.getResponseCode();
        } finally {
            connection.disconnect();
        }
    }
}
