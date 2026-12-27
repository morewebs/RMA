// The extension RMA hands to Pi, run as Pi runs it: which tools the model is
// shown from the start, and that each one still asks before it runs.

import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { test } from 'node:test';

const EXTENSION = new URL('../daemon/crates/openremote-pi/src/mcp-extension.js', import.meta.url);

/// The version Pi's own package gives, or none for a package that is not there.
let version;
registerHooks({
  resolve(name, context, next) {
    if (name !== '@earendil-works/pi-coding-agent') return next(name, context);
    if (version === undefined) throw new Error('no such package');
    const source = `export const VERSION = ${JSON.stringify(version)};`;
    return { url: `data:text/javascript,${encodeURIComponent(source)}`, shortCircuit: true };
  },
});

let loads = 0;
async function start(pi, { servers, allowed = [], tools = [] }) {
  version = pi;
  delete globalThis[Symbol.for('rma.mcp.setup')];
  process.env.OPENREMOTE_PI_MCP = JSON.stringify({ servers, allowed });
  const { default: extension } = await import(`${EXTENSION}?${loads++}`);
  const registered = {};
  const on = {};
  await extension({
    registerMcpServer: (name, config) => (registered[name] = config),
    getAllTools: () => tools,
    getCommands: () => [],
    on: (name, run) => (on[name] = run),
  });
  return { registered, on };
}

const own = { id: 'openremote', command: 'rma', args: ['mcp-chat'] };
const theirs = { id: 'my-server', command: 'npx', args: ['server'] };

test('Pi 1.0.0 and later shows the entry tools and loads the rest on demand', async () => {
  for (const pi of ['1.0.0', '1.4.0', '2.0.0-beta.1', '10.1.0']) {
    const { registered } = await start(pi, { servers: [own, theirs] });
    const { openremote, 'rma-my-server': other } = registered;
    assert.equal(openremote.exposure, 'deferred', pi);
    assert.deepEqual(openremote.toolExposure, {
      read_chat: 'direct',
      show: 'direct',
      browser_tabs: 'direct',
      browser_tab_open: 'direct',
      agents_query: 'direct',
      agents_act: 'direct',
      agents_report: 'direct',
      rma_tool_schema: 'direct',
      ask_person: 'direct',
      message_bot: 'direct',
      bot_memory_append: 'direct',
      bot_memory_read: 'direct',
    });
    // Pi cuts a longer line short.
    assert.ok(openremote.description.length <= 250);
    assert.equal(openremote.env.OPENREMOTE_MCP_ON_DEMAND, '1');
    assert.equal(openremote.timeout, 670);
    assert.deepEqual(other, { command: 'npx', args: ['server'], exposure: 'deferred' });
  }
});

test('an older Pi, or one that does not say, is shown every tool as before', async () => {
  for (const pi of ['0.99.0', '0.99.2', '', undefined]) {
    const { registered } = await start(pi, { servers: [own, theirs] });
    assert.deepEqual(registered, {
      openremote: { command: 'rma', args: ['mcp-chat'], exposure: 'direct', timeout: 670 },
      'rma-my-server': { command: 'npx', args: ['server'], exposure: 'direct' },
    });
  }
});

test('with tool search turned off, every tool is shown', async () => {
  const servers = [own, theirs];
  const opened = async (tools) => {
    const { registered, on } = await start('1.4.0', { servers, tools });
    on.session_start({}, { ui: { setStatus() {} } });
    return Object.values(registered).map((config) => config.exposure);
  };
  assert.deepEqual(await opened([{ name: 'tool_search' }]), ['deferred', 'deferred']);
  assert.deepEqual(await opened([{ name: 'read' }]), ['direct', 'direct']);
});

test('a tool loaded on demand still asks, also from a script', async () => {
  const tool = (name, namespace, more) => ({
    name,
    exposure: 'deferred',
    namespace: { name: namespace },
    ...more,
  });
  const { on } = await start('1.4.0', {
    servers: [own, theirs],
    allowed: ['mcp__openremote__browser_snapshot'],
    tools: [
      tool('mcp__openremote__browser_click', 'mcp__openremote'),
      tool('mcp__openremote__browser_snapshot', 'mcp__openremote'),
      tool('mcp__rma_my_server__drop', 'mcp__rma_my_server'),
      tool('mcp__rma_my_server__rows', 'mcp__rma_my_server', { annotations: { readOnlyHint: true } }),
      { name: 'tool_search' },
    ],
  });
  const asked = [];
  const call = (toolName, more) =>
    on.tool_call(
      { toolName, input: { a: 1 }, ...more },
      { hasUI: true, ui: { confirm: async (title) => (asked.push(title), false) } },
    );
  const refused = { block: true, reason: 'The user did not allow this tool call.' };
  assert.deepEqual(await call('mcp__openremote__browser_click'), refused);
  assert.deepEqual(await call('mcp__rma_my_server__drop', { parentToolCallId: 'p1' }), refused);
  assert.deepEqual(asked, [
    'Allow mcp__openremote__browser_click?\n{"a":1}',
    'Allow mcp__rma_my_server__drop?\n{"a":1}',
  ]);
  for (const quiet of ['mcp__openremote__browser_snapshot', 'mcp__rma_my_server__rows', 'tool_search']) {
    assert.equal(await call(quiet), undefined, quiet);
  }
  assert.equal(asked.length, 2);
});
