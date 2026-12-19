import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export function runNpm(args, options) {
  const cli = process.env.npm_execpath;
  // Windows npm.cmd is a shell shim; invoke its JS directly so paths are never
  // interpreted by cmd.exe.
  if (cli || process.platform === "win32") {
    const script = cli ?? join(dirname(process.execPath), "node_modules", "npm", "bin", "npm-cli.js");
    return execFileSync(process.execPath, [script, ...args], { encoding: "utf8", ...options });
  }
  return execFileSync("npm", args, { encoding: "utf8", ...options });
}

function pack(destination) {
  const output = resolve(destination);
  const stage = mkdtempSync(join(tmpdir(), "moreweb-pack-"));
  try {
    mkdirSync(join(stage, "bin"));
    for (const [source, target] of [
      ["./moreweb/package.json", "package.json"],
      ["./moreweb/README.md", "README.md"],
      ["./bin/moreweb.mjs", "bin/moreweb.mjs"],
      ["./bin/openremote.mjs", "bin/openremote.mjs"],
      ["./moreweb/LICENSE", "LICENSE"],
    ]) {
      copyFileSync(new URL(source, import.meta.url), join(stage, target));
    }
    return runNpm(["pack", "--json", "--offline", "--ignore-scripts", "--pack-destination", output], { cwd: stage });
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (!process.argv[2]) {
    console.error("Usage: node npm/pack-moreweb.mjs <existing-output-directory>");
    process.exitCode = 1;
  } else {
    process.stdout.write(pack(process.argv[2]));
  }
}
