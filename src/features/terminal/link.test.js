import assert from 'node:assert/strict'
import test from 'node:test'
import { parseOutput } from './client.js'
import { createLink, createTurns } from './link.js'

const bytes = (text) => new TextEncoder().encode(text)
const text = (parts) => new TextDecoder().decode(Uint8Array.from(parts))
const soon = (ms = 5) => new Promise((resolve) => setTimeout(resolve, ms))
const until = async (holds) => { for (let i = 0; i < 400 && !holds(); i += 1) await soon(); assert.ok(holds(), String(holds)) }
const lost = () => new TypeError('Failed to fetch')

/** A machine with one terminal that echoes, and can be told to misbehave. */
function machine({ wrote = '' } = {}) {
  const it = {
    all: [...bytes(wrote)], about: 0, size: { cols: 80, rows: 24 }, typed: '', next: new Map(), held: new Map(), start: 0, ended: null, down: false, loseAnswers: 0, asks: 0,
    write(more) { it.all.push(...bytes(more)) },
    head(from) {
      const known = from !== null && from !== undefined && from >= it.start && from <= it.all.length
      const at = known ? from : it.start
      return { head: { afresh: !known, from: at, next: it.all.length, about: it.about, title: 'sh', ...it.size, ended: it.ended }, bytes: Uint8Array.from(it.all.slice(at)) }
    },
    client: {
      async output(id, { from, about, waitMs }, signal) {
        it.asks += 1
        const end = Date.now() + Math.min(waitMs, 40)
        while (waitMs && Date.now() < end && !it.down && from === it.all.length && about === it.about) { await soon(2); signal.throwIfAborted() }
        await soon(1)
        if (it.down) throw lost()
        return it.head(from)
      },
      async input(id, { writer, number, from }, part) {
        await soon(1)
        if (it.down) throw lost()
        if (!it.next.has(writer)) it.next.set(writer, number)
        it.held.set(`${writer} ${number}`, text(part))
        while (it.held.has(`${writer} ${it.next.get(writer)}`)) {
          const now = `${writer} ${it.next.get(writer)}`
          it.typed += it.held.get(now)
          it.write(it.held.get(now))
          it.held.delete(now)
          it.next.set(writer, it.next.get(writer) + 1)
        }
        if (it.loseAnswers > 0) { it.loseAnswers -= 1; throw lost() }
        return it.head(from)
      },
      async resize(id, cols, rows) { it.size = { cols, rows }; it.about += 1; return it.about },
    },
  }
  return it
}
function screen() {
  const it = { shown: [], resets: 0, size: null, write: async (part) => { it.shown.push(...part) }, reset() { it.resets += 1; it.shown = [] }, resize(cols, rows) { it.size = { cols, rows } } }
  return it
}
async function linked(there, options, act) {
  const seen = screen()
  const link = createLink({ client: there.client, id: 't', screen: seen, ...options })
  try { await act(link, seen) } finally { link.stop() }
}

test('an answer is a line about the screen, and the bytes after it', () => {
  const { head, bytes: rest } = parseOutput(bytes('{"next":3}\na\nb'))
  assert.deepEqual([head.next, text(rest)], [3, 'a\nb'])
  assert.throws(() => parseOutput(bytes('{"next"')))
})

test('what is typed shows once, in order, whichever answer brings it', async () => {
  const there = machine()
  await linked(there, { opened: { cols: 80, rows: 24 } }, async (link, seen) => {
    for (const letter of 'echo hello') { assert.equal(link.type(bytes(letter)), true); await soon(1) }
    await until(() => text(seen.shown) === 'echo hello')
    assert.equal(there.typed, 'echo hello')
    assert.equal(seen.resets, 0)
  })
})

test('a lost answer does not type anything twice', async () => {
  const there = machine()
  await linked(there, { opened: { cols: 80, rows: 24 } }, async (link, seen) => {
    there.loseAnswers = 2
    link.type(bytes('ls\r'))
    await until(() => there.loseAnswers === 0)
    await soon(450)
    link.type(bytes('pwd\r'))
    await until(() => there.typed.endsWith('pwd\r'))
    assert.equal(there.typed, 'ls\rpwd\r')
    await until(() => text(seen.shown) === 'ls\rpwd\r')
  })
})

