// Device-driven Android smoke test (T7.3, slice d): installs the debug APK on
// a connected emulator or test device and exercises cold start, warm and cold
// `magnet:` intents, process-death activity recreation, and a Doze idle cycle
// using only adb. No new dependencies; run through `just android-smoke` or
// from CI after starting an emulator.
//
// The script is destructive: it clears the app's data, force-stops the app,
// and toggles the battery and Doze state of the device. Run it only against
// an emulator or a throwaway test device with a debuggable (debug) APK.

import { spawnSync } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const defaultApk = join(
  root,
  "apps",
  "app",
  "src-tauri",
  "gen",
  "android",
  "app",
  "build",
  "outputs",
  "apk",
  "universal",
  "debug",
  "app-universal-debug.apk",
);
const packageName = "dev.swarm.client";
const activityComponent = `${packageName}/.MainActivity`;
const activityPattern = /dev\.swarm\.client\/(?:\.MainActivity|dev\.swarm\.client\.MainActivity)/;
const magnetUri = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=SwarmSmoke";

const usage = `Usage: node scripts/android-smoke.mjs [options]

Runs the Android emulator smoke test against a connected device using adb.

Options:
  --apk <path>     Debug APK to install (default: ${relative(root, defaultApk).replaceAll("\\", "/")})
  --adb <path>     adb executable (default: $ANDROID_HOME/platform-tools/adb or adb on PATH)
  --serial <id>    Device serial (default: ANDROID_SERIAL or the only connected device)
  --help           Show this help
`;

class SmokeError extends Error {}

function fail(message) {
  throw new SmokeError(message);
}

function step(message) {
  process.stdout.write(`smoke: ${message}\n`);
}

function sleep(milliseconds) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);
}

function truncate(text, limit = 2000) {
  const trimmed = text.trim();
  return trimmed.length <= limit ? trimmed : `${trimmed.slice(0, limit)}...`;
}

function run(executable, args, { timeout = 120_000 } = {}) {
  const result = spawnSync(executable, args, {
    encoding: "utf8",
    timeout,
    maxBuffer: 64 * 1024 * 1024,
    windowsHide: true,
  });
  if (result.error !== undefined) {
    fail(`failed to run ${executable}: ${result.error.message}`);
  }
  return {
    status: result.status ?? 1,
    output: `${result.stdout ?? ""}${result.stderr ?? ""}`,
  };
}

function must(result, context) {
  if (result.status !== 0) {
    fail(`${context} failed (exit ${result.status}): ${truncate(result.output)}`);
  }
  return result.output;
}

function parseArgs(argv) {
  const options = {};
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--help" || arg === "-h") {
      options.help = true;
    } else if (arg === "--apk" || arg === "--adb" || arg === "--serial") {
      const value = argv[index + 1];
      if (value === undefined || value.startsWith("--")) {
        fail(`${arg} requires a value`);
      }
      options[arg.slice(2)] = value;
      index += 1;
    } else {
      fail(`unknown argument: ${arg} (run with --help)`);
    }
  }
  return options;
}

function resolveAdb(explicit) {
  if (explicit !== undefined) {
    return explicit;
  }
  const executable = process.platform === "win32" ? "adb.exe" : "adb";
  const sdk = process.env.ANDROID_HOME ?? process.env.ANDROID_SDK_ROOT;
  if (sdk !== undefined && sdk !== "") {
    const candidate = join(sdk, "platform-tools", executable);
    if (existsSync(candidate)) {
      return candidate;
    }
  }
  return executable;
}

function resolveSerial(adbPath, requested) {
  if (requested !== undefined && requested !== "") {
    return requested;
  }
  const fromEnvironment = process.env.ANDROID_SERIAL;
  if (fromEnvironment !== undefined && fromEnvironment !== "") {
    return fromEnvironment;
  }
  const output = must(run(adbPath, ["devices"], { timeout: 30_000 }), "adb devices");
  const devices = [];
  for (const line of output.split(/\r?\n/)) {
    const parts = line.trim().split(/\s+/);
    if (parts.length >= 2 && parts[0] !== "List" && parts[1] === "device") {
      devices.push(parts[0]);
    }
  }
  if (devices.length === 0) {
    fail("no Android device or emulator is connected; start one or pass --serial");
  }
  if (devices.length > 1) {
    fail(`multiple devices are connected (${devices.join(", ")}); pass --serial`);
  }
  return devices[0];
}

