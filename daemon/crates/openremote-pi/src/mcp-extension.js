// Written by RMA and loaded with `-e` for one chat. Adds the chat's MCP servers
// and asks before their tools, because Pi itself never asks. Tells RMA of each
// tool call too when a plugin wants to know.

import { spawn } from "node:child_process";

// Outlives a /reload, which runs this file again.
const SETUP = Symbol.for("rma.mcp.setup");

export default function (pi) {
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
  const registered = [];
  for (const server of setup.servers) {
    const id = server.id.replace(/[^A-Za-z0-9_-]/g, "-");
    // A server of the same name in the user's mcp.json would take the place of
    // this one. The prefix keeps the two apart; RMA's own tools keep theirs.
    const own = id === "openremote";
    const name = own ? id : `rma-${id}`;
    try {
      pi.registerMcpServer(name, {
        command: server.command,
        args: server.args,
        // The default hides tools from the model behind a script tool.
        exposure: "direct",
        // Seconds. Above the longest wait of RMA's own server, for a plugin
        // tool, where Pi would otherwise give up after 60.
        ...(own ? { timeout: 670 } : {}),
      });
      registered.push(name);
      const plain = (word) => `mcp__${word.replace(/-/g, "_")}`;
      namespaces.set(plain(name), plain(id));
    } catch (error) {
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
