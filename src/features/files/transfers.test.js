import assert from 'node:assert/strict'
import test from 'node:test'
import { PART } from './client.js'
import { createTransfers, fromHere, fromMachine, intoHands, intoMachine, transferId } from './transfers.js'
import { crc32, zipOf } from './zip.js'

const refusal = (status, code) => Object.assign(new Error(code), { status, code })
const away = () => new TypeError('Failed to fetch')
const file = (size, lastModified = 7) => Object.assign(new Blob([new Uint8Array(size).fill(1)]), { lastModified })

/** A machine that keeps what it is sent, and can be made to fail. */
function machine({ fail = () => null } = {}) {
  const parts = new Map()
  const whole = new Map()
  const folders = []
  const sent = []
  return {
    parts, whole, folders, sent,
    create: async (folder, name) => { const path = `${folder}/${name}`; if (folders.includes(path)) throw refusal(409, 'exists'); folders.push(path) },
    received: async (path, id) => parts.get(path + id) ?? 0,
    about: async (path) => { if (!whole.has(path)) throw refusal(404, 'missing'); return { size: whole.get(path) } },
    giveUp: async (path, id) => { parts.delete(path + id) },
    async send(path, id, from, total, replace, bytes) {
      const before = fail({ path, from, when: 'before' })
      if (before) throw before
      if (whole.has(path) && !replace) throw refusal(409, 'exists')
      if ((parts.get(path + id) ?? 0) !== from) throw refusal(409, 'changed')
      parts.set(path + id, from + bytes.length)
      sent.push([path, from, bytes.length])
      const done = from + bytes.length === total
      if (done) { whole.set(path, total); parts.delete(path + id) }
      const after = fail({ path, from, when: 'after' })
      if (after) throw after
      return done
    },
  }
}

const run = (from, to) => {
  const transfers = createTransfers({ wait: async (_ms, signal) => signal.throwIfAborted() })
  let last
  const { id, ended } = transfers.start({ title: 'It' }, { from, to, onEnd: (job) => { last = job } })
  return { transfers, id, ended: ended.then(() => last) }
}

test('files and folders arrive, large ones in parts', async () => {
  const there = machine()
  const job = await run(fromHere([{ names: ['in'] }, { names: ['in', 'big'], file: file(PART * 2 + 5) }, { names: ['empty'], file: file(0) }]), intoMachine(there, 'm', '/srv')).ended
  assert.equal(job.state, 'done')
  assert.equal(job.bytes, PART * 2 + 5)
  assert.deepEqual(there.folders, ['/srv/in'])
  assert.deepEqual(Object.fromEntries(there.whole), { '/srv/in/big': PART * 2 + 5, '/srv/empty': 0 })
  assert.deepEqual(there.sent.filter(([path]) => path.endsWith('big')).map(([, from]) => from), [0, PART, PART * 2])
})

test('a part that was lost on the way is sent again, and no other', async () => {
  let lost = 0
  const there = machine({ fail: ({ from, when }) => (from === PART && when === 'before' && (lost += 1) < 3 ? away() : null) })
  const job = await run(fromHere([{ names: ['big'], file: file(PART * 3) }]), intoMachine(there, 'm', '/srv')).ended
  assert.equal(job.state, 'done')
  assert.equal(job.bytes, PART * 3)
  assert.deepEqual(there.sent.map(([, from]) => from), [0, PART, PART * 2])
})

test('a part that arrived while its answer was lost is not sent twice', async () => {
  let once = false
  const there = machine({ fail: ({ from, when }) => { if (from !== PART || when !== 'after' || once) return null; once = true; return away() } })
  const job = await run(fromHere([{ names: ['big'], file: file(PART * 3) }]), intoMachine(there, 'm', '/srv')).ended
  assert.equal(job.state, 'done')
  assert.deepEqual(there.sent.map(([, from]) => from), [0, PART, PART * 2])
})

test('the last part arriving with its answer lost still counts as arrived', async () => {
  let once = false
  const there = machine({ fail: ({ when }) => { if (when !== 'after' || once) return null; once = true; return away() } })
  const job = await run(fromHere([{ names: ['a'], file: file(9) }]), intoMachine(there, 'm', '/srv')).ended
  assert.equal(job.state, 'done')
  assert.equal(there.whole.get('/srv/a'), 9)
})

