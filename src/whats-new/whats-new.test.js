import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import shipped from '../i18n/shipped.json' with { type: 'json' }
import { FIRST_TRY_MS, MAX_TRIES, RETRY_MS, startWhatsNew } from './controller.js'
import {
  ICONS, MAX_DETAIL, MAX_ITEMS, MAX_TITLE, compareVersions, decideOnLaunch, entryFor,
  iconName, localized, soFar, usedBefore,
} from './whats-new.js'

const json = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'))
const releases = json('./whats-new.json')
const { version } = json('../../package.json')
const languages = Array.isArray(shipped) ? shipped : Object.values(shipped).flat()

test('every release has one to four short items with a known glyph', () => {
  for (const release of releases) {
    assert.ok(release.items.length >= 1 && release.items.length <= MAX_ITEMS, release.version)
    for (const item of release.items) {
      assert.ok(Object.hasOwn(ICONS, item.icon), item.icon)
      for (const words of Object.values(item.title)) assert.ok(words.length <= MAX_TITLE, words)
      for (const words of Object.values(item.detail)) assert.ok(words.length <= MAX_DETAIL, words)
      assert.ok(item.title.en && item.detail.en)
      assert.ok(!JSON.stringify(item).includes('\u2014'))
    }
  }
})

test('versions are unique, newest first, and the shipping one speaks every language', () => {
  for (let i = 1; i < releases.length; i += 1) {
    assert.equal(compareVersions(releases[i - 1].version, releases[i].version), 1)
  }
  const current = entryFor(releases, version)
  assert.ok(current, `whats-new.json has an entry for ${version}`)
  for (const item of current.items) {
    for (const code of languages) {
      assert.ok(item.title[code] && item.detail[code], `${code}: ${item.title.en}`)
    }
  }
})

test('every glyph is one Phosphor exports, and an unknown name is the sparkle', () => {
  // glyphs.js imports each by name, so a missing export stops the build.
  const source = readFileSync(new URL('./glyphs.js', import.meta.url), 'utf8')
  for (const [name, glyph] of Object.entries(ICONS)) assert.ok(source.includes(`${glyph} as ${name},`), name)
  assert.equal(iconName('rocket'), 'sparkles')
  assert.equal(iconName('bug'), 'bug')
  assert.equal(localized({ en: 'a' }, 'fr'), 'a')
  assert.equal(localized({ en: 'a', fr: 'b' }, 'fr'), 'b')
})

test('what a launch does', () => {
  const at = (lastSeen, current, hasEntry = true, used = true) =>
    decideOnLaunch({ lastSeen, current, hasEntry, usedBefore: used })
  assert.deepEqual(at(null, '1.0.0'), { show: true, record: false })
  assert.deepEqual(at(null, '1.0.0', true, false), { show: false, record: true })
  assert.deepEqual(at(null, '1.0.0', false), { show: false, record: true })
  assert.deepEqual(at('1.0.0', '1.0.0'), { show: false, record: false })
  assert.deepEqual(at('1.1.0', '1.0.0'), { show: false, record: true })
  assert.deepEqual(at('0.9.9', '0.10.0'), { show: true, record: false })
  assert.deepEqual(at('0.9.0', '1.0.0', false), { show: false, record: true })
})

test('any trace means RMA was used before', () => {
  assert.equal(usedBefore({}), false)
  assert.equal(usedBefore({ consent: false }), true)
  for (const trace of [{ onboarded: true }, { turns: 1 }, { decisions: 1 }, { dictations: 1 }, { notes: 1 }]) {
    assert.equal(usedBefore(trace), true, JSON.stringify(trace))
  }
})

test('support stays unmentioned until there is an address', () => {
  for (const file of ['./WhatsNew.jsx', '../AboutModal.jsx']) {
    const source = readFileSync(new URL(file, import.meta.url), 'utf8')
    assert.match(source, /SUPPORT_URL (&&|\?)/, file)
  }
  assert.match(readFileSync(new URL('../support.js', import.meta.url), 'utf8'), /SUPPORT_URL = null/)
})

test('the desktop window mounts it and holds it back while busy', () => {
  const app = readFileSync(new URL('../App.jsx', import.meta.url), 'utf8')
  assert.match(app, /<WhatsNew busy=\{!onboarded \|\| manualConnect \|\| Boolean\(popup\)\} \/>/)
})

test('so far keeps its order and drops zeros', () => {
  const chips = soFar({
    turns: [{ start: 0, end: 120, lines_added: 3 }, { start: 60, end: 179, lines_added: 4 }],
    decisions: [{ decision: 'allow' }, { decision: 'always' }, { decision: 'deny' }, { decision: 'timeout' }],
    calls: 2,
  })
  assert.deepEqual(chips, [
    { id: 'sessions', value: 2 }, { id: 'time', value: 2 }, { id: 'lines', value: 7 },
    { id: 'decisions', value: 3 }, { id: 'calls', value: 2 },
  ])
  assert.deepEqual(soFar(), [])
})

function clock() {
  const due = []
  return { due, setTimer: (fn, ms) => { due.push({ fn, ms }); return due.length }, clearTimer: () => {} }
}

test('it asks after eight seconds, then every five, at most twenty four times', () => {
  const { due, ...timers } = clock()
  let asked = 0
  startWhatsNew({ quiet: () => { asked += 1; return false }, show: () => assert.fail('never quiet'), ...timers })
  for (let i = 0; i < due.length; i += 1) due[i].fn()
  assert.equal(asked, MAX_TRIES)
  assert.deepEqual([due[0].ms, due[1].ms], [FIRST_TRY_MS, RETRY_MS])
})

test('it shows once, at the first quiet moment', () => {
  const { due, ...timers } = clock()
  let shown = 0
  let tries = 0
  startWhatsNew({ quiet: () => { tries += 1; return tries === 3 }, show: () => { shown += 1 }, ...timers })
  for (let i = 0; i < due.length; i += 1) due[i].fn()
  assert.deepEqual([shown, tries, due.length], [1, 3, 3])
})
