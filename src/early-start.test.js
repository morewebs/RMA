import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { ASK_AGAIN_MS, askNowAndThen, earlyChat, earlySource } from './early-start.js'
import { DaemonApi } from './api/daemon.js'

const chosen = {
  ready: true, here: true, pending: false, worktree: false, bot: null, plan: false,
  app: 'opencode', workspace: 'C:/work', model: 'a/b', fast: false, effort: null, permissionMode: 'manual',
  start: { source: undefined }, accountId: null, target: null, synced: false,
}

test('the App starts early only where the choice is settled and the App runs here', () => {
  assert.equal(earlyChat(chosen).harness, 'opencode')
  for (const change of [
    { ready: false }, { here: false }, { pending: true }, { worktree: true }, { bot: { id: 'b' } },
    { plan: true }, { app: undefined }, { start: null },
  ]) assert.equal(earlyChat({ ...chosen, ...change }), null, JSON.stringify(change))
})

test('the place a chat starts waits for the machine\'s connections, but not for an account\'s', () => {
  const start = () => ({ source: 'app' })
  assert.equal(earlySource({ accountId: null, connections: null, start }), null)
  assert.deepEqual(earlySource({ accountId: null, connections: [], start }), { source: 'app' })
  assert.deepEqual(earlySource({ accountId: 'acc', connections: null, start }), { source: undefined })
})

test('the early App is asked for in the very words of the chat that takes it', async () => {
  const sent = []
  const realFetch = globalThis.fetch
  globalThis.fetch = async (url, options) => {
    const { request_id: _, ...body } = JSON.parse(options.body)
    sent.push(body)
    return new Response(JSON.stringify({ id: 's1' }), { status: 200 })
  }
  try {
    const api = new DaemonApi('http://127.0.0.1:1', 't')
    const chat = earlyChat({ ...chosen, effort: 'high', fast: true, start: { source: 'app' }, accountId: 'acc', synced: true })
    await api.startEarly(JSON.parse(JSON.stringify(chat)))
    await api.createSession({ ...chat, botId: null, participantBotIds: null, worktree: false })
  } finally {
    globalThis.fetch = realFetch
  }
  assert.equal(sent.length, 2)
  assert.deepEqual(sent[0], sent[1])
})

test('the daemon is asked again only for another chat, or after a while', () => {
  let now = 0
  let asked = 0
  const ask = askNowAndThen(() => now)
  const one = () => { asked += 1 }
  ask('a', one)
  ask('a', one)
  assert.equal(asked, 1)
  ask('b', one)
  assert.equal(asked, 2)
  now = ASK_AGAIN_MS
  ask('b', one)
  assert.equal(asked, 3)
})

test('both composers start the App before Send', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  assert.match(read('./NewChat.jsx'), /useEarlyChat\(apiFor\(null\), earlyChat\(/)
  assert.match(read('./ChatView.jsx'), /setText\(e\.target\.value\)\s+wakeEarly\(\)/)
})
