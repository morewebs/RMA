import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { runInNewContext } from 'node:vm'
import { SKELETON_AFTER_MS, SKELETON_FADE_MS, startupDelayRemaining } from '../src/startup-timing.js'
import { readStartupDraft } from '../src/web/startup-draft.js'
import { workspaceBoot } from '../vite.workspace-boot.js'

const read = (name) => readFileSync(new URL(`../${name}`, import.meta.url), 'utf8')

test('a start under 150ms shows no skeleton, and the wait counts from page start', () => {
  assert.equal(SKELETON_AFTER_MS, 150)
  assert.equal(startupDelayRemaining(SKELETON_AFTER_MS, 0), 150)
  assert.equal(startupDelayRemaining(SKELETON_AFTER_MS, 149), 1)
  assert.equal(startupDelayRemaining(SKELETON_AFTER_MS, 2300), 0)
  const css = read('src/workspace-boot.css')
  assert.match(css, new RegExp(`startup-show 120ms linear ${SKELETON_AFTER_MS}ms both`))
  assert.match(css, new RegExp(`startup-leave ${SKELETON_FADE_MS}ms linear both`))
  assert.match(read('src/workspace-boot.html'), /animation\.startTime = 0/)
})

test('every loading placeholder uses the one light, which only moves by transform', () => {
  const css = read('src/skeleton.css')
  const frames = css.slice(css.indexOf('@keyframes skeleton-light'))
  assert.deepEqual([...frames.matchAll(/([a-z-]+): /g)].map(([, name]) => name), ['transform', 'transform'])
  // Under either switch there is no light to move at all.
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) \{\s*html:not\(\[data-reduce-motion\]\) :is\(\.skeleton-shape, \.nc-skeleton\)::after/)
  assert.match(read('src/web/ConsoleSkeleton.jsx'), /`skeleton-shape console-skeleton-line/)
  assert.match(read('src/TeamsView.jsx'), /className="skeleton-shape teams-skeleton-bar"/)
  for (const file of ['src/composer.css', 'src/cloud-teams.css', 'src/web/console-skeleton.css']) {
    assert.doesNotMatch(read(file), /@keyframes (nc-shimmer|teams-breathe)/, file)
  }
})

// Runs the head script as a page would, and answers what it left on <html>.
function boot({ store = {}, search = '', hash = '', web = false } = {}) {
  const attributes = {}
  const style = {}
  const root = { dataset: {}, setAttribute: (name, value) => { attributes[name] = value }, style: { setProperty: (name, value) => { style[name] = value } } }
  runInNewContext(read('public/appearance-boot.js'), {
    URLSearchParams, Set, navigator: { userAgent: '' }, window: {}, location: { search, hash },
    matchMedia: () => ({ matches: false }), localStorage: { getItem: (key) => store[key] ?? null },
    document: { documentElement: root, currentScript: { dataset: web ? { app: 'web' } : {} }, querySelector: () => null, addEventListener() {} },
  })
  return { attributes, data: root.dataset, tools: style['--startup-tools'] }
}

test('the first frame knows the saved mode, density, motion and sidebar rows', () => {
  const ready = { 'openremote-onboarded': '1' }
  const prefs = (value) => ({ ...ready, 'openremote-prefs': JSON.stringify(value) })
  const local = boot({ store: ready })
  assert.deepEqual({ ...local.data }, { boot: 'desktop' })
  assert.equal(local.tools, 5)
  const cloud = boot({ store: { ...ready, 'openremote-mode': 'cloud' } })
  assert.equal(cloud.data.bootMode, 'cloud')
  assert.equal(cloud.tools, 6)
  assert.equal(boot({ web: true }).tools, 6)
  assert.equal(boot({ store: prefs({ sidebar_tools: ['board'], sidebar_tools_version: 2 }) }).tools, 2)
  assert.equal(boot({ store: prefs({ sidebar_tools: ['board'] }) }).tools, 3, 'an older list gains Automations')
  assert.ok('data-reduce-motion' in boot({ store: prefs({ reduce_motion: true }) }).attributes)
  assert.ok('data-reduce-motion' in boot({ store: { 'openremote-reduce-motion': '1' } }).attributes)
  assert.equal(boot({ store: prefs({ density: 'compact' }) }).attributes['data-density'], 'compact')
})

test('the message box is drawn only where New chat is what opens', () => {
  const ready = { 'openremote-onboarded': '1' }
  assert.equal(boot({ store: ready, hash: '#new' }).data.bootPane, undefined)
  assert.equal(boot({ store: { ...ready, 'openremote-last-view': 'board' } }).data.bootPane, 'view')
  assert.equal(boot({ store: ready, search: '?window=chat&chatId=a' }).data.bootPane, 'none')
  assert.equal(boot().data.bootPane, 'none', 'the first run')
})

test('both entry documents use the same complete workspace before React mounts', () => {
  const template = read('src/workspace-boot.html')
  for (const document of ['index.html', 'web.html']) {
    const html = workspaceBoot().transformIndexHtml.handler(read(document))
    assert.ok(html.includes(template))
    assert.match(html, /class="startup-sidebar"/)
    assert.match(html, /<textarea data-startup-draft [^>]+readonly/)
    assert.ok(html.indexOf('data-startup-draft') < html.lastIndexOf('type="module"'))
  }
  assert.doesNotMatch(template, /<form|localStorage|sessionStorage|name="token"/)
})

test('the startup draft snapshot is only captured from an enabled field and can be handed off once', () => {
  const field = { value: 'draft', readOnly: true, dataset: { edited: 'true' }, selectionStart: 1, selectionEnd: 4 }
  const doc = { querySelector: () => field, activeElement: field }
  assert.equal(readStartupDraft(doc), null)
  field.readOnly = false
  const { clear, ...draft } = readStartupDraft(doc)
  assert.deepEqual(draft, { text: 'draft', focused: true, start: 1, end: 4 })
  clear()
  assert.equal(readStartupDraft(doc), null)
  assert.equal(field.value, '')
})