// An emulator under load can briefly report `offline` or abort an in-flight
// adb stream with exit 255, with empty or partial output (for example a
// logcat header), while adbd reconnects after the smoke test kills the app
// process or leaves Doze. Retry adb invocations that failed at the transport
// layer after waiting for the device to come back online; real command
// failures are returned unchanged.
const transportFailurePattern =
  /(?:^|\n)(?:adb: |error: )?(?:device offline|device '[^']*' not found|device still connecting|no devices\/emulators found|closed|protocol fault|connection reset|cannot connect to daemon)|failed to check server version|failed to connect to adb daemon/iu;

function isTransportFailure(result) {
  if (result.status === 0) {
    return false;
  }
  // adb exits 255 when the host-side transport or stream breaks mid-command;
  // remote shell failures propagate their own nonzero exit code instead.
  if (result.status === 255) {
    return true;
  }
  return transportFailurePattern.test(result.output);
}

function waitForDeviceTransport(adbPath, serial, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const state = run(adbPath, ["-s", serial, "get-state"], { timeout: 15_000 });
    if (state.status === 0 && state.output.trim() === "device") {
      const boot = run(adbPath, ["-s", serial, "shell", "getprop", "sys.boot_completed"], {
        timeout: 15_000,
      });
      if (boot.status === 0 && boot.output.trim() === "1") {
        return true;
      }
    }
    if (Date.now() >= deadline) {
      return false;
    }
    sleep(1000);
  }
}

function createAdb(adbPath, serial) {
  const prefix = ["-s", serial];
  function withTransportRetry(args, options) {
    const deadline = Date.now() + 90_000;
    let attempts = 0;
    for (;;) {
      const result = run(adbPath, [...prefix, ...args], options);
      if (!isTransportFailure(result)) {
        if (attempts > 0 && result.status === 0) {
          step(`adb transport recovered after ${attempts} retry attempt(s)`);
        }
        return result;
      }
      attempts += 1;
      if (Date.now() >= deadline) {
        return result;
      }
      const detail = truncate(result.output.replaceAll(/\s+/gu, " "), 160);
      step(
        `adb transport interrupted (exit ${result.status}${detail === "" ? "" : `: ${detail}`}); waiting for the device`,
      );
      const remaining = Math.max(1000, deadline - Date.now());
      if (!waitForDeviceTransport(adbPath, serial, remaining)) {
        return result;
      }
      sleep(1000);
    }
  }
  return {
    command(args, options) {
      return withTransportRetry(args, options);
    },
    shell(command, options) {
      return withTransportRetry(["shell", command], options);
    },
  };
}

function waitFor(description, probe, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = probe();
    if (value !== undefined && value !== null && value !== false && value !== "") {
      return value;
    }
    if (Date.now() >= deadline) {
      fail(`timed out waiting for ${description}`);
    }
    sleep(500);
  }
}

function waitForBoot(adb) {
  waitFor(
    "the device to finish booting",
    () => {
      const result = adb.shell("getprop sys.boot_completed", { timeout: 15_000 });
      return result.status === 0 && result.output.trim() === "1";
    },
    300_000,
  );
}

function pidOf(adb) {
  const result = adb.shell(`pidof ${packageName}`, { timeout: 15_000 });
  if (result.status !== 0) {
    return "";
  }
  return result.output.trim().split(/\s+/)[0] ?? "";
}

function hasProcessRecord(adb) {
  const output = adb.shell("dumpsys activity processes", { timeout: 30_000 }).output;
  return output
    .split(/\r?\n/)
    .some((line) => line.includes("ProcessRecord{") && line.includes(`${packageName}/`));
}

function resumedLine(adb) {
  const output = adb.shell("dumpsys activity activities", { timeout: 30_000 }).output;
  for (const line of output.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed.includes("ResumedActivity:") && activityPattern.test(trimmed)) {
      return trimmed;
    }
  }
  return "";
}

function activityRecord(adb) {
  const output = adb.shell("dumpsys activity activities", { timeout: 30_000 }).output;
  const lines = output.split(/\r?\n/);
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    if (!line.includes("ActivityRecord{") || !activityPattern.test(line)) {
      continue;
    }
    const block = [line];
    for (let next = index + 1; next < lines.length && next <= index + 80; next += 1) {
      if (lines[next].includes("ActivityRecord{")) {
        break;
      }
      block.push(lines[next]);
    }
    const text = block.join("\n");
    if (/haveState=/i.test(text)) {
      return text;
    }
  }
  return "";
}