test('one file that is refused does not stop the others, and can be tried again', async () => {
  let refuse = true
  const there = machine({ fail: ({ path }) => (refuse && path.endsWith('bad') ? refusal(400, 'refused') : null) })
  const { transfers, id, ended } = run(fromHere([{ names: ['bad'], file: file(3) }, { names: ['good'], file: file(4) }]), intoMachine(there, 'm', '/srv'))
  const job = await ended
  assert.equal(job.state, 'failed')
  assert.deepEqual(job.problems, [{ name: 'bad', message: 'refused' }])
  assert.deepEqual([...there.whole.keys()], ['/srv/good'])
  refuse = false
  await transfers.retry(id)
  assert.equal(there.whole.get('/srv/bad'), 3)
  assert.deepEqual(transfers.get(), [])
})

test('stopping while a machine is away ends it at once', async () => {
  const transfers = createTransfers({ wait: (_ms, signal) => new Promise((_resolve, reject) => { signal.addEventListener('abort', () => reject(signal.reason), { once: true }) }) })
  const there = machine({ fail: () => away() })
  let ended = 'not yet'
  const { id, ended: end } = transfers.start({ title: 'It' }, { from: fromHere([{ names: ['a'], file: file(3) }]), to: intoMachine(there, 'm', '/srv'), onEnd: (job) => { ended = job } })
  await new Promise((resolve) => setTimeout(resolve, 5))
  assert.equal(transfers.get()[0].state, 'waiting')
  transfers.stop(id)
  await end
  assert.equal(ended, null)
  assert.deepEqual(transfers.get(), [])
})

test('a folder of a machine is walked, but not through a link to another folder', async () => {
  const listings = {
    '/a/in': [{ name: 'x', folder: false, size: 1, modified_ms: 2 }, { name: 'round', folder: true, link: true, size: 0, modified_ms: 0 }, { name: 'deep', folder: true, size: 0, modified_ms: 0 }],
    '/a/in/deep': [],
  }
  const seen = []
  for await (const item of fromMachine({ list: async (path) => ({ entries: listings[path], more: false }) }, '/a', [{ name: 'in', folder: true }])(null, (ask) => ask())) seen.push(item.names.join('/'))
  assert.deepEqual(seen, ['in', 'in/x', 'in/deep'])
})

test('one file is handed over as it is, several as one zip, and too much not at all', async () => {
  const given = []
  const save = async (name, blob) => { given.push([name, blob.size]) }
  await run(fromHere([{ names: ['a.txt'], file: file(3) }]), intoHands(save, { limit: 100, tooLarge: 'Too large' })).ended
  await run(fromHere([{ names: ['in'] }, { names: ['in', 'a'], file: file(3) }]), intoHands(save, { limit: 100, tooLarge: 'Too large' })).ended
  assert.deepEqual(given.map(([name]) => name), ['a.txt', 'in.zip'])
  const job = await run(fromHere([{ names: ['a'], file: file(101) }]), intoHands(save, { limit: 100, tooLarge: 'Too large' })).ended
  assert.equal(job.state, 'failed')
  assert.equal(job.problems[0].message, 'Too large')
  assert.equal(given.length, 2)
})

test('an upload is known by where it goes and what it is', () => {
  assert.equal(transferId('m', '/a', 1, 2), transferId('m', '/a', 1, 2))
  assert.notEqual(transferId('m', '/a', 1, 2), transferId('m', '/a', 1, 3))
  assert.match(transferId('m', '/a', 1, 2), /^[0-9a-f]{32}$/)
})

test('a zip says where each file is and what it adds up to', async () => {
  assert.equal(crc32([new TextEncoder().encode('1234'), new TextEncoder().encode('56789')]), 0xcbf43926)
  const bytes = new DataView(await zipOf([{ names: ['é', 'a'], parts: [new Uint8Array([1, 2, 3])] }, { names: ['b'], folder: true }]).arrayBuffer())
  const end = bytes.byteLength - 22
  assert.equal(bytes.getUint32(0, true), 0x04034b50)
  assert.equal(bytes.getUint32(end, true), 0x06054b50)
  assert.equal(bytes.getUint16(end + 10, true), 2)
  assert.equal(bytes.getUint32(bytes.getUint32(end + 16, true), true), 0x02014b50)
})
