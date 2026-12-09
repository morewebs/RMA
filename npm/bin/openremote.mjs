#!/usr/bin/env node
// The terminal door into RMA:
// - `rma` launches the desktop GUI (printing a notice pointing CLI users to
//   `rma-cli`), and automatically falls back to `rma-cli` whenever the GUI
//   cannot be launched (headless session, unsupported GUI platform, or spawn
//   failure).
// - `rma-cli` runs the native RMA CLI binary (`rma-cli`), downloading and
//   verifying it against the release's SHA256SUMS on first run if not already
//   installed locally.
// - `rma-mcp` runs the native local stdio MCP server (`rma-mcp`), keeping
//   stdout 100% clean for JSON-RPC 2.0 frames (all progress/notices go to
//   stderr).

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { realpathSync } from "node:fs";
import { chmod, mkdir, readFile, readdir, rename, rm, stat, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, delimiter, join } from "node:path";
import { fileURLToPath } from "node:url";

const REPO = "morewebs/RMA";
const RELEASES = `https://github.com/${REPO}/releases`;
const LATEST = `${RELEASES}/latest`;
const INSTALLER = `${RELEASES}/latest/download/OpenRemote-Setup-x64.exe`;

// The release assets are version-free on purpose (the release workflow keeps
// them that way so no URL moves with a version bump). The local names are the
// ones the shell looks for beside itself at run time.
const LOCAL_APP = "OpenRemote.exe";
const LOCAL_DAEMON = "openremote-daemon.exe";

// Two records, both written atomically. The one at the root says which release
// to start; the one in the release's own directory says what it was installed
// as. The second is what lets a cache survive losing the first.
const STATE_FILE = "current.json";
const CLI_STATE_FILE = "cli-current.json";
const DIR_RECORD = "checksums.json";
const CLI_DIR_RECORD = "cli-checksums.json";

const help = (command) => `${command} - the harness console for this computer

usage: ${command} [--update | --version | --where | --help] [-- <app args>]

  (no flag)   start the app, fetching this release once if not cached
              (falls back to rma-cli automatically if GUI cannot be launched)
  --update    fetch the newest release, then start it (starting what is
              already here if it cannot be reached)
  --version   print the release that is cached or available
  --where     print the path of the console it would start
  --help      this text

For the command-line interface, run \`rma-cli\`.
For the local stdio MCP server, run \`rma-mcp\`.

The app downloads once, about 28MB, into
%LOCALAPPDATA%\\moreweb\\openremote\\<release>\\. It does not check for a newer
release on its own.`;

export function assetNamesFor(platform, arch) {
  if (platform !== "win32" || arch !== "x64") return null;
  return {
    app: "OpenRemote-windows-x64.exe",
    daemon: "openremote-daemon-windows-x64.exe",
    sums: "SHA256SUMS-portable-windows-x64",
  };
}

export function cliAssetNamesFor(platform, arch) {
  if (platform === "win32" && arch === "x64") {
    return {
      cli: "rma-cli-windows-x64.exe",
      mcp: "rma-mcp-windows-x64.exe",
      daemon: "openremote-daemon-windows-x64.exe",
      localCli: "rma-cli.exe",
      localMcp: "rma-mcp.exe",
      localDaemon: "openremote-daemon.exe",
      sums: "SHA256SUMS-cli-windows-x64",
    };
  }
  if (platform === "linux" && arch === "x64") {
    return {
      cli: "rma-cli-linux-x86_64",
      mcp: "rma-mcp-linux-x86_64",
      daemon: "openremote-daemon-linux-x86_64",
      localCli: "rma-cli",
      localMcp: "rma-mcp",
      localDaemon: "openremote-daemon",
      sums: "SHA256SUMS-cli-linux-x86_64",
    };
  }
  if (platform === "darwin" && (arch === "arm64" || arch === "x64")) {
    return {
      cli: "rma-cli-macos-universal",
      mcp: "rma-mcp-macos-universal",
      daemon: "openremote-daemon-macos-universal",
      localCli: "rma-cli",
      localMcp: "rma-mcp",
      localDaemon: "openremote-daemon",
      sums: "SHA256SUMS-cli-macos-universal",
    };
  }
  return null;
}

