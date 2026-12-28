import { test, beforeEach } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { loadWorktreeChoice, saveWorktreeChoice } from './worktree-choice.js'

beforeEach(() => {
  const store = new Map()
  globalThis.localStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => store.set(k, String(v)),
  }
})

test('a new chat starts in the project folder until the switch is turned on', () => {
  assert.equal(loadWorktreeChoice(), false)
  assert.equal(saveWorktreeChoice(true), true)
  assert.equal(loadWorktreeChoice(), true)
  assert.equal(saveWorktreeChoice(false), false)
  assert.equal(loadWorktreeChoice(), false)
})

test('without storage the choice is still answered', () => {
  globalThis.localStorage = {
    getItem: () => { throw new Error('denied') },
    setItem: () => { throw new Error('denied') },
  }
  assert.equal(loadWorktreeChoice(), false)
  assert.equal(saveWorktreeChoice(true), true)
})

test('New chat sends worktree only for a git folder and never for a Bot chat', () => {
  const src = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  assert.match(src, /const startInWorktree = !planOnlyTalks && worktree && inGit && Boolean\(workspace\) && !botTarget/)
  assert.match(src, /startInWorktree && !resolvedBotId && !resolvedParticipants \? \{ worktree: true \}/)
  assert.match(src, /const offersWorktree = !planOnlyTalks && inGit && Boolean\(workspace\) && !botTarget/)
  assert.match(src, /\{offersWorktree && worktree && \(/, 'and says so while it is on')
})

test('both consoles pass the worktree choice through to the daemon', () => {
  for (const file of ['./state/console.jsx', './web/console.jsx']) {
    const src = readFileSync(new URL(file, import.meta.url), 'utf8')
    assert.match(src, /worktree = false/, file)
    assert.match(src, /createSession\(\{[^}]*worktree/s, file)
  }
})
