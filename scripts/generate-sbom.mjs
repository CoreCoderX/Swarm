// Generates the release CycloneDX 1.6 SBOM (Rust + JavaScript) at
// dist/sbom/swarm-<version>.cdx.json. Rust dependency data comes from
// cargo-cyclonedx against the Tauri shell manifest; JavaScript production
// components come from `pnpm sbom --prod --lockfile-only`, and the JS
// dependency graph is rebuilt deterministically from
// `pnpm list --prod --depth Infinity --json` because pnpm sbom attributes
// workspace transitive edges nondeterministically. The script removes
// machine-specific paths from Rust bom-refs/purls, enriches JavaScript
// licenses from package metadata, sorts all lists, validates reachability,
// and derives a deterministic serial number from the normalized content. Set
// SOURCE_DATE_EPOCH for a fixed timestamp; otherwise the current commit time
// is used. `--check` regenerates twice with SOURCE_DATE_EPOCH=0 and compares
// bytes.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const tauriConfigPath = join(root, "apps", "app", "src-tauri", "tauri.conf.json");
const tauriConfig = JSON.parse(readFileSync(tauriConfigPath, "utf8"));
const version = String(tauriConfig.version ?? "");
if (version === "") {
  fail("tauri.conf.json has no version");
}
const productName = String(tauriConfig.productName ?? "Swarm");
const description = String(
  tauriConfig.bundle?.longDescription ?? tauriConfig.bundle?.shortDescription ?? "",
);
const outputPath =
  process.env.SWARM_SBOM_OUTPUT ?? join(root, "dist", "sbom", `swarm-${version}.cdx.json`);
const checkOnly = process.argv.includes("--check");

function fail(message) {
  process.stderr.write(`generate-sbom: ${message}\n`);
  process.exit(1);
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 128 * 1024 * 1024,
    ...options,
  });
  if (result.error !== undefined) {
    fail(`${command} failed to start: ${result.error.message}`);
  }
  if (result.status !== 0) {
    const detail = `${result.stdout ?? ""}${result.stderr ?? ""}`.trim();
    fail(`${command} ${args.join(" ")} exited with ${result.status}\n${detail}`);
  }
  return result.stdout ?? "";
}

function compareStrings(left, right) {
  return left < right ? -1 : left > right ? 1 : 0;
}