export function isHeadless(platform, env = {}) {
  const flag = (env.RMA_HEADLESS ?? "").trim().toLowerCase();
  if (flag === "1" || flag === "true" || flag === "yes") return true;
  if (platform === "linux") {
    const hasDisplay = Boolean((env.DISPLAY ?? "").trim() || (env.WAYLAND_DISPLAY ?? "").trim());
    if (!hasDisplay) return true;
  }
  return false;
}

export function cacheRoot(env, platform = process.platform) {
  if (platform === "win32") {
    const base = env.LOCALAPPDATA ?? env.APPDATA;
    if (!base) {
      throw new Error(
        "neither LOCALAPPDATA nor APPDATA is set, so there is nowhere to cache the download",
      );
    }
    return join(base, "moreweb", "openremote");
  }
  if (env.XDG_CACHE_HOME) {
    return join(env.XDG_CACHE_HOME, "moreweb", "openremote");
  }
  const home = env.HOME ?? env.USERPROFILE ?? homedir();
  if (!home) throw new Error("HOME is not set, so there is nowhere to cache the download");
  if (platform === "darwin") {
    return join(home, "Library", "Caches", "moreweb", "openremote");
  }
  return join(home, ".cache", "moreweb", "openremote");
}

export function cacheDir(env, tag, platform = process.platform) {
  return join(cacheRoot(env, platform), tag);
}

