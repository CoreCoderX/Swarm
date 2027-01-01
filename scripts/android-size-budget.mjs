// Reports Android release artifact sizes and enforces the T7.3 size budgets
// (AGENTS.md section 9). With --build, builds the unsigned x86_64 release APK
// and AAB first via the Tauri CLI with Cargo capped at two jobs (AGENTS.md
// section 16). Run through `just android-size`.
//
// Baselines were measured on 2027-01-01 on Windows (branch phase/7-android,
// commit f678df5) from an unsigned release build
// (`tauri android build --target x86_64 --apk --aab`, JDK 21, NDK
// 28.2.13676358, Cargo profile release: thin LTO, one codegen unit, stripped
// symbols; see docs/adr/0003-tauri-mobile-spike.md slice (e)):
// - APK: 26,711,302 bytes (25.47 MiB), universal x86_64, unsigned.
// - AAB: 13,795,397 bytes (13.16 MiB), universalRelease x86_64.
// The ceiling is each baseline plus the 10% regression allowance from
// AGENTS.md section 9. Updating a baseline requires a fresh measurement and an
// ADR-0003 update.

import { spawnSync } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { pnpmCommand, pnpmShell } from "./pnpm-command.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const defaultPaths = {
  apk: join(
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
    "release",
    "app-universal-release-unsigned.apk",
  ),
  aab: join(
    root,
    "apps",
    "app",
    "src-tauri",
    "gen",
    "android",
    "app",
    "build",
    "outputs",
    "bundle",
    "universalRelease",
    "app-universal-release.aab",
  ),
};
const baselines = {
  apk: { label: "unsigned release APK (x86_64)", bytes: 26_711_302 },
  aab: { label: "release AAB (x86_64)", bytes: 13_795_397 },
};
const regressionAllowance = 0.1;
const budgets = {
  apk: Math.ceil(baselines.apk.bytes * (1 + regressionAllowance)),
  aab: Math.ceil(baselines.aab.bytes * (1 + regressionAllowance)),
};

const usage = `Usage: node scripts/android-size-budget.mjs [options]

Reports Android release artifact sizes and enforces the size budgets.

Options:
  --build         Build the unsigned x86_64 release APK and AAB first
  --apk <path>    APK to check (default: ${relative(root, defaultPaths.apk).replaceAll("\\", "/")})
  --aab <path>    AAB to check (default: ${relative(root, defaultPaths.aab).replaceAll("\\", "/")})
  --help          Show this help
`;

class SizeBudgetError extends Error {}

function fail(message) {
  throw new SizeBudgetError(message);
}

function formatSize(bytes) {
  return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
}

function parseArgs(argv) {
  const options = {};
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--help" || arg === "-h") {
      options.help = true;
    } else if (arg === "--build") {
      options.build = true;
    } else if (arg === "--apk" || arg === "--aab") {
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

function buildArtifacts() {
  process.stdout.write("android-size-budget: building unsigned x86_64 release APK and AAB\n");
  const result = spawnSync(
    pnpmCommand,
    [
      "--dir",
      "apps/app",
      "exec",
      "tauri",
      "android",
      "build",
      "--target",
      "x86_64",
      "--apk",
      "--aab",
    ],
    {
      cwd: root,
      env: { ...process.env, CARGO_BUILD_JOBS: "2" },
      shell: pnpmShell,
      stdio: "inherit",
    },
  );
  if (result.error !== undefined) {
    fail(`failed to start ${pnpmCommand}: ${result.error.message}`);
  }
  if (result.status !== 0) {
    fail(`Android release build failed (exit ${result.status ?? 1})`);
  }
}

function checkArtifact(kind, path) {
  const baseline = baselines[kind];
  const budget = budgets[kind];
  if (!existsSync(path)) {
    return `${baseline.label} not found: ${path} (build the release artifacts or pass --build)`;
  }
  const stats = statSync(path);
  if (!stats.isFile() || stats.size === 0) {
    return `${baseline.label} is not a non-empty file: ${path}`;
  }
  const size = stats.size;
  const headroom = budget - size;
  const status = headroom >= 0 ? "within budget" : "OVER BUDGET";
  process.stdout.write(
    `android-size-budget: ${baseline.label}: ${formatSize(size)} (${size} bytes) ${status}; ` +
      `baseline ${formatSize(baseline.bytes)} (${baseline.bytes} bytes), ` +
      `budget ${formatSize(budget)} (${budget} bytes, +${Math.round(regressionAllowance * 100)}% allowance)\n`,
  );
  if (headroom < 0) {
    return (
      `${baseline.label} is ${-headroom} bytes (${formatSize(-headroom)}) over the ` +
      `${formatSize(budget)} budget; record a fresh measurement and justify the regression ` +
      "in docs/adr/0003 (AGENTS.md section 9)"
    );
  }
  return "";
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help === true) {
    process.stdout.write(usage);
    return;
  }
  if (options.build === true) {
    buildArtifacts();
  }
  const failures = [];
  for (const [kind, path] of [
    ["apk", options.apk ?? defaultPaths.apk],
    ["aab", options.aab ?? defaultPaths.aab],
  ]) {
    const failure = checkArtifact(kind, path);
    if (failure !== "") {
      failures.push(failure);
    }
  }
  if (failures.length > 0) {
    fail(failures.join("\n"));
  }
  process.stdout.write("android-size-budget: all release artifacts within budget\n");
}

try {
  main();
} catch (error) {
  if (error instanceof SizeBudgetError) {
    process.stderr.write(`android-size-budget: ${error.message}\n`);
    process.exitCode = 1;
  } else {
    throw error;
  }
}
