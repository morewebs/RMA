// The composer, chat details and saved presets all use the App's own
// effort word so one tier does not have two names.
//
// Source text, like the repo's other wiring checks: this is the half a pure
// test cannot see, because NewChat.jsx cannot be imported without a browser.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { effortLabel } from './effort-picker.js'

const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('the effort chip prints the App tier, not a name OpenRemote made up', () => {
  const view = read('NewChat.jsx')
  // The mapping table and the title-casing fallback are both gone.
  assert.doesNotMatch(view, /EFFORT_LABELS/)
  assert.doesNotMatch(view, /'Extra High'/)
  assert.doesNotMatch(view, /toUpperCase\(\)/)
  assert.equal(effortLabel('xhigh'), 'xhigh')
  assert.equal(effortLabel('50 tokens'), '50 tokens')
  assert.equal(effortLabel(null), 'Default effort')
  // The tiers offered are the catalog's own strings, untouched: the slider
  // shows what the App accepts rather than a parallel set of labels.
  assert.match(view, /const effortTiers = activeModel\?\.reasoning_efforts \?\? \[\]/)
})

test('the chip and the status dialog agree on the word', () => {
  const view = read('ChatView.jsx')
  assert.match(view, /<StatusModal chat=\{chat\}/)
  assert.match(read('SlashDialogs.jsx'), /const rows = statusRows\(chat, /)
  assert.match(read('slash-actions.js'), /rows\.push\(\['Effort', chat\.effort\]\)/)
  assert.match(view, /<ModelButton[\s\S]*?effort=\{chat\.effort\}/)
})

test('both composers show the App, then the model with its effort as one control', () => {
  for (const [file, appHook] of [['NewChat.jsx', '{harnessPicker}'], ['ChatView.jsx', 'data-picker="harness"']]) {
    const row = read(file).split('className="nc-pickers" ref={pickersRef}>')[1]
    assert.ok(row, file)
    const positions = [appHook, '<ModelButton', '<ModelPicker']
      .map(hook => row.indexOf(hook))
    assert.ok(positions.every((position, index) => position >= 0 && (!index || position > positions[index - 1])), file)
    assert.doesNotMatch(row, /data-picker="effort"/, file)
    assert.match(row, /<ModelPicker[\s\S]*?effort=\{effortChoice\}\s+fast=\{fastChoice\}/, `${file} changes both in one menu`)
    // The model says its source in its own menu: there is no second control.
    assert.doesNotMatch(row, /data-picker="endpoint"/, file)
    assert.doesNotMatch(row, /className="nc-via"/, file)
  }
})
