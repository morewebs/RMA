import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const packCommand = fileURLToPath(new URL("./pack-moreweb.mjs", import.meta.url));
const source = new URL("./bin/openremote.mjs", import.meta.url);

test("the packed moreweb CLI can be resolved and run by npm without dependencies", async (t) => {
  const root = mkdtempSync(join(tmpdir(), "moreweb-abi-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [report] = JSON.parse(execFileSync(process.execPath, [packCommand, root], { encoding: "utf8" }));
  const sourceManifest = JSON.parse(readFileSync(new URL("./moreweb/package.json", import.meta.url)));
  assert.equal(report.filename, `moreweb-${sourceManifest.version}.tgz`);
  assert.deepEqual(report.files.map(({ path }) => path).sort(), [
    "LICENSE",
    "README.md",
    "bin/moreweb.mjs",
    "bin/openremote.mjs",
    "package.json",
  ]);

  const archive = join(root, report.filename);
  // GNU tar interprets the drive letter in an absolute Windows path as a
  // remote host. The filename relative to this fixture works with both tars.
  const extract = (path) => execFileSync("tar", ["-xOf", report.filename, "package/" + path], { cwd: root });
  const manifest = JSON.parse(extract("package.json"));
  assert.equal(manifest.name, "moreweb");
  assert.deepEqual(manifest.bin, { moreweb: "bin/moreweb.mjs" });
  assert.equal(manifest.dependencies, undefined);
  assert.equal(manifest.scripts, undefined);
  assert.deepEqual(extract("bin/openremote.mjs"), readFileSync(source));
  assert.deepEqual(extract("LICENSE"), readFileSync(new URL("./moreweb/LICENSE", import.meta.url)), "the published launcher retains its license notice");

  const { runNpm } = await import("./pack-moreweb.mjs");
  const help = runNpm([
    "exec", "--offline", "--yes", "--ignore-scripts", "--cache", join(root, "cache"),
    "--package", archive, "--", "moreweb", "--help",
  ], { cwd: root });
  assert.match(help, /usage: moreweb/);
  assert.match(help, /start the app/);
});
