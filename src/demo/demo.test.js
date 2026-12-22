import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync, readdirSync } from 'node:fs'
import { ANSWER_MS, BETWEEN_MS, DEFAULT_REPORTER, playSample } from './script.js'
import { sampleChats } from './store.js'

function run(options = {}) {
  const due = []
  const seen = []
  let id = 0
  const player = playSample({
    onState: (state) => seen.push(state),
    setTimer: (fn, ms) => { id += 1; due.push({ id, fn, ms }); return id },
    clearTimer: (cleared) => { const at = due.findIndex((each) => each.id === cleared); if (at >= 0) due.splice(at, 1) },
    ...options,
  })
  const waits = []
  const next = () => {
    const each = due.shift()
    waits.push(each.ms)
    each.fn()
  }
  return { player, seen, due, waits, next, now: () => seen.at(-1) }
}

test('the story keeps its order and its timings, then starts again', () => {
  const sample = run()
  while (!sample.now().recap) sample.next()
  sample.next()
  assert.deepEqual(sample.waits, [2000, 2000, 2000, 1500, ANSWER_MS, ANSWER_MS, 2500, 2000, 5000])
  assert.deepEqual(sample.now().sessions, [])
  assert.equal(sample.due[0].ms, BETWEEN_MS)
  sample.next()
  assert.equal(sample.now().sessions.length, 1)
})

test('an unanswered question takes the first reporter', () => {
  const sample = run()
  while (!sample.now().chat) sample.next()
  assert.equal(DEFAULT_REPORTER, 'Verbose')
  assert.match(sample.now().steps.at(-1), /by name/)
})

test('an answer moves on at once and shapes the last line', () => {
  const sample = run()
  while (sample.now().ask !== 'question') sample.next()
  sample.player.answer('JSON')
  assert.match(sample.now().steps.at(-1), /as JSON/)
  assert.equal(sample.due.length, 1, 'the eight second wait was cancelled')
})

test('a real waiting request skips the sample approval', () => {
  const sample = run({ waiting: () => true })
  while (!sample.now().ask) sample.next()
  assert.equal(sample.now().ask, 'question')
})

test('stopping ends the story', () => {
  const sample = run()
  sample.player.stop()
  assert.equal(sample.due.length, 0)
  sample.player.answer('allow')
  assert.equal(sample.due.length, 0)
})

test('the sample chats are off until asked for', () => {
  assert.equal(sampleChats.read(), false)
})

test('nothing in the sample chats reaches the daemon, the network or storage', () => {
  const dir = new URL('./', import.meta.url)
  for (const file of readdirSync(dir).filter((name) => !name.endsWith('.test.js'))) {
    const source = readFileSync(new URL(file, dir), 'utf8')
    assert.doesNotMatch(source, /\bfetch\(|localStorage|sessionStorage|\bapi\b|answerDecision|sendPrompt|invoke\(/, file)
  }
})

test('the story follows its newest line, and a second chat moves nothing', () => {
  const view = readFileSync(new URL('./SampleChats.jsx', import.meta.url), 'utf8')
  assert.match(view, /scrollTop = [a-zA-Z.]*\.scrollHeight/)
  assert.match(readFileSync(new URL('./demo.css', import.meta.url), 'utf8'), /\.dm-chats \{ min-block-size:/)
})
