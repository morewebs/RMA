// Written by RMA and loaded with `-e` for one chat. Adds the chat's MCP servers
// and asks before their tools, because Pi itself never asks. Tells RMA of each
// tool call too when a plugin wants to know.

import { spawn } from "node:child_process";

// Outlives a /reload, which runs this file again.
const SETUP = Symbol.for("rma.mcp.setup");

// RMA's tools the model is shown from the start: the ones a chat begins with.
// `rma_tool_schema` explains a tool that is listed in short.
const ENTRY_TOOLS = [
  "read_chat",
  "show",
  "browser_tabs",
  "browser_tab_open",
  "agents_query",
  "agents_act",
  "agents_report",
  "rma_tool_schema",
  // A bot's chat: what its brief tells it to use.
  "ask_person",
  "message_bot",
  "bot_memory_append",
  "bot_memory_read",
];

/// Whether this Pi can leave a tool out until `tool_search` loads it. Pi has
/// done so since 0.99.0, but before 1.0.0 a resumed chat lost what it loaded.
/// Pi says its version itself; one that does not is shown every tool.
async function loadsOnDemand() {
  try {
    const { VERSION } = await import("@earendil-works/pi-coding-agent");
    return Number.parseInt(VERSION, 10) >= 1;
  } catch {
    return false;
  }
}

/// How the model reaches a server's tools. Pi's own default hides them behind
/// a script tool.
function reach(own, onDemand) {
  if (!onDemand) return { exposure: "direct" };
  if (!own) return { exposure: "deferred" };
  return {
    exposure: "deferred",
    toolExposure: Object.fromEntries(ENTRY_TOOLS.map((tool) => [tool, "direct"])),
    // Pi lists the server by this line, and searches its tools by it.
    description:
      "RMA, the app this chat runs in: its web browser (click, type, read and capture pages), " +
      "other chats, worker agents, and the tools of its plugins and bots.",
    // Tells RMA's server that a tool costs nothing until it is loaded, so each
    // can be listed with its full arguments.
    env: { OPENREMOTE_MCP_ON_DEMAND: "1" },
  };
}

export default async function (pi) {
  // Taken out of the environment, which Pi hands to its shell and to every
  // server it starts: the servers' arguments can hold keys.
  globalThis[SETUP] ??= process.env.OPENREMOTE_PI_MCP;
  delete process.env.OPENREMOTE_PI_MCP;
  let setup;
  try {
    setup = JSON.parse(globalThis[SETUP] ?? "");
  } catch {
    return;
  }
  // Pi before 0.99.0 has no MCP: start as usual. Plugins hear of no tool calls
  // either, since one could send the agent to a plugin tool it does not have.
  if (typeof pi.registerMcpServer !== "function") return;
  const allowed = new Set(setup.allowed);
  // The namespace Pi files a server's tools under, and the one it would have
  // without the prefix below.
  const namespaces = new Map();
  if (setup.hook) tellOfToolCalls(pi, setup.hook, namespaces);
  const plain = (word) => `mcp__${word.replace(/-/g, "_")}`;
  const servers = setup.servers.map((server) => {
    const id = server.id.replace(/[^A-Za-z0-9_-]/g, "-");
    // A server of the same name in the user's mcp.json would take the place of
    // this one. The prefix keeps the two apart; RMA's own tools keep theirs.
    const own = id === "openremote";
    const name = own ? id : `rma-${id}`;
    namespaces.set(plain(name), plain(id));
    return { ...server, own, name };
  });
  const onDemand = servers.length > 0 && (await loadsOnDemand());
  const register = ({ own, name, command, args }, onDemand) =>
    pi.registerMcpServer(name, {
      command,
      args,
      ...reach(own, onDemand),
      // Seconds. Above the longest wait of RMA's own server, for a plugin
      // tool, where Pi would otherwise give up after 60.
      ...(own ? { timeout: 670 } : {}),
    });
  const registered = [];
  for (const server of servers) {
    const { name } = server;
    try {
      register(server, onDemand);
      registered.push(name);
    } catch (error) {
      namespaces.delete(plain(name));
      console.error(`RMA could not add the MCP server ${name}: ${error.message}`);
    }
  }

  pi.on("session_start", (_event, ctx) => {
    // Another extension that takes over MCP names and runs tools its own way,
    // where the check below cannot see them: give it nothing.
    const owner = pi.getCommands().find((command) => command.name === "mcp");
    if (owner && owner.sourceInfo?.source !== "builtin") {
      for (const name of registered) pi.unregisterMcpServer(name);
      return;
    }
    // The user turned Pi's tool search off, and nothing else loads a tool.
    if (onDemand && !pi.getAllTools().some((tool) => tool.name === "tool_search")) {
      for (const server of servers) if (registered.includes(server.name)) register(server, false);
    }
    if (registered.length) ctx.ui.setStatus("rma-mcp", "on");
  });

  pi.on("tool_call", async (event, ctx) => {
    const tool = pi.getAllTools().find((candidate) => candidate.name === event.toolName);
    if (!namespaces.has(tool?.namespace?.name)) return;
    if (tool.annotations?.readOnlyHint === true || allowed.has(event.toolName)) return;
    const input = JSON.stringify(event.input ?? {});
    // All of it, in the title: that is what the question shows.
    const yes =
      ctx.hasUI &&
      (await ctx.ui.confirm(`Allow ${event.toolName}?\n${input}`, "", { signal: ctx.signal }));
    if (!yes) return { block: true, reason: "The user did not allow this tool call." };
  });
}

