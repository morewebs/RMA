import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { DESKTOP_SKELETON_DELAY_MS, startupDelayRemaining } from '../src/startup-timing.js'
import { readStartupDraft } from '../src/web/startup-draft.js'
import { workspaceBoot } from '../vite.workspace-boot.js'

const read = (name) => readFileSync(new URL(`../${name}`, import.meta.url), 'utf8')

test('desktop keeps the existing loader through the first 750ms without delaying fast launches', () => {
  assert.equal(DESKTOP_SKELETON_DELAY_MS, 750)
  assert.equal(startupDelayRemaining(0), 750)
  assert.equal(startupDelayRemaining(749), 1)
  assert.equal(startupDelayRemaining(750), 0)
  assert.equal(startupDelayRemaining(2300), 0)
  assert.match(read('index.html'), /data-skeleton-delay="750"/)
  assert.match(read('index.html'), /class="boot-ring"/)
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
