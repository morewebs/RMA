// Settings > Worker chats, read from its source like the repo's other wiring checks.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const source = readFileSync(new URL('./AgentsSection.jsx', import.meta.url), 'utf8')

test('removing unchanged worker worktrees is not offered here yet', () => {
  // The daemon keeps `auto_clean_worktrees`, but it removes the worktree at
  // the end of any turn that left it unchanged, while the worker may still be
  // asked to go on in that folder, and it reads a git command that failed or
  // timed out as "nothing changed". Until it removes a worktree only once its
  // worker is done, and only on answers it could read, nothing here turns it on.
  assert.doesNotMatch(source, /'auto_clean_worktrees'/)
})