function taskIdOf(line) {
  const match = / t(\d+)\}/.exec(line);
  return match === null ? "" : (match[1] ?? "");
}

function waitForResumed(adb, context) {
  return waitFor(`${context}: ${activityComponent} resumed`, () => resumedLine(adb), 30_000);
}

function waitForStopped(adb, context) {
  waitFor(`${context}: ${packageName} process to exit`, () => pidOf(adb) === "", 20_000);
  // The kernel removes the pid before ActivityManager finishes handling the
  // death and removing the old process/activity records. Launching in that
  // window can start a fresh process whose activity is torn down by the
  // pending death cleanup, leaving no resumed activity.
  waitFor(
    `${context}: ActivityManager to finish handling ${packageName} process death`,
    () => !hasProcessRecord(adb),
    20_000,
  );
}

function assertNoCrash(adb, context) {
  const output = must(
    adb.command(["logcat", "-d", "-v", "brief"], { timeout: 60_000 }),
    `${context}: read logcat`,
  );
  const lines = output.split(/\r?\n/);
  const findings = [];
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    if (line.includes("FATAL EXCEPTION")) {
      const block = lines.slice(index, index + 16).join("\n");
      if (block.includes(`Process: ${packageName}`)) {
        findings.push(block);
        index += 15;
      }
    } else if (line.includes(`ANR in ${packageName}`)) {
      findings.push(line);
    }
  }
  if (findings.length > 0) {
    fail(`${context}: ${packageName} crashed or ANRed\n${truncate(findings.join("\n"), 4000)}`);
  }
}

function settleAndCheck(adb, context) {
  sleep(1000);
  waitForResumed(adb, context);
  const pid = pidOf(adb);
  if (pid === "") {
    fail(`${context}: ${packageName} process is not running`);
  }
  assertNoCrash(adb, context);
  return pid;
}

function startActivity(adb, context, intentArguments) {
  const result = adb.shell(`am start -W ${intentArguments}`, { timeout: 120_000 });
  const output = must(result, context);
  if (!/^Status: ok$/m.test(output) || !/^Complete$/m.test(output)) {
    fail(`${context}: unexpected am start output\n${truncate(output)}`);
  }
  return output;
}

function forceStop(adb, context) {
  must(adb.shell(`am force-stop ${packageName}`, { timeout: 30_000 }), `${context}: force-stop`);
  waitForStopped(adb, context);
}

function restoreDevice(adb) {
  adb.shell("cmd deviceidle unforce", { timeout: 30_000 });
  adb.shell("dumpsys battery reset", { timeout: 30_000 });
}

