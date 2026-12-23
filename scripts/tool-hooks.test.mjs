// The scripts RMA hands to OpenCode and Pi so plugins hear of tool calls, run
// as those Apps run them, with a small program in the daemon's place.

import assert from 'node:assert/strict';
import { test } from 'node:test';

const CRATES = new URL('../daemon/crates/', import.meta.url);
const text = (words) => ({ type: 'text', text: words });
const picture = { type: 'image', data: 'AAAA' };

/// A hook whose program answers `reply`, or one that cannot be run.
const hookThat = (reply) => ({
  command: process.execPath,
  args: ['-e', `process.stdin.resume().on("end", () => console.log(${JSON.stringify(JSON.stringify(reply))}))`],
  timeout: 10,
});
const broken = { command: 'no\0such', args: [], timeout: 10 };

let loads = 0;
const load = async (file) => (await import(`${new URL(file, CRATES)}?${loads++}`)).default;

async function opencode(hook) {
  process.env.OPENREMOTE_TOOL_HOOK = JSON.stringify(hook);
  const plugin = await load('openremote-opencode/src/tool-hook.js');
  delete process.env.OPENREMOTE_TOOL_HOOK;
  const on = {};
  await plugin.setup({ tool: { hook: async (name, run) => (on[name] = run) } });
  return {
    before: () => on['execute.before']({ tool: 'bash', id: 'c1', input: {} }),
    async after(content) {
      const event = { tool: 'bash', id: 'c1', input: {}, result: { content } };
      await on['execute.after'](event);
      return event.result.content;
    },
  };
}

async function pi(hook) {
  delete globalThis[Symbol.for('rma.mcp.setup')];
  process.env.OPENREMOTE_PI_MCP = JSON.stringify({ servers: [], allowed: [], hook });
  const on = {};
  const extension = await load('openremote-pi/src/mcp-extension.js');
  extension({
    registerMcpServer() {},
    getAllTools: () => [],
    on: (name, run) => (on[name] ??= run),
  });
  const event = { toolName: 'bash', toolCallId: 'c1', input: {} };
  return {
    before: () => on.tool_call(event),
    after: (content, more) => on.tool_result({ ...event, content, ...more }),
  };
}

test('a note goes beside the result, and a picture stays', async () => {
  const hook = hookThat({ context: 'note' });
  const content = [text('a'), picture];
  assert.deepEqual(await (await opencode(hook)).after(content), [...content, text('note')]);
  const noted = await (await pi(hook)).after(content, { structuredContent: { a: 1 } });
  assert.deepEqual(noted, { content: [...content, text('note')], structuredContent: { a: 1 } });
});

test('new words take the place of the output, and a note follows them', async () => {
  const hook = hookThat({ output: 'cut', context: 'note' });
  const want = [text('cut'), text('note')];
  assert.deepEqual(await (await opencode(hook)).after([text('a')]), want);
  assert.deepEqual(await (await pi(hook)).after([text('a')]), { content: want });
});

test("Pi's own scripts read a tool's whole result", async () => {
  const app = await pi(hookThat({ output: 'cut' }));
  assert.equal(await app.after([text('a')], { parentToolCallId: 'p1' }), undefined);
});

test('a call goes on when the program cannot be run', async () => {
  const other = await opencode(broken);
  await other.before();
  assert.deepEqual(await other.after([text('a')]), [text('a')]);
  const app = await pi(broken);
  assert.equal(await app.before(), undefined);
  assert.equal(await app.after([text('a')]), undefined);
});

test('a plugin still stops a call', async () => {
  const hook = hookThat({ deny: 'no' });
  await assert.rejects((await opencode(hook)).before(), /no/);
  assert.deepEqual(await (await pi(hook)).before(), { block: true, reason: 'no' });
});
