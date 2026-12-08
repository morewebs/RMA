import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import {
  OpenRemoteClient,
  OpenRemoteError,
  RmaClient,
  RmaError,
  discoverDaemon,
  parseSseStream,
} from './index.mjs';

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

test('health omits bearer token while openapi and authed calls send it and keep token private', async () => {
  const seen = [];
  const client = new RmaClient({
    baseUrl: 'http://127.0.0.1:4096/',
    token: 'super-secret-token',
    fetch: async (url, init) => {
      seen.push({ url, method: init.method, headers: init.headers, body: init.body });
      if (url.endsWith('/healthz')) return jsonResponse({ ok: true });
      if (url.endsWith('/openapi.json')) return jsonResponse({ openapi: '3.1.0' });
      return jsonResponse([]);
    },
  });

  assert.equal(RmaClient, OpenRemoteClient);
  assert.equal(RmaError, OpenRemoteError);

  // Private field `#token` must not leak through JSON serialization or keys.
  assert.equal(JSON.stringify(client).includes('super-secret-token'), false);
  assert.equal(Object.keys(client).includes('token'), false);

  assert.deepEqual(await client.health(), { ok: true });
  assert.equal(seen[0].url, 'http://127.0.0.1:4096/healthz');
  assert.equal(seen[0].headers.Authorization, undefined);

  assert.deepEqual(await client.openapi(), { openapi: '3.1.0' });
  assert.equal(seen[1].headers.Authorization, 'Bearer super-secret-token');

  await client.chats.list();
  assert.equal(seen[2].url, 'http://127.0.0.1:4096/sessions');
  assert.equal(seen[2].headers.Authorization, 'Bearer super-secret-token');
});

