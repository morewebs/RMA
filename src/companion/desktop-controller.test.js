import assert from 'node:assert/strict'
import test from 'node:test'
import { dedupe, DesktopController } from './desktop-controller.js'

const settle = () => new Promise((resolve) => setImmediate(resolve))

function world({ alert = false, spot = true } = {}) {
  const log = []
  const timers = []
  const flights = []
  const w = { alert, away: false, log, timers, flights }
  const fly = (kind, result) => {
    log.push(kind)
    return new Promise((resolve) => flights.push(() => resolve(result)))
  }
  w.land = async () => { flights.shift()(); await settle() }
  w.tick = async (ms) => {
    for (const due of timers.splice(0).filter((t) => (t.ms <= ms ? true : (timers.push(t), false)))) due.fn()
    await settle()
  }
  w.controller = new DesktopController({
    flyOut: (anywhere) => fly(anywhere ? 'out-anywhere' : 'out', spot),
    flyHome: (forget) => fly(forget ? 'home-forget' : 'home-keep', true),
    setAway: (away) => { w.away = away },
    emote: (name, seconds) => log.push(seconds ? `${name}:${seconds}` : name),
    cue: (name) => log.push(`cue:${name}`),
    alertActive: () => w.alert,
    reveal: () => log.push('reveal'),
    later: (fn, ms) => timers.push({ fn, ms }),
  })
  return w
}

async function out(w) {
  w.controller.enabled = true
  w.controller.launch()
  await w.land()
}

test('launch flies out only if it lives there; a gone display keeps it home', async () => {
  const w = world()
  await w.controller.launch()
  assert.equal(w.controller.phase, 'home')
  await out(w)
  assert.equal(w.controller.phase, 'onDesktop')
  assert.equal(w.away, true)
  const gone = world({ spot: false })
  await out(gone)
  assert.deepEqual([gone.controller.phase, gone.controller.enabled, gone.away], ['home', false, false])
})

test('a launch during an alert waits at the island, then goes out after 600 ms', async () => {
  const w = world({ alert: true })
  w.controller.alertWas = true
  w.controller.enabled = true
  await w.controller.launch()
  assert.equal(w.controller.phase, 'homeForAlert')
  w.alert = false
  w.controller.updateAlert(false)
  await w.tick(599)
  assert.deepEqual(w.log, [])
  await w.tick(600)
  assert.deepEqual(w.log, ['out'])
})

test('an alert sends it home after 450 ms and keeps the spot', async () => {
  const w = world()
  await out(w)
  w.alert = true
  w.controller.updateAlert(true)
  assert.equal(w.controller.phase, 'retracting')
  await w.tick(450)
  await w.land()
  assert.equal(w.controller.phase, 'homeForAlert')
  assert.deepEqual(w.log, ['out', 'surprised', 'home-keep', 'reveal'])
  assert.equal(w.controller.enabled, true)
})

test('answered during the wait it stays; during the flight it flies back', async () => {
  const stays = world()
  await out(stays)
  stays.controller.updateAlert(true)
  stays.controller.updateAlert(false)
  await stays.tick(450)
  assert.equal(stays.controller.phase, 'onDesktop')
  assert.equal(stays.log.includes('home-keep'), false)

  const back = world()
  await out(back)
  back.alert = true
  back.controller.updateAlert(true)
  await back.tick(450)
  back.alert = false
  back.controller.updateAlert(false)
  await back.land()
  assert.equal(back.controller.phase, 'flyingOut')
})

test('a double click during the retract wins', async () => {
  const w = world()
  await out(w)
  w.controller.updateAlert(true)
  w.controller.flyHome()
  await w.land()
  await w.tick(450)
  assert.deepEqual([w.controller.phase, w.controller.enabled], ['home', false])
  assert.deepEqual(w.log.slice(-2), ['home-forget', 'cue:peek'])
})

test('an alert raised during the flight out turns it back on landing', async () => {
  const w = world()
  w.controller.enabled = true
  w.controller.launch()
  w.alert = true
  await w.land()
  assert.equal(w.controller.phase, 'retracting')
})

test('installed, finished and the shortcut in flight', async () => {
  const w = world()
  w.controller.installed()
  assert.deepEqual(w.log, ['happy:0.6', 'cue:pop'])
  for (const state of ['running', 'finished', 'finished']) w.controller.updateState(state)
  assert.equal(w.log.filter((l) => l === 'happy:1.2').length, 1)
  const flying = world()
  flying.controller.toggle()
  await flying.controller.toggle()
  assert.deepEqual(flying.log, ['out-anywhere'])
})

test('a snapshot is sent only when it changes, or when asked again', () => {
  const sent = []
  const send = dedupe((s) => sent.push(s))
  send({ state: 'idle' })
  send({ state: 'idle' })
  send({ state: 'idle' }, true)
  send({ state: 'running' })
  assert.equal(sent.length, 3)
})