function runSmoke(adb, apkPath) {
  step(`installing ${apkPath}`);
  const installed = must(
    adb.command(["install", "-r", "-t", apkPath], { timeout: 600_000 }),
    "install APK",
  );
  if (!/^Success$/m.test(installed)) {
    fail(`install APK: unexpected adb output\n${truncate(installed)}`);
  }

  step("clearing app data for a deterministic run");
  const cleared = must(adb.shell(`pm clear ${packageName}`, { timeout: 60_000 }), "clear app data");
  if (!/^Success$/m.test(cleared)) {
    fail(`clear app data: unexpected output\n${truncate(cleared)}`);
  }
  adb.shell("input keyevent KEYCODE_WAKEUP", { timeout: 15_000 });
  adb.shell("wm dismiss-keyguard", { timeout: 15_000 });
  adb.command(["logcat", "-c"], { timeout: 30_000 });

  step("cold start from the launcher intent");
  startActivity(
    adb,
    "cold start",
    `-a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n ${activityComponent}`,
  );
  const coldPid = settleAndCheck(adb, "cold start");
  step(`cold start ok (pid ${coldPid})`);

  step("warm magnet intent delivery");
  startActivity(
    adb,
    "warm magnet intent",
    `-a android.intent.action.VIEW -d '${magnetUri}' -p ${packageName}`,
  );
  const warmPid = settleAndCheck(adb, "warm magnet intent");
  if (warmPid !== coldPid) {
    fail(`warm magnet intent: expected the running process ${coldPid}, got ${warmPid}`);
  }
  step("warm magnet intent ok");

  step("cold magnet launch from an external intent");
  forceStop(adb, "cold magnet launch");
  adb.command(["logcat", "-c"], { timeout: 30_000 });
  startActivity(
    adb,
    "cold magnet launch",
    `-a android.intent.action.VIEW -d '${magnetUri}' -p ${packageName}`,
  );
  const magnetPid = settleAndCheck(adb, "cold magnet launch");
  step(`cold magnet launch ok (pid ${magnetPid})`);

  step("process-death recovery: restore the activity from saved state");
  forceStop(adb, "process-death setup");
  adb.command(["logcat", "-c"], { timeout: 30_000 });
  startActivity(
    adb,
    "process-death setup",
    `-a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n ${activityComponent}`,
  );
  const setupPid = settleAndCheck(adb, "process-death setup");
  const taskBefore = taskIdOf(resumedLine(adb));
  if (taskBefore === "") {
    fail("process-death recovery: could not determine the task id");
  }
  adb.shell("input keyevent KEYCODE_HOME", { timeout: 15_000 });
  // Android only keeps the task record across process death after the
  // activity has finished stopping and returned its saved state. Killing the
  // process while the HOME transition is still stopping the activity makes
  // ActivityManager force-remove the task ("app died, no saved state"), so a
  // relaunch would start a fresh task instead of restoring this one.
  waitFor(
    "the backgrounded activity to stop and save state",
    () => {
      const record = activityRecord(adb);
      return (
        /haveState=true/i.test(record) &&
        /icicle=Bundle\[/i.test(record) &&
        /state=STOPPED\b/.test(record) &&
        !/finishing=true\b/.test(record)
      );
    },
    30_000,
  );
  if (pidOf(adb) !== setupPid) {
    fail("process-death recovery: process exited before the simulated death");
  }
  const killed = adb.shell(`run-as ${packageName} kill -9 ${setupPid}`, { timeout: 30_000 });
  if (killed.status !== 0) {
    fail(
      `process-death recovery: run-as kill failed (a debuggable debug APK is required): ${truncate(killed.output)}`,
    );
  }
  waitForStopped(adb, "process-death kill");
  startActivity(
    adb,
    "process-death relaunch",
    `-a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n ${activityComponent}`,
  );
  const restoredPid = settleAndCheck(adb, "process-death relaunch");
  const taskAfter = taskIdOf(resumedLine(adb));
  if (taskAfter !== taskBefore) {
    fail(`process-death relaunch: expected restored task t${taskBefore}, found task t${taskAfter}`);
  }
  if (restoredPid === setupPid) {
    fail(`process-death relaunch: expected a new process, still found pid ${restoredPid}`);
  }
  step(`process-death recovery ok (task t${taskBefore}, new pid ${restoredPid})`);

  step("Doze cycle: force deep idle then release");
  must(adb.shell("dumpsys battery unplug", { timeout: 30_000 }), "Doze: unplug battery");
  must(adb.shell("cmd deviceidle force-idle deep", { timeout: 60_000 }), "Doze: force deep idle");
  waitFor(
    "deep Doze to become active",
    () => adb.shell("cmd deviceidle get deep", { timeout: 30_000 }).output.trim() === "IDLE",
    20_000,
  );
  sleep(3000);
  settleAndCheck(adb, "Doze active");
  must(adb.shell("cmd deviceidle unforce", { timeout: 60_000 }), "Doze: leave deep idle");
  must(adb.shell("dumpsys battery reset", { timeout: 30_000 }), "Doze: reset battery state");
  waitFor(
    "deep Doze to end",
    () => {
      const state = adb.shell("cmd deviceidle get deep", { timeout: 30_000 }).output.trim();
      return state !== "" && state !== "IDLE";
    },
    20_000,
  );
  sleep(3000);
  settleAndCheck(adb, "after Doze");
  step("Doze cycle ok");
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help === true) {
    process.stdout.write(usage);
    return false;
  }
  const adbPath = resolveAdb(options.adb);
  const apkPath = options.apk ?? defaultApk;
  if (!existsSync(apkPath)) {
    fail(`APK not found: ${apkPath}`);
  }
  if (statSync(apkPath).size === 0) {
    fail(`APK is empty: ${apkPath}`);
  }
  const serial = resolveSerial(adbPath, options.serial);
  const adb = createAdb(adbPath, serial);
  step(`using adb ${adbPath} on ${serial}`);
  try {
    waitForBoot(adb);
    runSmoke(adb, apkPath);
  } finally {
    restoreDevice(adb);
  }
  return true;
}

try {
  if (main()) {
    process.stdout.write("smoke: all checks passed\n");
  }
} catch (error) {
  if (error instanceof SmokeError) {
    process.stderr.write(`smoke: ${error.message}\n`);
    process.exitCode = 1;
  } else {
    throw error;
  }
}