// releases/latest is a redirect to releases/tag/<tag>, so the tag is the only
// thing about the newest release this launcher has to know.
export function tagFromLatestUrl(url) {
  const match = /\/releases\/tag\/([^/?#]+)\s*$/.exec(url ?? "");
  return match ? decodeURIComponent(match[1]) : null;
}

export function parseSums(text) {
  const sums = new Map();
  for (const line of (text ?? "").split("\n")) {
    const fields = line.trim().split(/\s+/).filter(Boolean);
    if (fields.length < 2) continue;
    // sha256sum format: <hex>  <name>. A leading * marks a binary-mode line.
    sums.set(fields[fields.length - 1].replace(/^\*/, ""), fields[0].toLowerCase());
  }
  return sums;
}

export function checksumFor(sums, name) {
  return sums.get(name) ?? null;
}

const KNOWN_FLAGS = ["--version", "--where", "--update", "--help", "-h"];

export function parseArgs(argv) {
  const args = argv ?? [];
  const separator = args.indexOf("--");
  const own = separator === -1 ? args : args.slice(0, separator);
  const tail = separator === -1 ? [] : args.slice(separator + 1);
  const flag = own.find((arg) => KNOWN_FLAGS.includes(arg));
  const mode =
    flag === "--version"
      ? "version"
      : flag === "--where"
        ? "where"
        : flag === "--update"
          ? "update"
          : flag === "--help" || flag === "-h"
            ? "help"
            : "run";
  // Anything this launcher does not understand is the app's, not ours to
  // swallow: a mistyped flag should reach the app, not vanish silently.
  const passthrough = [...own.filter((arg) => !KNOWN_FLAGS.includes(arg)), ...tail];
  return { mode, passthrough };
}

// pnpm, `npm link` and a Windows junction all reach this file through a path
// that is not its own real path, so the name is accepted as well as the real
// path. Without this the launcher exits 0 having done nothing at all.
export function isEntry(argv1, selfPath) {
  if (!argv1) return false;
  if (basename(argv1).toLowerCase() === basename(selfPath).toLowerCase()) return true;
  try {
    return realpathSync(argv1) === realpathSync(selfPath);
  } catch {
    return false;
  }
}

export async function verifyFile(path, expectedHex) {
  if (!expectedHex) return false;
  try {
    const bytes = await readFile(path);
    return createHash("sha256").update(bytes).digest("hex") === expectedHex.toLowerCase();
  } catch {
    return false;
  }
}

async function readJson(path) {
  try {
    return JSON.parse(await readFile(path, "utf8"));
  } catch {
    return null;
  }
}

// Rename, not truncate: two runs must never leave a half-written record that
// the next run reads as no record at all.
async function writeJsonAtomic(path, value) {
  const staging = `${path}.${process.pid}.tmp`;
  await writeFile(staging, `${JSON.stringify(value, null, 2)}\n`);
  await rename(staging, path);
}

export async function readState(root, file = STATE_FILE) {
  const state = await readJson(join(root, file));
  if (!state || typeof state.tag !== "string" || typeof state.sha256 !== "object" || !state.sha256) {
    return null;
  }
  return { tag: state.tag, sha256: state.sha256 };
}

export async function writeState(root, state, file = STATE_FILE) {
  await mkdir(root, { recursive: true });
  await writeJsonAtomic(join(root, file), { tag: state.tag, sha256: state.sha256 });
}

export async function writeDirChecksums(dir, sha256, file = DIR_RECORD) {
  await mkdir(dir, { recursive: true });
  await writeJsonAtomic(join(dir, file), { sha256 });
}

async function readDirChecksums(dir, file = DIR_RECORD) {
  const record = await readJson(join(dir, file));
  return record && typeof record.sha256 === "object" && record.sha256 ? record.sha256 : null;
}

async function isFile(path) {
  try {
    return (await stat(path)).isFile();
  } catch {
    return false;
  }
}

async function modified(path) {
  try {
    return (await stat(path)).mtimeMs;
  } catch {
    return 0;
  }
}

async function fetchText(url, fetchImpl) {
  const response = await fetchImpl(url);
  if (!response.ok) throw new Error(`${url} answered ${response.status}`);
  return response.text();
}

async function fetchTo(url, dest, fetchImpl) {
  const response = await fetchImpl(url);
  if (!response.ok) throw new Error(`${url} answered ${response.status}`);
  // Held whole rather than streamed: one write, and a failure leaves nothing
  // half-verified behind.
  await writeFile(dest, Buffer.from(await response.arrayBuffer()));
}

export async function install({ tag, dir, names, fetchImpl = fetch, log = () => {} }) {
  await mkdir(dir, { recursive: true });
  const sums = parseSums(await fetchText(`${RELEASES}/download/${tag}/${names.sums}`, fetchImpl));
  const sha256 = {};
  const mine = [];
  try {
    for (const [asset, local] of [
      [names.app, LOCAL_APP],
      [names.daemon, LOCAL_DAEMON],
    ]) {
      const expected = checksumFor(sums, asset);
      if (!expected) throw new Error(`${names.sums} does not list ${asset}`);
      // A pid-unique staging name: two `openremote` runs at once must not
      // delete or rename each other's half-written file.
      const part = join(dir, `${local}.${process.pid}.part`);
      mine.push(part);
      log(`openremote: fetching ${asset}`);
      await fetchTo(`${RELEASES}/download/${tag}/${asset}`, part, fetchImpl);
      if (!(await verifyFile(part, expected))) {
        throw new Error(
          `${asset} does not match its checksum, so it was not used (expected sha256 ${expected})`,
        );
      }
      await rename(part, join(dir, local));
      sha256[local] = expected;
    }
    await writeDirChecksums(dir, sha256);
  } catch (error) {
    // Only this run's own staging files. The final names belong to whichever
    // run finished them, and deleting those is how one run breaks another.
    await Promise.all(mine.map((path) => rm(path, { force: true })));
    throw error;
  }
  return { app: join(dir, LOCAL_APP), daemon: join(dir, LOCAL_DAEMON), sha256 };
}

export async function installCliSuite({
  tag,
  dir,
  names,
  platform = process.platform,
  fetchImpl = fetch,
  log = () => {},
}) {
  await mkdir(dir, { recursive: true });
  const sums = parseSums(await fetchText(`${RELEASES}/download/${tag}/${names.sums}`, fetchImpl));
  const sha256 = {};
  const mine = [];
  try {
    const entries = [
      [names.cli, names.localCli, true],
      [names.mcp, names.localMcp, true],
      [names.daemon, names.localDaemon, false],
    ];
    for (const [asset, local, required] of entries) {
      const expected = checksumFor(sums, asset);
      if (!expected) {
        if (required) throw new Error(`${names.sums} does not list ${asset}`);
        continue;
      }
      const part = join(dir, `${local}.${process.pid}.part`);
      mine.push(part);
      log(`rma-cli: fetching ${asset}`);
      await fetchTo(`${RELEASES}/download/${tag}/${asset}`, part, fetchImpl);
      if (!(await verifyFile(part, expected))) {
        throw new Error(
          `${asset} does not match its checksum, so it was not used (expected sha256 ${expected})`,
        );
      }
      const dest = join(dir, local);
      await rename(part, dest);
      if (platform !== "win32") {
        await chmod(dest, 0o755).catch(() => {});
      }
      sha256[local] = expected;
    }
    await writeDirChecksums(dir, sha256, CLI_DIR_RECORD);
  } catch (error) {
    await Promise.all(mine.map((path) => rm(path, { force: true })));
    throw error;
  }
  return {
    cli: join(dir, names.localCli),
    mcp: join(dir, names.localMcp),
    daemon: join(dir, names.localDaemon),
    sha256,
  };
}

// One release on disk is enough. A directory that will not go is one whose
// console is still running, which is a reason to leave it alone rather than
// a reason to fail.
async function prune(root, keep) {
  let entries;
  try {
    entries = await readdir(root, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (!entry.isDirectory() || entry.name === keep) continue;
    await rm(join(root, entry.name), { recursive: true, force: true }).catch(() => {});
  }
}

async function resolveLatest(fetchImpl) {
  const response = await fetchImpl(LATEST, { redirect: "follow" });
  if (!response.ok) throw new Error(`releases/latest answered ${response.status}`);
  const tag = tagFromLatestUrl(response.url);
  // A redirect that lands somewhere else is a change to GitHub's or the
  // repo's shape, not something to guess a download URL from.
  if (!tag) throw new Error(`releases/latest landed on ${response.url}, which names no release tag`);
  return tag;
}

async function installRelease({ tag, env, platform, names, fetchImpl, log }) {
  log(`openremote: RMA ${tag} is not on this machine yet, fetching it once (about 28MB)`);
  let installed;
  try {
    installed = await install({ tag, dir: cacheDir(env, tag, platform), names, fetchImpl, log });
  } catch (error) {
    // Every failure here ends in the same place for the user, so every failure
    // says where that place is.
    throw new Error(`${error.message}\n  Install from ${INSTALLER} instead, or try again.`);
  }
  await writeState(cacheRoot(env, platform), { tag, sha256: installed.sha256 });
  await prune(cacheRoot(env, platform), tag);
  return installed;
}

// Both halves are checked against what they were installed as. There is no
// request here: the record written at install time is enough, so a warm cache
// starts offline.
async function soundCopy(dir, state) {
  if (!state) return false;
  const app = await verifyFile(join(dir, LOCAL_APP), state.sha256[LOCAL_APP]);
  const daemon = await verifyFile(join(dir, LOCAL_DAEMON), state.sha256[LOCAL_DAEMON]);
  return app && daemon;
}

async function soundCliCopy(dir, state, names) {
  if (!state) return false;
  const cli = await verifyFile(join(dir, names.localCli), state.sha256[names.localCli]);
  const mcp = await verifyFile(join(dir, names.localMcp), state.sha256[names.localMcp]);
  return cli && mcp;
}

// The root record is the one thing in the cache not addressed by tag and
// content, so losing it must not throw away a good install: any release
// directory that still carries its own record and matches it is adopted back.
async function adoptCache(root) {
  let entries;
  try {
    entries = await readdir(root, { withFileTypes: true });
  } catch {
    return null;
  }
  let best = null;
  for (const entry of entries) {
    if (!entry.isDirectory()) continue;
    const dir = join(root, entry.name);
    const sha256 = await readDirChecksums(dir);
    if (!sha256) continue;
    const candidate = { tag: entry.name, sha256 };
    if (!(await soundCopy(dir, candidate))) continue;
    const stamp = await modified(join(dir, DIR_RECORD));
    if (!best || stamp > best.stamp) best = { ...candidate, stamp };
  }
  if (!best) return null;
  const state = { tag: best.tag, sha256: best.sha256 };
  await writeState(root, state);
  return state;
}

async function ensureInstalled({ tag, state, env, platform, names, fetchImpl, log, warn }) {
  const dir = cacheDir(env, tag, platform);
  if (state && state.tag === tag && (await soundCopy(dir, state))) {
    return { app: join(dir, LOCAL_APP), daemon: join(dir, LOCAL_DAEMON) };
  }
  // A cache that is present but damaged is replaced rather than spawned: a
  // truncated exe is a crash on a window the user cannot see the reason for.
  if (state && state.tag === tag) {
    warn(`openremote: the cached copy of ${tag} did not match its checksums, fetching it again`);
    await rm(dir, { recursive: true, force: true });
  }
  return installRelease({ tag, env, platform, names, fetchImpl, log });
}

// Find an already-available native `rma-cli` or `rma-mcp` binary without
// touching the network: explicit env override -> verified release cache ->
// native binary on PATH (ignoring Node `.mjs`/`.cmd`/`.ps1` shims).
export async function findLocalTool(kind, { env = process.env, platform = process.platform, arch = process.arch } = {}) {
  const envKey = kind === "mcp" ? "RMA_MCP_BIN" : "RMA_CLI_BIN";
  const explicit = (env[envKey] ?? "").trim();
  if (explicit && (await isFile(explicit))) return explicit;

  const names = cliAssetNamesFor(platform, arch);
  if (names) {
    try {
      const root = cacheRoot(env, platform);
      const state = await readState(root, CLI_STATE_FILE);
      if (state) {
        const dir = cacheDir(env, state.tag, platform);
        if (await soundCliCopy(dir, state, names)) {
          return join(dir, kind === "mcp" ? names.localMcp : names.localCli);
        }
      }
    } catch {
      // Cache root unavailable (e.g. minimal env) - fall through to PATH.
    }
  }

  const binName =
    kind === "mcp"
      ? platform === "win32"
        ? "rma-mcp.exe"
        : "rma-mcp"
      : platform === "win32"
        ? "rma-cli.exe"
        : "rma-cli";
  const pathVar = env.PATH ?? env.Path ?? "";
  for (const dir of pathVar.split(delimiter).filter(Boolean)) {
    const candidate = join(dir, binName);
    if (!(await isFile(candidate))) continue;
    // On Unix, skip our own Node wrapper script so we never fork-bomb ourselves.
    if (platform !== "win32") {
      try {
        const head = (await readFile(candidate, "utf8")).slice(0, 64);
        if (head.startsWith("#!/usr/bin/env node")) continue;
      } catch {
        // Binary file that isn't UTF-8 is a genuine native binary.
      }
    }
    return candidate;
  }

  return null;
}

async function ensureCliTool({ kind, env, platform, arch, fetchImpl, warn }) {
  const local = await findLocalTool(kind, { env, platform, arch });
  if (local) return local;

  const names = cliAssetNamesFor(platform, arch);
  if (!names) {
    throw new Error(`there is no prebuilt rma-${kind} binary for ${platform}-${arch}`);
  }
  const root = cacheRoot(env, platform);
  const tag = await resolveLatest(fetchImpl);
  const dir = cacheDir(env, tag, platform);
  const installed = await installCliSuite({
    tag,
    dir,
    names,
    platform,
    fetchImpl,
    // Always write download progress to stderr so `rma-mcp` stdout stays pure JSON-RPC.
    log: warn,
  });
  await writeState(root, { tag, sha256: installed.sha256 }, CLI_STATE_FILE);
  return kind === "mcp" ? installed.mcp : installed.cli;
}

// A spawn that fails asynchronously (no such file, or a file the system
// quarantined) is still a failed launch. Reporting "starting" over it would be
// a lie the user cannot see through.
function waitForSpawn(child) {
  return new Promise((resolve) => {
    if (typeof child.once !== "function") {
      child.unref();
      resolve(null);
      return;
    }
    let settled = false;
    child.once("spawn", () => {
      if (settled) return;
      settled = true;
      child.unref();
      resolve(null);
    });
    child.once("error", (error) => {
      if (settled) return;
      settled = true;
      resolve(error);
    });
  });
}

function waitForExit(child) {
  return new Promise((resolve) => {
    if (typeof child.once !== "function") {
      resolve(0);
      return;
    }
    let settled = false;
    child.once("error", (error) => {
      if (settled) return;
      settled = true;
      resolve(error);
    });
    child.once("close", (code, signal) => {
      if (settled) return;
      settled = true;
      if (typeof code === "number") resolve(code);
      else resolve(signal ? 1 : 0);
    });
  });
}

/**
 * Run the native `rma-cli` or `rma-mcp` binary with inherited stdio,
 * forwarding argv and exit code. For `mcp`, stdout is never written to by this
 * launcher so JSON-RPC stdio framing stays strictly valid.
 */
export async function runTool(kind, argv, options = {}) {
  const env = options.env ?? process.env;
  const platform = options.platform ?? process.platform;
  const arch = options.arch ?? process.arch;
  const fetchImpl = options.fetchImpl ?? fetch;
  const spawnImpl = options.spawnImpl ?? spawn;
  const label = kind === "mcp" ? "rma-mcp" : "rma-cli";
  const warn = options.warn ?? ((line) => process.stderr.write(`${line}\n`));

  let binPath;
  try {
    binPath = await ensureCliTool({ kind, env, platform, arch, fetchImpl, warn });
  } catch (error) {
    warn(`${label}: ${error.message}`);
    return 1;
  }

  const child = spawnImpl(binPath, argv ?? [], {
    stdio: "inherit",
    env,
  });
  const outcome = await waitForExit(child);
  if (outcome instanceof Error) {
    warn(`${label}: could not start ${binPath}: ${outcome.message}`);
    return 1;
  }
  return outcome;
}

async function tryFallbackToCli({
  reason,
  argv,
  command,
  env,
  platform,
  arch,
  fetchImpl,
  spawnImpl,
  warn,
  allowNetwork,
}) {
  let cliPath = await findLocalTool("cli", { env, platform, arch });
  if (!cliPath && allowNetwork && cliAssetNamesFor(platform, arch)) {
    try {
      cliPath = await ensureCliTool({ kind: "cli", env, platform, arch, fetchImpl, warn });
    } catch {
      cliPath = null;
    }
  }
  if (!cliPath) return null;

  warn(`${command}: desktop GUI could not be launched (${reason}); falling back to rma-cli`);
  const child = spawnImpl(cliPath, argv ?? [], {
    stdio: "inherit",
    env,
  });
  const outcome = await waitForExit(child);
  if (outcome instanceof Error) {
    warn(`${command}: could not start fallback rma-cli (${cliPath}): ${outcome.message}`);
    return 1;
  }
  return outcome;
}

export async function main(argv, options = {}) {
  const env = options.env ?? process.env;
  const platform = options.platform ?? process.platform;
  const arch = options.arch ?? process.arch;
  const fetchImpl = options.fetchImpl ?? fetch;
  const spawnImpl = options.spawnImpl ?? spawn;
  const command = options.command ?? "openremote";
  const write = (stream) => (line) => stream.write(`${line.replace(/^openremote:/, `${command}:`)}\n`);
  const log = options.log ?? write(process.stdout);
  const warn = options.warn ?? write(process.stderr);
  const allowCliDownload = options.fallbackToCli ?? command === "rma";

  const { mode, passthrough } = parseArgs(argv);
  if (mode === "help") {
    log(help(command));
    return 0;
  }

  // Headless session on a desktop-capable platform: launch `rma-cli` directly.
  if (mode === "run" && isHeadless(platform, env)) {
    const fallbackCode = await tryFallbackToCli({
      reason: "headless environment",
      argv: passthrough,
      command,
      env,
      platform,
      arch,
      fetchImpl,
      spawnImpl,
      warn,
      allowNetwork: allowCliDownload,
    });
    if (fallbackCode !== null) return fallbackCode;
  }

  const names = assetNamesFor(platform, arch);
  if (!names) {
    if (mode === "run") {
      const fallbackCode = await tryFallbackToCli({
        reason: `no GUI npm build for ${platform}-${arch}`,
        argv: passthrough,
        command,
        env,
        platform,
        arch,
        fetchImpl,
        spawnImpl,
        warn,
        allowNetwork: allowCliDownload,
      });
      if (fallbackCode !== null) return fallbackCode;
    }
    warn(`openremote: there is no npm build of the app for ${platform}-${arch} yet.`);
    warn(`  Windows x64: ${INSTALLER}`);
    warn(`  macOS and Linux: ${RELEASES} (dmg, AppImage, deb)`);
    warn("  CLI / local MCP: run `rma-cli` or `rma-mcp`");
    return 1;
  }

  const root = cacheRoot(env, platform);
  let state = await readState(root);
  if (!state) state = await adoptCache(root);

  // Reporting the release must not fetch it, so these two answer from the
  // cache alone when there is one.
  if (mode === "version" || mode === "where") {
    const tag = state?.tag ?? (await resolveLatest(fetchImpl));
    if (mode === "version") {
      log(tag);
      return 0;
    }
    log(join(cacheDir(env, tag, platform), LOCAL_APP));
    log(join(cacheDir(env, tag, platform), LOCAL_DAEMON));
    return 0;
  }

  let tag = state?.tag ?? null;
  let installed = null;

  if (mode === "update") {
    let latest = null;
    try {
      latest = await resolveLatest(fetchImpl);
    } catch (error) {
      // Offline with a good cache: starting what is here beats starting
      // nothing, and the update simply did not happen.
      warn(
        `openremote: could not reach the newest release (${error.message}); starting ${tag ?? "nothing, there is no cache"}`,
      );
    }
    if (latest && latest !== tag) {
      tag = latest;
      installed = await installRelease({ tag, env, platform, names, fetchImpl, log });
    }
  } else if (!tag) {
    tag = await resolveLatest(fetchImpl);
  }

  if (!tag) throw new Error("no release is cached and none could be reached");

  if (!installed) {
    installed = await ensureInstalled({ tag, state, env, platform, names, fetchImpl, log, warn });
  }

  // Detached so the window outlives the terminal, which is what `code .` and
  // every other CLI launch feels like. The console starts its own daemon from
  // beside itself, so there is no sidecar to start here.
  const child = spawnImpl(installed.app, passthrough, {
    cwd: cacheDir(env, tag, platform),
    detached: true,
    stdio: "ignore",
    windowsHide: false,
  });

  const failure = await waitForSpawn(child);
  if (failure) {
    warn(`openremote: could not start ${installed.app}: ${failure.message}`);
    const fallbackCode = await tryFallbackToCli({
      reason: failure.message,
      argv: passthrough,
      command,
      env,
      platform,
      arch,
      fetchImpl,
      spawnImpl,
      warn,
      allowNetwork: allowCliDownload,
    });
    if (fallbackCode !== null) return fallbackCode;
    return 1;
  }
  log(`openremote: starting RMA ${tag}`);
  log("openremote: note — run `rma-cli` for the command-line interface (or `rma-mcp` for local MCP)");
  return 0;
}

if (isEntry(process.argv[1], fileURLToPath(import.meta.url))) {
  main(process.argv.slice(2))
    .then((code) => process.exit(code))
    .catch((error) => {
      process.stderr.write(`openremote: ${error.message}\n`);
      process.exit(1);
    });
}
