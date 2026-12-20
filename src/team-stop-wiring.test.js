// Every console stop of a team goes through one helper, on the daemon that
// runs the chat. The helper's rules are in stop-tree.test.js; this pins the
// parts only a source read can show: both consoles route through it, and
// neither keeps a loop of its own.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

for (const [file, label] of [
  ['state/console.jsx', 'the desktop console'],
  ['web/console.jsx', 'the web console'],
]) {
  test(`${label} stops a team through the one helper, on the daemon that runs the chat`, () => {
    const console = source(file)
    assert.match(console, /import \{ chatClient,(?: runsElsewhere,)? stopTree as stopTreeOn \} from '\.\.\/stop-tree\.js'/)
    assert.match(console, /const chatApi = useCallback\(/)
    assert.match(console, /chatClient\(\{ api, apiFor/)
    assert.match(console, /stopTreeOn\(chatApi\(chatId\), \{ chatId, sessions: sessionsRef\.current, includeSelf \}\)/)
    // The team bar's Stop all is the same stop with the chat left up.
    assert.match(console, /const stopTeam = useCallback\(\(chatId\) => stopTree\(chatId\), \[stopTree\]\)/)
    // No loop of its own: a stale list and one 404 used to end it early.
    assert.doesNotMatch(console, /for \(const \{ session \} of descendantsOf\([^)]*\)\) \{\s*if \(isAlive\(session\)\) await/)
    assert.match(console, /\n\s+stopTree,\r?\n/, 'offered to the views')
    assert.match(console, /\n\s+chatApi,\r?\n/, 'offered to the views')
  })
}
