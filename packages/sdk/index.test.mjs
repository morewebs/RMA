import test from 'node:test';
import assert from 'node:assert/strict';

import { OpenRemoteClient, OpenRemoteError, parseSseStream } from './index.mjs';

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

test('health and openapi omit bearer token while authed calls send it and keep token private', async () => {
  const seen = [];
  const client = new OpenRemoteClient({
    baseUrl: 'http://127.0.0.1:4096/',
    token: 'super-secret-token',
    fetch: async (url, init) => {
      seen.push({ url, method: init.method, headers: init.headers, body: init.body });
      if (url.endsWith('/healthz')) return jsonResponse({ ok: true });
      if (url.endsWith('/openapi.json')) return jsonResponse({ openapi: '3.1.0' });
      return jsonResponse([]);
    },
  });

  // Private field `#token` must not leak through JSON serialization or keys.
  assert.equal(JSON.stringify(client).includes('super-secret-token'), false);
  assert.equal(Object.keys(client).includes('token'), false);

  assert.deepEqual(await client.health(), { ok: true });
  assert.equal(seen[0].url, 'http://127.0.0.1:4096/healthz');
  assert.equal(seen[0].headers.Authorization, undefined);

  assert.deepEqual(await client.openapi(), { openapi: '3.1.0' });
  assert.equal(seen[1].headers.Authorization, undefined);

  await client.chats.list();
  assert.equal(seen[2].url, 'http://127.0.0.1:4096/sessions');
  assert.equal(seen[2].headers.Authorization, 'Bearer super-secret-token');
});

test('chat, machine, and bot methods hit real daemon paths with auto request_id and URL encoding', async () => {
  const calls = [];
  const client = new OpenRemoteClient({
    baseUrl: 'http://127.0.0.1:5000',
    token: 'tok-1',
    fetch: async (url, init) => {
      calls.push({
        url,
        method: init.method,
        body: init.body ? JSON.parse(init.body) : null,
      });
      return jsonResponse({ ok: true });
    },
  });

  await client.chats.create({ app: 'claude', workspace: '/repo', fast: true });
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions');
  assert.equal(calls.at(-1).body.harness, 'claude');
  assert.equal(calls.at(-1).body.fast, true);
  assert.ok(typeof calls.at(-1).body.request_id === 'string' && calls.at(-1).body.request_id.length > 0);

  await client.chats.get('s/1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s%2F1');

  await client.chats.send('s1', 'hello');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/prompts');
  assert.equal(calls.at(-1).body.text, 'hello');

  await client.chats.stop('s1');
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/sessions/s1/stop');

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

  await client.machines.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/machines');

  await client.bots.list();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/bots');

  await client.bots.templates();
  assert.equal(calls.at(-1).url, 'http://127.0.0.1:5000/bots/templates');
});

test('non-2xx responses throw structured OpenRemoteError', async () => {
  const client = new OpenRemoteClient({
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
  const client = new OpenRemoteClient({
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
