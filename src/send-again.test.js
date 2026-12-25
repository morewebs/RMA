import assert from 'node:assert/strict'
import test from 'node:test'
import { DaemonApi } from './api/daemon.js'
import { firstMessageDelivery } from './first-message.js'
import { noteUnanswered, sendOnce } from './send-again.js'

const lost = (requestId) => Object.assign(new Error('The daemon did not answer in time'), { status: 0, requestId })

test('a message that got no answer goes again the same way, under the same id', async () => {
  const sent = []
  const send = (fail) => async (way, id) => {
    sent.push([way, id])
    if (fail) throw fail
  }
  await assert.rejects(sendOnce('a', ['hello'], 'prompt', send(lost('one'))))
  // It did arrive: the chat works now, and a new message would be queued.
  await assert.rejects(sendOnce('a', ['hello'], 'queue', send(lost('one'))))
  await sendOnce('a', ['hello'], 'queue', send())
  await sendOnce('a', ['hello'], 'queue', send())
  assert.deepEqual(sent, [['prompt', null], ['prompt', 'one'], ['prompt', 'one'], ['queue', null]])
})

test('another text, another chat and a refusal each start a new message', async () => {
  const ids = []
  const send = async (_way, id) => { ids.push(id) }
  noteUnanswered('b', ['hello'], 'prompt', lost('one'))
  await sendOnce('c', ['hello'], 'prompt', send)
  await sendOnce('b', ['hello you'], 'prompt', send)
  noteUnanswered('b', ['hello'], 'prompt', lost('two'))
  noteUnanswered('b', ['hello'], 'prompt', new Error('No'))
  await sendOnce('b', ['hello'], 'prompt', send)
  assert.deepEqual(ids, [null, null, null])
})

test('every way to send a message keeps its id when nobody answers', async () => {
  const bodies = []
  const api = new DaemonApi('http://daemon', 'token', '', async (url, init) => {
    if (init.method === 'GET') return Response.json({ status: 'unknown' }, { status: 404 })
    bodies.push(JSON.parse(init.body))
    throw new TypeError('Failed to fetch')
  })
  api.sleep = async () => {}
  const ways = {
    prompt: (options) => api.prompt('s', 'hi', [], [], options),
    queue: (options) => api.queue('s', 'hi', [], [], options),
    steer: (options) => api.steer('s', 'hi', [], [], options),
  }
  for (const [name, send] of Object.entries(ways)) {
    bodies.length = 0
    const error = await send({}).then(() => null, (err) => err)
    assert.equal(error?.requestId, bodies[0].request_id, name)
    await assert.rejects(send({ requestId: error.requestId }))
    assert.equal(bodies[1].request_id, bodies[0].request_id, name)
  }
  let failure = null
  await assert.rejects(firstMessageDelivery(api, 's', 'hi', [], [], (err) => { failure = err }))
  assert.ok(failure.requestId)
})