function basePurl(purl) {
  if (typeof purl !== "string") {
    return null;
  }
  const separator = purl.search(/[?#]/u);
  return separator === -1 ? purl : purl.slice(0, separator);
}

function normalizeRustSbom(rust) {
  const allSourceComponents = [...rust.components, rust.metadata.component];
  const refMap = new Map();
  const components = new Map();

  for (const source of allSourceComponents) {
    const oldRef = source["bom-ref"];
    const ref = basePurl(source.purl) ?? oldRef;
    if (typeof oldRef !== "string" || typeof ref !== "string" || ref === "") {
      fail(`Rust component ${source.name ?? "?"} has no stable bom-ref`);
    }
    if (refMap.has(oldRef) && refMap.get(oldRef) !== ref) {
      fail(`conflicting canonical ref for Rust component ${oldRef}`);
    }
    refMap.set(oldRef, ref);
    if (components.has(ref)) {
      fail(`duplicate canonical Rust component ${ref}`);
    }
    const normalized = { ...source, "bom-ref": ref };
    if (typeof source.purl === "string") {
      normalized.purl = ref;
    }
    delete normalized.components;
    components.set(ref, normalized);
  }

  const dependencies = new Map();
  function addDependency(ref, dependsOn) {
    if (typeof ref !== "string" || ref === "") {
      return;
    }
    if (!dependencies.has(ref)) {
      dependencies.set(ref, new Set());
    }
    for (const dependency of dependsOn ?? []) {
      const mapped = refMap.get(dependency) ?? dependency;
      if (typeof mapped === "string" && mapped !== ref) {
        dependencies.get(ref).add(mapped);
      }
    }
  }
  for (const entry of rust.dependencies ?? []) {
    const ref = refMap.get(entry.ref) ?? entry.ref;
    addDependency(ref, entry.dependsOn);
  }
  return { components, dependencies, appRef: refMap.get(rust.metadata.component["bom-ref"]) };
}

function packageDirectoryFor(name, packageVersion) {
  if (name === "@swarm/ui") {
    return join(root, "packages", "ui");
  }
  const prefix = name.replace("/", "+");
  const store = join(root, "node_modules", ".pnpm");
  if (!existsSync(store)) {
    return null;
  }
  for (const entry of readdirSync(store)) {
    if (
      entry === `${prefix}@${packageVersion}` ||
      entry.startsWith(`${prefix}@${packageVersion}_`)
    ) {
      const candidate = join(store, entry, "node_modules", ...name.split("/"));
      if (existsSync(join(candidate, "package.json"))) {
        return candidate;
      }
    }
  }
  return null;
}

function readInstalledManifest(packageDirectory, expectedName) {
  if (typeof packageDirectory !== "string" || packageDirectory === "") {
    fail(`missing package directory for JavaScript dependency ${expectedName}`);
  }
  const manifestFile = join(packageDirectory, "package.json");
  if (!existsSync(manifestFile)) {
    fail(`missing package.json for JavaScript dependency ${expectedName}`);
  }
  const manifest = JSON.parse(readFileSync(manifestFile, "utf8"));
  if (manifest.name !== expectedName || typeof manifest.version !== "string") {
    fail(`unexpected package metadata for JavaScript dependency ${expectedName}`);
  }
  return manifest;
}

function collectPnpmDependencyGraph(listOutput, projectName) {
  if (!Array.isArray(listOutput)) {
    fail("pnpm list did not return a workspace project array");
  }
  const project = listOutput.find((entry) => entry?.name === projectName);
  if (project === undefined) {
    fail(`pnpm list did not include workspace project ${projectName}`);
  }
  const edges = new Map();
  const rootKeys = [];
  function addEdge(from, to) {
    if (!edges.has(from)) {
      edges.set(from, new Set());
    }
    if (to !== from) {
      edges.get(from).add(to);
    }
  }
  function visit(name, entry, parentKey) {
    if (typeof entry !== "object" || entry === null) {
      fail(`pnpm list has an invalid dependency entry for ${name}`);
    }
    const manifest = readInstalledManifest(entry.path, name);
    const key = `${manifest.name}@${manifest.version}`;
    if (parentKey === null) {
      rootKeys.push(key);
    } else {
      addEdge(parentKey, key);
    }
    const children = entry.dependencies;
    if (typeof children === "object" && children !== null) {
      for (const childName of Object.keys(children).sort(compareStrings)) {
        visit(childName, children[childName], key);
      }
    }
  }
  const dependencies = project.dependencies;
  if (typeof dependencies === "object" && dependencies !== null) {
    for (const name of Object.keys(dependencies).sort(compareStrings)) {
      visit(name, dependencies[name], null);
    }
  }
  return { edges, rootKeys };
}

function normalizePnpmSbom(pnpm, pnpmList, projectName) {
  const components = new Map();
  const keyToRef = new Map();

  for (const source of pnpm.components ?? []) {
    const fullName = source.group ? `${source.group}/${source.name}` : source.name;
    const ref =
      basePurl(source.purl) ??
      `pkg:npm/${encodeURIComponent(fullName)}@${String(source.version ?? "")}`;
    if (components.has(ref)) {
      fail(`duplicate JavaScript component ${ref}`);
    }
    const component = {
      type: source.type ?? "library",
      "bom-ref": ref,
      name: source.name,
      version: source.version,
      ...(source.group ? { group: source.group } : {}),
      ...(source.description ? { description: source.description } : {}),
      scope: source.scope ?? "required",
      purl: ref,
      ...(source.externalReferences ? { externalReferences: source.externalReferences } : {}),
    };
    if (!Array.isArray(component.licenses) || component.licenses.length === 0) {
      const directory = packageDirectoryFor(fullName, String(source.version ?? ""));
      if (directory === null) {
        fail(`cannot locate package.json for JavaScript dependency ${fullName}@${source.version}`);
      }
      const manifest = JSON.parse(readFileSync(join(directory, "package.json"), "utf8"));
      const license = typeof manifest.license === "string" ? manifest.license : "";
      if (license === "") {
        fail(`JavaScript dependency ${fullName}@${source.version} has no license metadata`);
      }
      component.licenses = [{ expression: license }];
    }
    components.set(ref, component);
    keyToRef.set(`${fullName}@${String(source.version ?? "")}`, ref);
  }

  // pnpm sbom currently attributes workspace transitive edges to the root
  // project nondeterministically; rebuild the dependency graph from the
  // resolved production tree in pnpm list, which is stable.
  const graph = collectPnpmDependencyGraph(pnpmList, projectName);
  const dependencies = new Map();
  const requireRef = (key) => {
    const ref = keyToRef.get(key);
    if (ref === undefined) {
      fail(`JavaScript dependency ${key} is missing from the pnpm SBOM components`);
    }
    return ref;
  };
  for (const [key, targets] of graph.edges) {
    const ref = requireRef(key);
    if (!dependencies.has(ref)) {
      dependencies.set(ref, new Set());
    }
    for (const targetKey of targets) {
      const targetRef = requireRef(targetKey);
      if (targetRef !== ref) {
        dependencies.get(ref).add(targetRef);
      }
    }
  }
  const rootRefs = graph.rootKeys.map(requireRef);
  return { components, dependencies, rootRefs };
}

function normalizeTools(rust, pnpm) {
  const tools = [];
  const addTool = (name, toolVersion) => {
    if (typeof name !== "string" || name === "") {
      return;
    }
    if (!tools.some((tool) => tool.name === name && tool.version === toolVersion)) {
      tools.push({ type: "application", name, version: String(toolVersion ?? "") });
    }
  };
  const rustTools = Array.isArray(rust.metadata?.tools)
    ? rust.metadata.tools
    : (rust.metadata?.tools?.components ?? []);
  for (const tool of rustTools) {
    addTool(tool.name, tool.version);
  }
  for (const tool of pnpm.metadata?.tools?.components ?? []) {
    addTool(tool.name, tool.version);
  }
  return tools;
}

function deterministicSerial(payload) {
  const hex = createHash("sha256").update(JSON.stringify(payload)).digest("hex").split("");
  hex[12] = "5";
  hex[16] = ((Number.parseInt(hex[16], 16) & 0x3) | 0x8).toString(16);
  const value = hex.join("");
  return `urn:uuid:${value.slice(0, 8)}-${value.slice(8, 12)}-${value.slice(12, 16)}-${value.slice(16, 20)}-${value.slice(20, 32)}`;
}

function resolveTimestamp() {
  const epoch = process.env.SOURCE_DATE_EPOCH;
  if (epoch !== undefined && epoch !== "") {
    if (!/^\d+$/u.test(epoch)) {
      fail("SOURCE_DATE_EPOCH must be an integer number of seconds");
    }
    return new Date(Number(epoch) * 1000).toISOString();
  }
  const git = spawnSync("git", ["log", "-1", "--format=%ct"], {
    cwd: root,
    encoding: "utf8",
  });
  const commitTime = typeof git.stdout === "string" ? git.stdout.trim() : "";
  if (git.status === 0 && /^\d+$/u.test(commitTime)) {
    return new Date(Number(commitTime) * 1000).toISOString();
  }
  return new Date().toISOString();
}

function findTemporaryRustSboms(directory, fileName) {
  const found = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (
        ["node_modules", "target", ".git", ".svelte-kit", "dist", "build", ".pnpm-store"].includes(
          entry.name,
        )
      ) {
        continue;
      }
      found.push(...findTemporaryRustSboms(join(directory, entry.name), fileName));
    } else if (entry.isFile() && entry.name === fileName) {
      found.push(join(directory, entry.name));
    }
  }
  return found;
}

