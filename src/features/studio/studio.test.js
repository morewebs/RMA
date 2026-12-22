import assert from 'node:assert/strict'
import test from 'node:test'
import {
  codedLabel, deploysToday, face, frameSlots, hiddenTools, hiddenToolsRaw, isNight, paidToday,
  plant, shortCount, spot, streak, today, walk, weather,
} from './studio.js'

const day = (offset, hour = 12) => new Date(2026, 10, 24 + offset, hour)
const TODAY = day(0)
const seconds = (d) => Math.floor(d.getTime() / 1000)

test('where it stands: the door, the desk, the bed', () => {
  assert.equal(spot({ waiting: true, busy: true }), 'door')
  assert.equal(spot({ waiting: false, busy: true }), 'desk')
  assert.equal(spot({ waiting: false, busy: false }), 'bed')
  assert.equal(spot({ waiting: true, busy: false, useDoor: false }), 'desk')
})

test('its face at each spot', () => {
  assert.equal(face('door', { requestKind: 'approval' }), 'approval')
  assert.equal(face('door', { requestKind: 'question' }), 'question')
  assert.equal(face('bed', { focusState: 'thinking' }), 'asleep')
  assert.equal(face('desk', { focusState: 'thinking' }), 'thinking')
  assert.equal(face('desk', { focusState: 'finished' }), 'running')
})

test('it walks at 320 scene pixels a second and stops on the spot', () => {
  assert.deepEqual(walk(0, 1000, 0.1), { x: 32, moving: true })
  assert.deepEqual(walk(100, 90, 0.1), { x: 90, moving: false })
  assert.equal(walk(100, 0, 0.1).x, 68)
})

test('the weather: the worst news wins, cancelled deploys say nothing', () => {
  assert.equal(weather(['success'], ['READY']), 'sun')
  assert.equal(weather(['success', 'failure'], ['READY']), 'rain')
  assert.equal(weather(['failure'], ['ERROR']), 'storm')
  assert.equal(weather(['success'], ['READY', 'ERROR']), 'sun')
  assert.equal(weather(['pending'], []), 'cloudy')
  assert.equal(weather([], ['BUILDING']), 'cloudy')
  assert.equal(weather([], ['CANCELED', 'ERROR']), 'storm')
  assert.equal(weather(), 'clear')
})

test('night from 20:00 to 06:59', () => {
  assert.deepEqual([19, 20, 6, 7].map(isNight), [false, true, true, false])
})

test('the streak and the plant', () => {
  assert.equal(streak([], TODAY), 0)
  assert.equal(streak([day(0), day(-1), day(-2, 23)], TODAY), 3)
  assert.equal(streak([day(-1), day(-2)], TODAY), 2)
  assert.equal(streak([day(0), day(-2), day(-3)], TODAY), 1)
  assert.equal(streak([day(-2), day(-3)], TODAY), 0)
  assert.equal(streak([day(0, 9), day(0, 18), day(-1)], TODAY), 2)
  assert.deepEqual([0, 1, 3, 7].map(plant), ['seed', 'sprout', 'leafy', 'bloom'])
})

test('today merges overlapping turns and counts answers', () => {
  const turn = (start, minutes) => ({ start: seconds(start), end: seconds(start) + minutes * 60 })
  const history = {
    turns: [turn(day(0, 9), 60), turn(new Date(2026, 10, 24, 9, 30), 60), turn(day(-1), 30)],
    decisions: ['allow', 'always', 'deny'].map((decision) => ({ decision, date: seconds(day(0, 10)) }))
      .concat({ decision: 'allow', date: seconds(day(-1)) }),
  }
  assert.deepEqual(today(history, TODAY), { minutes: 90, allowed: 2, denied: 1, streak: 2 })
  assert.equal(today(null, TODAY), null)
  assert.equal(codedLabel(134), '2 h 14')
  assert.equal(codedLabel(38), '38 min')
})

test('frames, payments, counts and deploys', () => {
  const at = (amount, when, succeeded = true) => ({ amount, createdAt: when.getTime(), succeeded })
  assert.equal(paidToday([at(4900, day(0, 9)), at(3500, day(0, 15)), at(9900, day(0, 16), false), at(1200, day(-1))], TODAY), 8400)
  assert.deepEqual([999, 1000, 1500, 10000, 12345].map(shortCount), ['999', '1k', '1.5k', '10k', '12k'])
  const deploy = (state, when) => ({ state, createdAt: when.getTime() })
  assert.equal(deploysToday([deploy('READY', day(0)), deploy('ERROR', day(0)), deploy('READY', day(-1))], TODAY), '1 / 2')
  assert.equal(deploysToday([], TODAY), '–')
  assert.deepEqual(frameSlots(new Set(['vercel', 'github']), new Set(['vercel'])), [null, 'github', null, null, null])
  assert.deepEqual([...hiddenTools('stripe, calcom,')], ['stripe', 'calcom'])
  assert.equal(hiddenToolsRaw(new Set(['vercel', 'github'])), 'github,vercel')
})