test('a terminal that was there before is drawn from its start, and answers nothing meanwhile', async () => {
  const there = machine({ wrote: 'before' })
  await linked(there, {}, async (link, seen) => {
    assert.equal(link.answers(), false)
    link.fit({ cols: 100, rows: 30 })
    link.claim()
    await until(() => text(seen.shown) === 'before')
    await until(() => there.size.cols === 100 && link.answers())
  })
})

test('output that is gone from the machine is skipped with an empty screen', async () => {
  const there = machine({ wrote: 'one' })
  await linked(there, {}, async (link, seen) => {
    await until(() => text(seen.shown) === 'one')
    there.write(' two three')
    there.start = 7
    await until(() => text(seen.shown) === ' three')
    assert.equal(seen.resets, 2)
  })
})

test('the screen in use sets the size, and another that takes over is followed', async () => {
  const there = machine()
  await linked(there, { opened: { cols: 80, rows: 24 } }, async (link, seen) => {
    link.fit({ cols: 90, rows: 20 })
    await until(() => there.size.cols === 90)
    await soon(60)
    assert.equal(link.get().mine, true)
    await there.client.resize('t', 40, 50)
    await until(() => !link.get().mine)
    assert.deepEqual(seen.size, { cols: 40, rows: 50 })
    link.fit({ cols: 91, rows: 20 })
    await soon(120)
    assert.equal(there.size.cols, 40, 'a screen nobody uses does not take it back')
    link.type(bytes('x'))
    await until(() => there.size.cols === 91)
  })
})

test('nothing is typed into a machine that is away, and it goes on when it is back', async () => {
  const there = machine()
  await linked(there, { opened: { cols: 80, rows: 24 } }, async (link, seen) => {
    link.type(bytes('a'))
    await until(() => text(seen.shown) === 'a')
    there.down = true
    await until(() => link.get().phase === 'away')
    assert.equal(link.type(bytes('rm -rf\r')), false)
    there.write('b')
    there.down = false
    link.poke()
    await until(() => link.get().phase === 'live' && text(seen.shown) === 'ab')
    assert.equal(there.typed, 'a')
    assert.equal(link.type(bytes('c')), true)
    await until(() => there.typed === 'ac')
  })
})

test('typing that goes into silence is called off, and the screen says so', async () => {
  const there = machine()
  const { input } = there.client
  let clock = 0
  await linked(there, { opened: { cols: 80, rows: 24 }, now: () => clock }, async (link) => {
    there.client.input = async () => { clock += 10_000; throw lost() }
    link.type(bytes('echo LOST\r'))
    await until(() => link.get().lost)
    there.client.input = input
    await until(() => link.get().phase === 'live')
    assert.equal(link.get().lost, true, 'it still says so once the machine is back')
    assert.equal(link.type(bytes('ls')), true)
    assert.equal(link.get().lost, false)
    await until(() => there.typed === 'ls')
  })
})

test('a closed terminal and its end are told', async () => {
  const there = machine()
  await linked(there, { opened: { cols: 80, rows: 24 } }, async (link) => {
    there.ended = 7
    there.about += 1
    await until(() => link.get().ended === 7)
    assert.equal(link.type(bytes('x')), false)
    const asks = there.asks
    await soon(100)
    assert.ok(there.asks <= asks + 1, 'nothing more is asked')
  })
  const gone = machine()
  gone.client.output = async () => { throw Object.assign(new Error('This terminal is closed.'), { status: 404, code: 'gone' }) }
  await linked(gone, {}, async (link) => { await until(() => link.get().phase === 'gone') })
})

test('long waits are counted', () => {
  const turns = createTurns(1)
  const mine = turns()
  assert.equal(turns(), null)
  mine()
  mine()
  assert.ok(turns())
  assert.equal(turns(), null)
})
