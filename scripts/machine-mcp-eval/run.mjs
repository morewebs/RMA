// Measures how well a model works with the Machine MCP tools and nothing else.
//
//   cargo build -p openremote-machine --example stdio      (in daemon/)
//   node scripts/machine-mcp-eval/run.mjs --bin <path to the stdio example>
//
// Options: --model sonnet  --task id,id  --repeat 1  --parallel 4
//          --out results.json
//          --native   the same tasks with Claude Code's own tools, to compare
// Uses the signed-in Claude Code CLI with every built-in tool off, so a run
// spends that account's usage.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";
import { tasks } from "./tasks.mjs";

const { values: options } = parseArgs({
	options: {
		bin: { type: "string" },
		model: { type: "string", default: "sonnet" },
		task: { type: "string" },
		repeat: { type: "string", default: "1" },
		parallel: { type: "string", default: "4" },
		out: { type: "string" },
		native: { type: "boolean", default: false },
	},
});
if (!options.native && (!options.bin || !fs.existsSync(options.bin))) {
	console.error("Pass --bin with the path to the built stdio example.");
	process.exit(2);
}

const LIMIT_MS = 6 * 60_000;
const SYSTEM =
	"You are a helpful assistant in a chat app. The person you are talking to has connected their computer. Answer briefly when the work is done.";
const root = fs.mkdtempSync(path.join(os.tmpdir(), "machine-mcp-eval-"));

function ask(prompt, config, cwd) {
	const args = [
		"-p",
		"--model",
		options.model,
		"--output-format",
		"json",
		"--strict-mcp-config",
		"--setting-sources",
		"",
		"--no-session-persistence",
		"--disable-slash-commands",
	];
	if (options.native) args.push("--permission-mode", "bypassPermissions");
	else
		args.push(
			"--tools",
			"",
			"--mcp-config",
			config,
			"--allowedTools",
			"mcp__computer",
			"--system-prompt",
			SYSTEM,
		);
	return new Promise((done) => {
		const child = spawn("claude", args, {
			cwd,
			windowsHide: true,
			stdio: ["pipe", "pipe", "pipe"],
		});
		let out = "";
		let err = "";
		child.stdout.on("data", (part) => (out += part));
		child.stderr.on("data", (part) => (err += part));
		const timer = setTimeout(() => child.kill(), LIMIT_MS);
		child.on("error", (error) => done({ error: error.message }));
		child.on("close", () => {
			clearTimeout(timer);
			try {
				done(JSON.parse(out));
			} catch {
				done({ error: (err || out || "no answer").slice(0, 400) });
			}
		});
		child.stdin.end(prompt);
	});
}

async function runOne(task, round) {
	const base = path.join(root, `${task.id}-${round}`);
	const dir = path.join(base, "project");
	const chat = path.join(base, "chat");
	fs.mkdirSync(dir, { recursive: true });
	fs.mkdirSync(chat);
	task.setup(dir);
	const log = path.join(base, "calls.jsonl");
	const config = path.join(base, "mcp.json");
	const server = options.native
		? {}
		: {
				command: path.resolve(options.bin),
				args: ["--start-in", os.homedir(), "--access", "full", "--log", log],
			};
	fs.writeFileSync(
		config,
		JSON.stringify({ mcpServers: { computer: server } }),
	);
	const began = Date.now();
	const answer = await ask(task.prompt(dir), config, chat);
	const seconds = Math.round((Date.now() - began) / 1000);
	let problem;
	try {
		problem = answer.error ?? (await task.grade(dir));
	} catch (error) {
		problem = `grader: ${error.message}`;
	}
	const calls = fs.existsSync(log)
		? fs
				.readFileSync(log, "utf8")
				.trim()
				.split("\n")
				.filter(Boolean)
				.map(JSON.parse)
		: [];
	const failed = calls.filter((call) => call.failed);
	const result = {
		task: task.id,
		pass: !problem,
		problem,
		seconds,
		turns: answer.num_turns,
		calls: calls.length,
		failed: failed.length,
		characters: calls.reduce((sum, call) => sum + (call.characters ?? 0), 0),
		tools: calls.map((call) => call.tool).join(" "),
		cost: answer.total_cost_usd,
		reply: answer.result?.slice(0, 600),
		log,
	};
	console.log(
		`${result.pass ? "pass" : "FAIL"}  ${task.id.padEnd(22)} ${String(seconds).padStart(4)}s  ${String(result.calls).padStart(2)} calls, ${result.failed} failed, ${result.characters} chars, ${result.turns ?? "?"} turns${problem ? `  ${problem}` : ""}`,
	);
	return result;
}

const wanted = options.task?.split(",");
// A model that ends a server may end the wrong program. The stdio example
// refuses the commands known for that, but it cannot know them all, so run
// such a task by name and only where nothing else is running.
const left = wanted ? [] : tasks.filter((task) => task.ends);
if (left.length)
	console.log(`Not run unless named: ${left.map((task) => task.id).join(", ")}`);
const queue = tasks
	.filter((task) => (wanted ? wanted.includes(task.id) : !task.ends))
	.flatMap((task) =>
		Array.from({ length: Number(options.repeat) }, (_, round) => [task, round]),
	);
const results = [];
await Promise.all(
	Array.from({ length: Number(options.parallel) }, async () => {
		for (let next = queue.shift(); next; next = queue.shift())
			results.push(await runOne(...next));
	}),
);
const sum = (key) =>
	results.reduce((all, result) => all + (result[key] ?? 0), 0);
console.log(
	`\n${results.filter((result) => result.pass).length}/${results.length} passed, ${sum("turns")} turns, ${sum("calls")} calls, ${sum("failed")} failed, ${sum("characters")} characters, $${sum("cost").toFixed(2)}`,
);
console.log(`Logs: ${root}`);
if (options.out)
	fs.writeFileSync(options.out, JSON.stringify(results, null, 2));
process.exitCode = results.every((result) => result.pass) ? 0 : 1;