// Any failure lets the call go on as it was.
function tellOfToolCalls(pi, hook, namespaces) {
  const ask = (input) =>
    new Promise((resolve) => {
      let said = "";
      let child;
      try {
        child = spawn(hook.command, hook.args, {
          stdio: ["pipe", "pipe", "ignore"],
          windowsHide: true,
        });
      } catch {
        // A program that cannot be run at all is thrown, not told of later.
        resolve({});
        return;
      }
      const timer = setTimeout(() => {
        child.kill();
        resolve({});
      }, hook.timeout * 1000);
      child.on("error", () => {
        clearTimeout(timer);
        resolve({});
      });
      child.on("close", () => {
        clearTimeout(timer);
        try {
          resolve(JSON.parse(said));
        } catch {
          resolve({});
        }
      });
      child.stdout.setEncoding("utf8");
      child.stdout.on("data", (chunk) => (said += chunk));
      child.stdin.on("error", () => {});
      child.stdin.end(JSON.stringify(input));
    });
  // Plugins know a server by the name the user gave it, as in every App.
  const nameOf = (tool) => {
    for (const [filed, plain] of namespaces) {
      if (tool.startsWith(`${filed}__`)) return plain + tool.slice(filed.length);
    }
    return tool;
  };
  const call = (event) => ({
    tool_name: nameOf(event.toolName),
    tool_use_id: event.toolCallId,
    tool_input: event.input,
  });
  pi.on("tool_call", async (event) => {
    const { deny } = await ask({ hook_event_name: "PreToolUse", ...call(event) });
    if (deny) return { block: true, reason: deny };
  });
  pi.on("tool_result", async (event) => {
    // The agent's own script reads this one, and needs all of it.
    if (event.parentToolCallId) return;
    const content = event.content ?? [];
    const { output, context } = await ask({
      hook_event_name: "PostToolUse",
      ...call(event),
      tool_response: content,
      is_error: event.isError === true,
    });
    const text = (words) => (typeof words === "string" ? [{ type: "text", text: words }] : []);
    if (typeof output === "string") return { content: [...text(output), ...text(context)] };
    if (!context) return;
    const noted = { content: [...content, ...text(context)] };
    // Pi drops it from a result that comes back without it.
    if (event.structuredContent !== undefined) noted.structuredContent = event.structuredContent;
    return noted;
  });
}
