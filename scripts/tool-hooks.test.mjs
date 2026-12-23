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

/// A hook that notes what it was told.
const echo = {
  command: process.execPath,
  args: [
    '-e',
    'let s = ""; process.stdin.on("data", (d) => (s += d)).on("end", () => console.log(JSON.stringify({ context: s })))',
  ],
  timeout: 10,
};

async function opencode(hook) {
  process.env.OPENREMOTE_TOOL_HOOK = JSON.stringify(hook);
  const plugin = await load('openremote-opencode/src/tool-hook.js');
  delete process.env.OPENREMOTE_TOOL_HOOK;
  const on = {};
  await plugin.setup({
    tool: { hook: async (name, run) => (on[name] = run) },
    mcp: { list: async () => ({ data: [{ name: 'my probe', status: { status: 'connected' } }] }) },
    session: {
      get: async ({ sessionID }) => ({ id: sessionID, ...(sessionID === 'child' && { parentID: 'main' }) }),
    },
  });
  const base = { tool: 'bash', id: 'c1', input: {}, sessionID: 'main', agent: 'build' };
  return {
    before: (more) => on['execute.before']({ ...base, ...more }),
    async after(content, more) {
      const event = { ...base, status: 'completed', result: { content }, ...more };
      await on['execute.after'](event);
      return event.result?.content ?? event.error;
    },
  };
}

async function pi(hook, servers = []) {
  delete globalThis[Symbol.for('rma.mcp.setup')];
  process.env.OPENREMOTE_PI_MCP = JSON.stringify({ servers, allowed: [], hook });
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

test("OpenCode's own scripts read a tool's whole result", async () => {
  const app = await opencode(hookThat({ output: 'cut', context: 'note' }));
  assert.deepEqual(await app.after([text('a')], { codemode: true }), [text('a')]);
  const error = { _tag: 'Tool.Error', message: 'it broke' };
  const failed = { codemode: true, status: 'error', result: undefined, error };
  assert.equal(await app.after([], failed), error);
});

test('plugins hear of a failed call in OpenCode, and a note ends its error', async () => {
  const failed = {
    status: 'error',
    result: undefined,
    error: { _tag: 'Tool.Error', message: 'File not found' },
  };
  const noted = await (await opencode(hookThat({ output: 'cut', context: 'note' }))).after([], failed);
  assert.deepEqual(noted, { _tag: 'Tool.Error', message: 'File not found\nnote' });
  const { message } = await (await opencode(echo)).after([], failed);
  const told = JSON.parse(message.slice(message.indexOf('\n')));
  assert.equal(told.hook_event_name, 'PostToolUseFailure');
  assert.equal(told.error, 'File not found');
});

test('OpenCode says which calls are MCP and which a subagent made', async () => {
  const app = await opencode(echo);
  const told = async (more) => JSON.parse((await app.after([], more))[0].text);
  const from = (namespace) => ({ info: { options: { namespace } } });
  assert.equal((await told({ tool: 'my_probe_rows', ...from('my_probe') })).mcp, true);
  assert.equal((await told({ tool: 'browser_open', ...from('browser') })).mcp, false);
  const main = await told({});
  assert.deepEqual([main.mcp, main.agent_id], [false, undefined]);
  const child = await told({ sessionID: 'child', agent: 'general' });
  assert.deepEqual([child.agent_id, child.agent_type], ['child', 'general']);
});

test('plugins hear of a server in Pi by the name the user gave it', async () => {
  const app = await pi(echo, [{ id: 'my-server' }, { id: 'openremote' }]);
  const heard = async (toolName) => JSON.parse((await app.after([], { toolName })).content[0].text).tool_name;
  assert.equal(await heard('mcp__rma_my_server__rows'), 'mcp__my_server__rows');
  assert.equal(await heard('mcp__openremote__rma_tool_schema'), 'mcp__openremote__rma_tool_schema');
  // One the user added in Pi itself.
  assert.equal(await heard('mcp__rma_other__rows'), 'mcp__rma_other__rows');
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
