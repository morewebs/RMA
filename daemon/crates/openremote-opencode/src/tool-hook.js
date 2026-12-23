// Written by RMA and loaded for one chat through its own config. Tells RMA of
// each tool call before and after it runs, so plugins can stop it or change
// what the agent reads. Any failure lets the call go on as it was.

import { spawn } from "node:child_process";

const hook = JSON.parse(process.env.OPENREMOTE_TOOL_HOOK ?? "null");

function ask(input) {
  return new Promise((resolve) => {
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
}

const call = (event) => ({
  tool_name: event.tool,
  tool_use_id: event.id,
  tool_input: event.input,
});

export default {
  id: "rma-tool-hook",
  async setup(ctx) {
    if (!hook) return;
    await ctx.tool.hook("execute.before", async (event) => {
      const { deny } = await ask({ hook_event_name: "PreToolUse", ...call(event) });
      if (deny) throw new Error(deny);
    });
    await ctx.tool.hook("execute.after", async (event) => {
      const content = event.result?.content;
      if (!Array.isArray(content)) return;
      const { output, context } = await ask({
        hook_event_name: "PostToolUse",
        ...call(event),
        tool_response: content,
      });
      const text = (words) => (typeof words === "string" ? [{ type: "text", text: words }] : []);
      const replaced = typeof output === "string";
      if (replaced || context) {
        const parts = replaced ? text(output) : content;
        event.result = { ...event.result, content: [...parts, ...text(context)] };
      }
    });
  },
};
