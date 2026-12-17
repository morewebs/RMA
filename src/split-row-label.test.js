import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

// The four split actions share one row of bare arrows, two rows below Move up
// and Move down, which use arrows too. A group label names the row in sight.
test('every menu row of split arrows sits under a Split label', () => {
  for (const file of ['App.jsx', 'Sidebar.jsx']) {
    const source = readFileSync(new URL('./' + file, import.meta.url), 'utf8')
    const runs = [...source.matchAll(/\{ label: 'Split right', inline: true/g)]
    assert.ok(runs.length > 0, file)
    for (const { index } of runs) {
      const before = source.slice(0, index).trimEnd()
      assert.match(before, /\{ header: [^\n]*'Split[^\n]*\},$/, `${file} at ${index}`)
    }
  }
})