test('discoverDaemon reads mcp-port and token from dataDir and respects env overrides', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'rma-sdk-discover-'));
  try {
    await writeFile(join(dir, 'mcp-port'), '43210\n', 'utf8');
    await writeFile(join(dir, 'token'), 'disk-secret-token\n', 'utf8');

    const fromDisk = await discoverDaemon({ dataDir: dir, env: {} });
    assert.deepEqual(fromDisk, {
      baseUrl: 'http://127.0.0.1:43210',
      token: 'disk-secret-token',
      dataDir: dir,
    });

    const fromEnv = await discoverDaemon({
      env: { RMA_API_URL: 'http://127.0.0.1:9999/', RMA_TOKEN: 'env-tok' },
      dataDir: dir,
    });
    assert.equal(fromEnv.baseUrl, 'http://127.0.0.1:9999');
    assert.equal(fromEnv.token, 'env-tok');

    const connected = await RmaClient.connect({
      dataDir: dir,
      env: {},
      fetch: async (url, init) => {
        assert.equal(url, 'http://127.0.0.1:43210/capabilities');
        assert.equal(init.headers.Authorization, 'Bearer disk-secret-token');
        return jsonResponse({ daemon: '0.4.0', harnesses: [] });
      },
    });
    const caps = await connected.capabilities();
    assert.equal(caps.daemon, '0.4.0');
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('chat, harness, plugin, marketplace, mcp, automation, project, skill, bot, and pairing methods hit real routes', async () => {
  const calls = [];
  const client = new RmaClient({
    baseUrl: 'http://127.0.0.1:5000',
    token: 'tok-1',
    fetch: async (url, init) => {
      calls.push({
        url,
        method: init.method,
        headers: init.headers,
        body: init.body ? JSON.parse(init.body) : null,
      });
      return jsonResponse({ ok: true });
    },
  });

  await client.chats.create({ app: 'claude', workspace: '/repo', fast: true, botId: 'triage' });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions');
  assert.equal(calls.at(-1).body.harness, 'claude');
  assert.equal(calls.at(-1).body.fast, true);
  assert.equal(calls.at(-1).body.bot_id, 'triage');
  assert.ok(typeof calls.at(-1).body.request_id === 'string' && calls.at(-1).body.request_id.length > 0);

  await client.acp.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/acp/harnesses');

  await client.acp.save([{ id: 'echo-acp', label: 'Echo', command: 'echo-acp' }]);
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/acp/harnesses');
  assert.equal(calls.at(-1).method, 'PUT');

  await client.chats.get('s/1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s%2F1');

  await client.chats.send('s1', 'hello');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/prompts');
  assert.equal(calls.at(-1).body.text, 'hello');

  await client.chats.queue('s1', 'next');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/queue');

  await client.chats.steer('s1', 'focus');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/steer');

  await client.chats.interrupt('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/interrupt');

  await client.chats.stop('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/stop');

  await client.chats.resume('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/resume');

  await client.chats.setSettings('s1', { model: 'sonnet' });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/settings');
  assert.equal(calls.at(-1).body.model, 'sonnet');

  await client.chats.rename('s1', 'Refactor');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/title');
  assert.equal(calls.at(-1).body.title, 'Refactor');

  await client.chats.fork('s1', { beforeMessageId: 'm-4' });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/fork');
  assert.equal(calls.at(-1).body.before_message_id, 'm-4');
  assert.equal(calls.at(-1).body.exclusive, true);

  await client.chats.snapshots('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/snapshots');

  await client.chats.revert('s1', 'turn-2', { mode: 'files_and_rewind', force: true });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/turns/turn-2/revert');
  assert.equal(calls.at(-1).body.mode, 'files_and_rewind');
  assert.equal(calls.at(-1).body.force, true);

  await client.chats.wake('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/wake');

  await client.chats.recovery('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/recovery');

  await client.chats.decisions('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/decisions');

  await client.chats.answerDecision('d1', 'allow');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/decisions/d1/answer');
  assert.equal(calls.at(-1).body.choice, 'allow');

  await client.harnesses.models('claude');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/harnesses/claude/models');

  await client.harnesses.refreshCatalog('freebuff');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/harnesses/freebuff/catalog/refresh');

  await client.plugins.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/plugins');

  await client.plugins.request('wt@openremote', 'state', { repo: '/tmp' });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/plugins/wt%40openremote/request');
  assert.equal(calls.at(-1).body.name, 'state');

  await client.marketplaces.catalog();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/marketplaces/catalog');

  await client.mcpServers.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/mcp-servers');

  await client.automations.triggerWebhook('hook-1', 'wh-key', { event: 'push' });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/hooks/hook-1?key=wh-key');
  assert.equal(calls.at(-1).headers.Authorization, undefined);
  assert.equal(calls.at(-1).headers['X-OpenRemote-Webhook-Key'], 'wh-key');

  await client.projects.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/projects');

  await client.skills.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/skills');

  await client.modelEndpoints.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/model-endpoints');

  await client.machines.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/machines');

  await client.bots.list({ include: 'full' });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/bots?include=full');

  await client.bots.templates();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/bots/templates');

  await client.bots.setSoul('triage', '# Soul');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/bots/triage/soul');
  assert.equal(calls.at(-1).method, 'PUT');

  await client.pairing.phones();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/pairing/phones');

  await client.receipts.get('req-9');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/receipts/req-9');

  await client.request('GET', 'notices');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/notices');
});

test('non-2xx responses throw structured OpenRemoteError / RmaError', async () => {
  const client = new RmaClient({
    baseUrl: 'http://127.0.0.1:5000',
    token: 'tok-1',
    fetch: async () =>
      jsonResponse(
        { error: 'working tree modified', code: 'dirty_since_turn', modified_paths: ['a.rs'] },
        409,
      ),
  });

  await assert.rejects(
    () => client.chats.revert('s1', 't1'),
    (err) => {
      assert.ok(err instanceof OpenRemoteError);
      assert.ok(err instanceof RmaError);
      assert.equal(err.status, 409);
      assert.equal(err.code, 'dirty_since_turn');
      assert.deepEqual(err.body.modified_paths, ['a.rs']);
      return true;
    },
  );
});

test('stream() and parseSseStream handle chunk splits, UTF-8 boundaries, CRLF, comments, and abort', async () => {
  const encoder = new TextEncoder();
  const payload = encoder.encode(
    ': keep-alive\r\n\r\nid: 1\r\nevent: delta\r\ndata: {"seq":1,"text":"hi \u2713"}\r\n\r\nid: 2\ndata: line1\ndata: line2\n\n',
  );
  // Split mid-UTF-8 sequence (the checkmark U+2713 is 3 bytes) to verify streaming TextDecoder.
  const chunks = [];
  for (let i = 0; i < payload.length; i += 5) {
    chunks.push(payload.slice(i, i + 5));
  }

  let requestedUrl = null;
  let requestedHeaders = null;
  const client = new RmaClient({
    baseUrl: 'http://127.0.0.1:5000',
    token: 'tok-sse',
    fetch: async (url, init) => {
      requestedUrl = url;
      requestedHeaders = init.headers;
      const body = new ReadableStream({
        start(controller) {
          for (const chunk of chunks) controller.enqueue(chunk);
          controller.close();
        },
      });
      return new Response(body, {
        status: 200,
        headers: { 'Content-Type': 'text/event-stream' },
      });
    },
  });

  const events = [];
  for await (const ev of client.chats.stream('chat-7', { after: 0 })) {
    events.push(ev);
  }
  assert.equal(requestedUrl, 'http://127.0.0.1:5000/sessions/chat-7/events?after=0');
  assert.equal(requestedHeaders.Authorization, 'Bearer tok-sse');
  assert.equal(requestedHeaders.Accept, 'text/event-stream');
  assert.equal(events.length, 2);
  assert.equal(events[0].id, '1');
  assert.equal(events[0].event, 'delta');
  assert.deepEqual(events[0].data, { seq: 1, text: 'hi \u2713' });
  assert.equal(events[1].id, '2');
  assert.equal(events[1].rawData, 'line1\nline2');
  assert.equal(events[1].data, null);

  // AbortSignal terminates iteration promptly.
  const ac = new AbortController();
  ac.abort();
  const aborted = [];
  for await (const ev of parseSseStream(
    new ReadableStream({
      start(controller) {
        controller.enqueue(encoder.encode('data: {"seq":9}\n\n'));
      },
    }),
    { signal: ac.signal },
  )) {
    aborted.push(ev);
  }
  assert.equal(aborted.length, 0);
});
