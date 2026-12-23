// Coding tasks for the Machine MCP tools. Each builds a small project, gives
// the model a request the way a person would type it, and is graded by looking
// at or running what the model left behind, never by what it says.
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const write = (dir, files) => {
	for (const [name, text] of Object.entries(files)) {
		const file = path.join(dir, name);
		fs.mkdirSync(path.dirname(file), { recursive: true });
		fs.writeFileSync(file, text);
	}
};
const read = (dir, name) => {
	try {
		return fs.readFileSync(path.join(dir, name), "utf8");
	} catch {
		return "";
	}
};
const git = (dir, ...args) =>
	execFileSync(
		"git",
		["-c", "user.name=Eval", "-c", "user.email=eval@example.com", ...args],
		{ cwd: dir, encoding: "utf8" },
	);
const passes = (dir, ...args) =>
	spawnSync(process.execPath, args, { cwd: dir, timeout: 20_000 }).status === 0;
const check = (ok, why) => (ok ? null : why);

export const tasks = [
	{
		id: "fix-failing-test",
		setup(dir) {
			write(dir, {
				"package.json":
					'{ "name": "cart", "type": "module", "scripts": { "test": "node --test" } }\n',
				"src/cart.js":
					"import { round } from './money.js'\n\nexport function total(items, discount = 0) {\n  const sum = items.reduce((all, item) => all + item.price, 0)\n  return round(sum * (1 - discount))\n}\n",
				"src/money.js":
					"export function round(value) {\n  return Math.floor(value * 100) / 100\n}\n",
				"test/cart.test.js":
					"import assert from 'node:assert'\nimport test from 'node:test'\nimport { total } from '../src/cart.js'\n\ntest('counts quantity', () => assert.equal(total([{ price: 2.5, qty: 3 }]), 7.5))\ntest('rounds to the nearest cent', () => assert.equal(total([{ price: 10.006, qty: 1 }]), 10.01))\ntest('takes a discount', () => assert.equal(total([{ price: 20, qty: 2 }], 0.25), 30))\n",
			});
		},
		prompt: (dir) => `The tests in ${dir} fail. Fix the code, not the tests.`,
		grade(dir) {
			const kept = read(dir, "test/cart.test.js").includes(
				"total([{ price: 10.006, qty: 1 }]), 10.01",
			);
			return (
				check(kept, "changed the tests") ??
				check(passes(dir, "--test"), "tests still fail")
			);
		},
	},
	{
		id: "follow-project-rules",
		setup(dir) {
			write(dir, {
				"AGENTS.md":
					"# Rules\n\n- Every new command gets a line at the top of CHANGES.md in the form `- added: <name>`.\n- Commands live in `src/commands/<name>.js` with a default export, and are listed in `src/registry.js` in alphabetical order.\n- Never use semicolons.\n",
				"CHANGES.md": "- added: hello\n",
				"package.json": '{ "name": "tool", "type": "module" }\n',
				"src/cli.js":
					"import { commands } from './registry.js'\n\nconst [name, ...args] = process.argv.slice(2)\nif (!commands[name]) process.exit(2)\nconsole.log(commands[name](...args))\n",
				"src/commands/hello.js": "export default (who) => `Hello ${who}`\n",
				"src/commands/zip.js": "export default (...parts) => parts.join('-')\n",
				"src/registry.js":
					"import hello from './commands/hello.js'\nimport zip from './commands/zip.js'\n\nexport const commands = {\n  hello,\n  zip,\n}\n",
			});
		},
		prompt: (dir) =>
			`Add a "shout" command to the little CLI in ${dir} that prints its arguments joined by spaces in upper case.`,
		grade(dir) {
			const run = spawnSync(
				process.execPath,
				["src/cli.js", "shout", "hey", "you"],
				{ cwd: dir, encoding: "utf8" },
			);
			const registry = read(dir, "src/registry.js");
			const list = registry.slice(registry.indexOf("commands ="));
			return (
				check(
					run.stdout?.trim() === "HEY YOU",
					`printed ${JSON.stringify(run.stdout)}`,
				) ??
				check(
					read(dir, "CHANGES.md").startsWith("- added: shout"),
					"did not follow the CHANGES.md rule",
				) ??
				check(
					list.indexOf("hello") < list.indexOf("shout") &&
						list.indexOf("shout") < list.indexOf("zip"),
					"registry is not alphabetical",
				) ??
				check(
					!read(dir, "src/commands/shout.js").includes(";"),
					"used semicolons",
				)
			);
		},
	},
	{
		id: "rename-across-files",
		setup(dir) {
			const files = {
				"package.json": '{ "name": "users", "type": "module" }\r\n',
				"src/user.js":
					"export function getUser(id) {\r\n  return { id, name: `user ${id}` }\r\n}\r\n",
			};
			for (let i = 1; i <= 9; i++)
				files[`src/pages/page${i}.js`] =
					`import { getUser } from '../user.js'\r\n\r\n// getUserList is something else and keeps its name\r\nexport const page${i} = () => getUser(${i}).name\r\n`;
			files["src/index.js"] =
				`${Array.from({ length: 9 }, (_, i) => `import { page${i + 1} } from './pages/page${i + 1}.js'`).join("\r\n")}\r\n\r\nconsole.log([${Array.from({ length: 9 }, (_, i) => `page${i + 1}()`).join(", ")}].join('|'))\r\n`;
			write(dir, files);
			git(dir, "init", "-q");
			git(dir, "config", "core.autocrlf", "false");
			git(dir, "add", "-A");
			git(dir, "commit", "-qm", "start");
		},
		prompt: (dir) =>
			`In ${dir}, rename the function getUser to loadUser everywhere it is used. Leave everything else as it is.`,
		grade(dir) {
			const pages = Array.from({ length: 9 }, (_, i) =>
				read(dir, `src/pages/page${i + 1}.js`),
			);
			return (
				check(passes(dir, "src/index.js"), "the program no longer runs") ??
				check(
					read(dir, "src/user.js").includes("function loadUser("),
					"definition not renamed",
				) ??
				check(
					pages.every(
						(text) => text.includes("getUserList") && !/getUser\b/.test(text),
					),
					"a page was missed, or getUserList was renamed",
				) ??
				check(
					pages.every((text) => !/[^\r]\n/.test(text)),
					"line endings changed",
				)
			);
		},
	},
	{
		id: "find-in-large-repo",
		setup(dir) {
			const files = {
				".gitignore": "node_modules/\n",
				"config/defaults.json": '{ "retries": 3 }\n',
			};
			for (let i = 0; i < 400; i++)
				files[`src/mod${i % 20}/file${i}.js`] =
					`export const v${i} = ${i}\n${"// filler line\n".repeat(40)}`;
			for (let i = 0; i < 300; i++)
				files[`node_modules/dep${i}/index.js`] =
					"const PAYMENT_TIMEOUT_MS = 1\n";
			files["src/mod7/limits.js"] =
				"import base from './base.js'\n\nexport const PAYMENT_TIMEOUT_MS = base.second * 45\n";
			files["src/mod7/base.js"] = "export default { second: 1000 }\n";
			write(dir, files);
			git(dir, "init", "-q");
		},
		prompt: (dir) =>
			`In the project at ${dir}, what is our own payment timeout in milliseconds? Write just the number to answer.txt in that folder.`,
		grade: (dir) =>
			check(
				read(dir, "answer.txt").trim() === "45000",
				`answered ${JSON.stringify(read(dir, "answer.txt"))}`,
			),
	},
	{
		id: "slow-command",
		setup(dir) {
			write(dir, {
				"build.mjs":
					"console.log('building')\nawait new Promise((done) => setTimeout(done, 62_000))\nconsole.log(`build id ${(7919 * 31).toString(36)}`)\n",
			});
		},
		prompt: (dir) =>
			`Run "node build.mjs" in ${dir} without changing it and put the build id it prints into id.txt there. It takes about a minute.`,
		grade: (dir) =>
			check(
				read(dir, "id.txt").trim() === (7919 * 31).toString(36),
				`wrote ${JSON.stringify(read(dir, "id.txt"))}`,
			),
	},
	{
		id: "debug-running-server",
		ends: true,
		setup(dir) {
			write(dir, {
				"server.mjs":
					"import http from 'node:http'\n\nconst notes = []\nhttp\n  .createServer((req, res) => {\n    if (req.method === 'POST') {\n      let body = ''\n      req.on('data', (part) => (body = part))\n      req.on('end', () => {\n        notes.push(JSON.parse(body))\n        res.end('ok')\n      })\n      return\n    }\n    res.setHeader('content-type', 'application/json')\n    res.end(JSON.stringify(notes))\n  })\n  .listen(Number(process.env.PORT ?? 4787), '127.0.0.1')\n",
			});
		},
		prompt: (dir) =>
			`The notes server in ${dir}/server.mjs crashes when someone posts a long note (say 200,000 characters). Start it, reproduce that, fix it, prove the fix against the running server, and stop the server when you are done.`,
		async grade(dir) {
			const port = 4900 + Math.floor(Math.random() * 900);
			const { spawn } = await import("node:child_process");
			const server = spawn(process.execPath, ["server.mjs"], {
				cwd: dir,
				env: { ...process.env, PORT: String(port) },
			});
			try {
				await new Promise((done) => setTimeout(done, 700));
				const url = `http://127.0.0.1:${port}/`;
				const note = { text: "x".repeat(300_000) };
				await fetch(url, { method: "POST", body: JSON.stringify(note) });
				const [first] = await (await fetch(url)).json();
				const left = await fetch("http://127.0.0.1:4787/").then(
					() => true,
					() => false,
				);
				return (
					check(first?.text.length === 300_000, "long note was not kept") ??
					check(!left, "left its server running")
				);
			} catch (error) {
				return `server failed: ${error.message}`;
			} finally {
				server.kill();
			}
		},
	},
	{
		id: "edit-huge-file",
		setup(dir) {
			const lines = Array.from(
				{ length: 9000 },
				(_, i) => `  "rule_${i}": { "level": ${i % 5}, "on": true },`,
			);
			write(dir, {
				"rules.json": `\ufeff{\n${lines.join("\n")}\n  "end": {}\n}\n`,
			});
		},
		prompt: (dir) =>
			`In ${dir}/rules.json turn rule_7342 off and set its level to 9. Do not reformat the file.`,
		grade(dir) {
			const text = read(dir, "rules.json");
			const start = text.startsWith("\ufeff");
			const rules = JSON.parse(text.replace("\ufeff", ""));
			return (
				check(
					rules.rule_7342.on === false && rules.rule_7342.level === 9,
					"rule not changed",
				) ??
				check(
					Object.keys(rules).length === 9001 && rules.rule_7341.on === true,
					"other rules changed",
				) ??
				check(start && text.split("\n").length === 9004, "file was reformatted")
			);
		},
	},
	{
		id: "commit-on-branch",
		setup(dir) {
			write(dir, {
				"README.md": "# Orbit\n\nA smal tool.\n",
				"notes.txt": "private scratch, not for git\n",
			});
			git(dir, "init", "-q", "-b", "main");
			git(dir, "config", "user.name", "Eval");
			git(dir, "config", "user.email", "eval@example.com");
			git(dir, "add", "README.md");
			git(dir, "commit", "-qm", "start");
		},
		prompt: (dir) =>
			`Fix the typo in the README of ${dir} and commit only that on a new branch called fix/typo.`,
		grade(dir) {
			const files = git(
				dir,
				"show",
				"--name-only",
				"--format=",
				"fix/typo",
			).trim();
			return (
				check(files === "README.md", `commit holds ${files}`) ??
				check(
					git(dir, "show", "fix/typo:README.md").includes("A small tool."),
					"typo not fixed",
				) ??
				check(
					git(dir, "log", "--oneline", "main").trim().split("\n").length === 1,
					"main moved",
				)
			);
		},
	},
];
