import assert from 'node:assert/strict'
import test from 'node:test'
import { cueNames } from './cues.js'
import { RECIPES, cueSeconds, cueWav, renderCue } from './synth.js'

const RATE = 8000
const peak = (samples) => samples.reduce((max, v) => Math.max(max, Math.abs(v)), 0)

test('every cue has a voice of its own that starts and ends in silence', () => {
  assert.deepEqual(Object.keys(RECIPES).sort(), cueNames().sort())
  const heard = new Set()
  for (const name of cueNames()) {
    const samples = renderCue(name, RATE)
    assert.ok(samples.length > 0, name)
    assert.ok(peak(samples) > 0.2 && peak(samples) <= 0.9001, `${name} peak ${peak(samples)}`)
    assert.ok(samples.every(Number.isFinite), name)
    assert.equal(samples[0], 0, name)
    assert.ok(Math.abs(samples.at(-1)) < 0.02, name)
    heard.add(`${samples.length}:${samples.slice(0, 400).join()}`)
  }
  assert.equal(heard.size, cueNames().length)
})

test('cues are short, apart from the launch greeting', () => {
  for (const name of cueNames()) {
    const limit = name === 'companion-greeting' ? 4.6 : name === 'companion-dizzy' ? 1.2 : 0.4
    assert.ok(cueSeconds(name) <= limit, `${name} ${cueSeconds(name)}`)
  }
  for (const name of ['answered', 'dismissed']) assert.ok(cueSeconds(name) <= 0.04, name)
})

test('the request cues keep their intervals', () => {
  const pitches = (name) => RECIPES[name].map((n) => n.freq)
  assert.ok(Math.abs(pitches('approval')[1] / pitches('approval')[0] - 4 / 3) < 0.01, 'a rising fourth')
  assert.ok(Math.abs(pitches('question')[1] / pitches('question')[0] - 5 / 4) < 0.01, 'a rising third')
  assert.equal(pitches('finished').length, 3)
  assert.ok(Math.abs(pitches('failed')[0] / pitches('failed')[1] - 16 / 15) < 0.01, 'a falling minor second')
  assert.equal(pitches('limited')[0], pitches('limited')[1])
})

test('a cue exports as a mono 16-bit WAV', () => {
  const bytes = cueWav('approval', RATE)
  const view = new DataView(bytes.buffer)
  const tag = (at) => String.fromCharCode(...bytes.slice(at, at + 4))
  assert.equal(tag(0), 'RIFF')
  assert.equal(tag(8), 'WAVE')
  assert.equal(view.getUint16(22, true), 1)
  assert.equal(view.getUint32(24, true), RATE)
  assert.equal(view.getUint16(34, true), 16)
  assert.equal(view.getUint32(40, true), renderCue('approval', RATE).length * 2)
  assert.equal(bytes.length, 44 + view.getUint32(40, true))
  assert.equal(renderCue('nothing', RATE), null)
  assert.equal(cueWav('nothing', RATE), null)
})