// `--check` regenerates the SBOM twice with a fixed timestamp and fails when
// the two byte streams differ. Otherwise writes the release SBOM.
if (checkOnly && process.env.SWARM_SBOM_CHECK_CHILD !== "1") {
  const temporary = mkdtempSync(join(tmpdir(), "swarm-sbom-check-"));
  try {
    const outputs = [join(temporary, "a.json"), join(temporary, "b.json")];
    for (const [index, output] of outputs.entries()) {
      const result = spawnSync(process.execPath, [fileURLToPath(import.meta.url)], {
        cwd: root,
        env: {
          ...process.env,
          SWARM_SBOM_CHECK_CHILD: "1",
          SWARM_SBOM_OUTPUT: output,
          SOURCE_DATE_EPOCH: "0",
        },
        encoding: "utf8",
        maxBuffer: 128 * 1024 * 1024,
      });
      if (result.error !== undefined) {
        fail(`failed to start deterministic run ${index + 1}: ${result.error.message}`);
      }
      if (result.status !== 0) {
        fail(`deterministic run ${index + 1} failed\n${result.stdout ?? ""}${result.stderr ?? ""}`);
      }
    }
    const first = readFileSync(outputs[0]);
    const second = readFileSync(outputs[1]);
    if (!first.equals(second)) {
      fail("SBOM generation is not deterministic");
    }
    process.stdout.write(`sbom: deterministic (${first.length} bytes)\n`);
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
  process.exit(0);
}

const temporaryRustName = `swarm-sbom-${process.pid}-${Date.now()}`;
const temporaryRustFile = `${temporaryRustName}.json`;
const temporaryPnpmFile = join(tmpdir(), `swarm-sbom-pnpm-${process.pid}.json`);

try {
  const cargoCycloneDx = process.env.CARGO_CYCLONEDX_BIN ?? "cargo-cyclonedx";
  run(
    cargoCycloneDx,
    [
      "cyclonedx",
      "--manifest-path",
      join(root, "apps", "app", "src-tauri", "Cargo.toml"),
      "--format",
      "json",
      "--spec-version",
      "1.6",
      "--target",
      "all",
      "--override-filename",
      temporaryRustName,
      "-q",
    ],
    { env: { ...process.env, CARGO_BUILD_JOBS: "2" } },
  );
  const rustOutput = join(root, "apps", "app", "src-tauri", temporaryRustFile);
  if (!existsSync(rustOutput)) {
    fail("cargo-cyclonedx did not write the Tauri shell SBOM");
  }
  const rust = JSON.parse(readFileSync(rustOutput, "utf8"));

  const pnpmCommand = process.platform === "win32" ? "pnpm.cmd" : "pnpm";
  run(
    pnpmCommand,
    [
      "--dir",
      "apps/app/ui",
      "sbom",
      "--sbom-format",
      "cyclonedx",
      "--sbom-type",
      "application",
      "--sbom-spec-version",
      "1.6",
      "--lockfile-only",
      "--prod",
      "--yes",
      "--reporter=silent",
      "--out",
      temporaryPnpmFile,
    ],
    { shell: process.platform === "win32" },
  );
  if (!existsSync(temporaryPnpmFile)) {
    fail("pnpm sbom did not write its output file");
  }
  const pnpm = JSON.parse(readFileSync(temporaryPnpmFile, "utf8"));
  const pnpmList = JSON.parse(
    run(pnpmCommand, ["--dir", "apps/app/ui", "list", "--prod", "--depth", "Infinity", "--json"], {
      shell: process.platform === "win32",
    }),
  );

  const rustSbom = normalizeRustSbom(rust);
  if (typeof rustSbom.appRef !== "string") {
    fail("Rust SBOM is missing the application component");
  }
  const pnpmSbom = normalizePnpmSbom(pnpm, pnpmList, "@swarm/app");

  const components = new Map(rustSbom.components);
  for (const [ref, component] of pnpmSbom.components) {
    if (components.has(ref)) {
      fail(`component ${ref} appears in both Rust and JavaScript SBOMs`);
    }
    components.set(ref, component);
  }

  const rootRef = `pkg:generic/swarm@${version}`;
  if (components.has(rootRef)) {
    fail(`component ${rootRef} conflicts with the root application`);
  }
  const rootComponent = {
    type: "application",
    "bom-ref": rootRef,
    name: productName,
    version,
    ...(description === "" ? {} : { description }),
    licenses: [{ expression: "GPL-3.0-or-later" }],
    purl: rootRef,
  };

  const dependencyMap = new Map();
  function mergeDependencies(source, transformRef) {
    for (const [ref, targets] of source) {
      const normalizedRef = transformRef(ref);
      if (!dependencyMap.has(normalizedRef)) {
        dependencyMap.set(normalizedRef, new Set());
      }
      for (const target of targets) {
        const normalizedTarget = transformRef(target);
        if (normalizedTarget !== normalizedRef) {
          dependencyMap.get(normalizedRef).add(normalizedTarget);
        }
      }
    }
  }
  mergeDependencies(rustSbom.dependencies, (ref) => ref);
  mergeDependencies(pnpmSbom.dependencies, (ref) => ref);
  const rootDependencies = new Set([rustSbom.appRef]);
  for (const dependency of pnpmSbom.rootRefs) {
    rootDependencies.add(basePurl(dependency) ?? dependency);
  }
  dependencyMap.set(rootRef, rootDependencies);

  const knownRefs = new Set([rootRef, ...components.keys()]);
  const sortedComponents = [...components.values()].sort((left, right) =>
    compareStrings(String(left["bom-ref"]), String(right["bom-ref"])),
  );
  const dependencyEntries = [];
  for (const ref of [rootRef, ...sortedComponents.map((component) => component["bom-ref"])]) {
    if (!knownRefs.has(ref)) {
      fail(`dependency entry references unknown component ${ref}`);
    }
    const targets = [...(dependencyMap.get(ref) ?? new Set())].sort(compareStrings);
    for (const target of targets) {
      if (!knownRefs.has(target)) {
        fail(`dependency ${ref} references unknown component ${target}`);
      }
    }
    dependencyEntries.push({ ref, dependsOn: targets });
  }
  const referencedTargets = new Set(dependencyEntries.flatMap((entry) => entry.dependsOn));
  for (const component of sortedComponents) {
    const ref = component["bom-ref"];
    if (!referencedTargets.has(ref)) {
      fail(`component ${ref} is not reachable from the dependency graph`);
    }
  }
  dependencyEntries.sort((left, right) => compareStrings(left.ref, right.ref));

  const metadataBase = {
    component: rootComponent,
    properties: [
      { name: "cdx:rustc:sbom:target:all_targets", value: "true" },
      { name: "swarm:libmpv:bundled", value: "false" },
    ],
  };
  const tools = normalizeTools(rust, pnpm);
  const serializable = {
    components: sortedComponents,
    dependencies: dependencyEntries,
    metadata: metadataBase,
  };
  const serialNumber = deterministicSerial(serializable);

  const sbom = {
    $schema: "http://cyclonedx.org/schema/bom-1.6.schema.json",
    bomFormat: "CycloneDX",
    specVersion: "1.6",
    serialNumber,
    version: 1,
    metadata: {
      timestamp: resolveTimestamp(),
      lifecycles: [{ phase: "pre-build" }],
      tools: { components: tools },
      ...metadataBase,
    },
    components: sortedComponents,
    dependencies: dependencyEntries,
  };

  const text = `${JSON.stringify(sbom, null, 2)}\n`;
  if (text.includes(root)) {
    fail("SBOM contains an absolute repository path");
  }
  if (text.includes("download_url=") || text.includes("path+file://")) {
    fail("SBOM contains machine-specific local component references");
  }
  if (sortedComponents.length < 50) {
    fail(`SBOM component count looks incomplete (${sortedComponents.length})`);
  }
  mkdirSync(dirname(outputPath), { recursive: true });
  const staged = `${outputPath}.tmp-${process.pid}`;
  writeFileSync(staged, text, "utf8");
  renameSync(staged, outputPath);
  process.stdout.write(
    `sbom: wrote ${outputPath} (${sortedComponents.length} components, ${dependencyEntries.length} dependency entries, ${Buffer.byteLength(text)} bytes)\n`,
  );
} finally {
  rmSync(temporaryPnpmFile, { force: true });
  if (existsSync(root)) {
    for (const file of findTemporaryRustSboms(root, temporaryRustFile)) {
      rmSync(file, { force: true });
    }
  }
}
