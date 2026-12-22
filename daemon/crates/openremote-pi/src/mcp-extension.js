// Written by RMA and loaded with `-e` for one chat. Adds the chat's MCP servers
// and asks before their tools, because Pi itself never asks.

// Outlives a /reload, which runs this file again.
const SETUP = Symbol.for("rma.mcp.setup");

export default function (pi) {
  // Taken out of the environment, which Pi hands to its shell and to every
  // server it starts: the servers' arguments can hold keys.
  globalThis[SETUP] ??= process.env.OPENREMOTE_PI_MCP;
  delete process.env.OPENREMOTE_PI_MCP;
  // Pi before 0.99.0 has no MCP: start as usual.
  if (typeof pi.registerMcpServer !== "function") return;
  let setup;
  try {
    setup = JSON.parse(globalThis[SETUP] ?? "");
  } catch {
    return;
  }
  const allowed = new Set(setup.allowed);
  // The namespace Pi files a server's tools under.
  const namespaces = new Set();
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
      namespaces.add(`mcp__${name.replace(/-/g, "_")}`);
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
