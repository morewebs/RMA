// The other end of this is the computer's daemon, whose own tests open what
// the page seals and seal what it opens.

import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { after, before, test } from 'node:test'
import { createServer } from 'vite'
import { base64url } from '../peer/identity.js'
import { loadWasm } from '../peer/wasm.js'

let vite, webAskShare, wasm
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null }, optimizeDeps: { noDiscovery: true } })
  ;({ webAskShare } = await vite.ssrLoadModule('/src/web/shared-chats.js'))
  wasm = await loadWasm(await readFile(new URL('../peer/openremote-webpeer.wasm', import.meta.url)))
})
after(() => vite?.close())

const share = () => ({ id: '7a4d1c02-1a57-4a0e-8d3e-6b7d2f4f9b11', key: base64url(wasm.pub(wasm.newPeer(new Uint8Array(32).fill(7)))) })

test('a question leaves the page sealed, under a key used once', async () => {
  const sent = []
  const send = async (_target, path, { method, body }) => {
    sent.push({ path, method, ...body })
    return new Response(JSON.stringify({ error: 'share_offline', message: 'Offline.' }), { status: 503 })
  }
  for (let i = 0; i < 2; i += 1) {
    await assert.rejects(webAskShare({}, 'team', share(), { q: 'read', secret: 'plain words' }, null, { wasm, send }),
      (error) => error.status === 503 && error.code === 'share_offline')
  }
  assert.equal(sent[0].method, 'POST')
  assert.equal(sent[0].path, '/teams/team/shares/7a4d1c02-1a57-4a0e-8d3e-6b7d2f4f9b11/read')
  assert.notEqual(sent[0].key, sent[1].key)
  assert.notEqual(sent[0].payload, sent[1].payload)
  assert.ok(!Buffer.from(sent[0].payload, 'base64url').includes('plain words'))
})

test('an act goes its own way, and is as sealed', async () => {
  const sent = []
  const send = async (_target, path, { body }) => {
    sent.push({ path, ...body })
    return new Response(JSON.stringify({ error: 'cannot_reply' }), { status: 403 })
  }
  await assert.rejects(webAskShare({}, 'team', share(), { do: 'send', text: 'plain words' }, null, { way: 'act', wasm, send }), (error) => error.code === 'cannot_reply')
  assert.match(sent[0].path, /\/act$/)
  assert.ok(!Buffer.from(sent[0].payload, 'base64url').includes('plain words'))
})

test('an answer that was not sealed for this question is refused', async () => {
  const send = async () => new Response(new TextEncoder().encode('{"title":"made up"}'))
  await assert.rejects(webAskShare({}, 'team', share(), { q: 'read' }, null, { wasm, send }), (error) => error.code === 'unreadable')
})
