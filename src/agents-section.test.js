// Settings > Agents, read from its source like the repo's other wiring checks:
// every team setting the daemon keeps has a control here.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const source = readFileSync(new URL('./AgentsSection.jsx', import.meta.url), 'utf8')

test('the worktree clean-up the daemon keeps can be turned on here', () => {
  // The daemon removes a finished worker's unchanged worktree only when this
  // is on, and nothing in the console could turn it on.
  assert.match(source, /toggleRow\(\s*'auto_clean_worktrees',/)
})
