import assert from 'node:assert/strict'
import test from 'node:test'
import { createChatStreams } from './chat-streams.js'
import { DaemonApi } from './daemon.js'

const tick = (ms = 30) => new Promise((resolve) => setTimeout(resolve, ms))
const encoder = new TextEncoder()

/// A daemon whose streams stay open: what was asked for, and a way to speak.
function daemon({ old = false } = {}) {
  const asked = []
  const fetch = async (url, { signal }) => {
    const path = String(url).replace('http://daemon', '')
    if (old && path.startsWith('/chat-events')) return new Response('{}', { status: 404 })
    let wire
    const body = new ReadableStream({ start: (controller) => { wire = controller } })
    const request = {
      path,
      open: true,
      say: (text) => wire.enqueue(encoder.encode(text)),
      end: () => { request.open = false; wire.close() },
    }
    signal.addEventListener('abort', () => {
      request.open = false
      wire.error(Object.assign(new Error('aborted'), { name: 'AbortError' }))
    })
    asked.push(request)
    return new Response(body, { status: 200 })
  }
  return { asked, api: new DaemonApi('http://daemon', 'token', '', fetch) }
}

const frame = (id, seq) => `event: ${id}\nid: ${seq}\ndata: {"type":"note.added","seq":${seq}}\n\n`

function watch(streams, id, after = null) {
  const heard = { seqs: [], opened: 0, closed: [] }
  heard.stop = streams.events(id, {
    after,
    onEvent: (event) => heard.seqs.push(event.seq),
    onOpen: () => { heard.opened += 1 },
    onClose: (...ended) => heard.closed.push(ended),
  })
  return heard
}

test('four chats side by side hold one connection, each from its own place', async () => {
  const { asked, api } = daemon()
  const streams = createChatStreams(api)
  const [a, b] = [watch(streams, 'a', 4), watch(streams, 'b'), watch(streams, 'c'), watch(streams, 'd')]
  await tick()
  assert.deepEqual(asked.map((r) => r.path), ['/chat-events?watch=a:4,b,c,d'])
  asked[0].say(frame('b', 0) + ': keep-alive\n\n' + frame('a', 5) + frame('b', 1))
  await tick()
  assert.deepEqual([a.seqs, b.seqs, a.opened], [[5], [0, 1], 1])
  a.stop()
})

test('a chat that joins or leaves loses nothing for the others', async () => {
  const { asked, api } = daemon()
  const streams = createChatStreams(api)
  const a = watch(streams, 'a')
  await tick()
  asked[0].say(frame('a', 0) + frame('a', 1))
  await tick()
  const b = watch(streams, 'b', 7)
  await tick()
  assert.deepEqual(asked.map((r) => [r.path, r.open]), [
    ['/chat-events?watch=a', false],
    ['/chat-events?watch=a:1,b:7', true],
  ])
  b.stop()
  asked[1].say(frame('b', 8) + frame('a', 2))
  await tick()
  assert.deepEqual([a.seqs, b.seqs], [[0, 1, 2], []])
  assert.equal(asked.length, 2, 'the others keep their connection')
  a.stop()
  await tick()
  assert.equal(asked[1].open, false)
  assert.deepEqual([a.closed, b.closed], [[], []])
})

test('a dropped connection and a deleted chat are told apart', async () => {
  const { asked, api } = daemon()
  const streams = createChatStreams(api)
  const a = watch(streams, 'a')
  const b = watch(streams, 'b')
  await tick()
  asked[0].say(`event: b\ndata: {"type":"stream_gone"}\n\n${frame('a', 0)}`)
  await tick()
  assert.equal(b.closed[0][1].status, 404)
  assert.deepEqual([a.closed, b.seqs], [[], []])
  asked[0].end()
  await tick()
  assert.deepEqual(a.closed, [[0]])
  // It dials again from there.
  watch(streams, 'a', 0).stop()
})

test('a daemon that knows no shared stream gets one for each chat', async () => {
  const { asked, api } = daemon({ old: true })
  const streams = createChatStreams(api)
  const a = watch(streams, 'a', 2)
  const b = watch(streams, 'b')
  await tick()
  assert.deepEqual(asked.map((r) => r.path), ['/sessions/a/events?after=2', '/sessions/b/events'])
  asked[0].say(frame('a', 3))
  await tick()
  assert.deepEqual(a.seqs, [3])
  a.stop()
  b.stop()
  await tick()
  assert.deepEqual(asked.map((r) => r.open), [false, false])
})
