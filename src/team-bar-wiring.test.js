// The team bar, wired: Stop all through the console's team stop with each
// row's outcome in a slot under that row, team actions on the daemon that
// runs the lead, and a worker waiting for the user as a way to its decision.
// There is no renderer here; these pin what only a source read can show.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
const bar = source('TeamBar.jsx')

test('Stop all reads the outcome and names each worker that did not stop on its own row', () => {
  assert.match(bar, /const outcome = await stopTeam\(chat\.id\)/)
  assert.match(bar, /member\.outcome !== FAILED/)
  assert.match(bar, /onClick=\{stopAll\}/)
})

test('a row keeps its own outcome in a slot under it, eased open, instead of one shared line', () => {
  // Errors from Stop, Interrupt and Clean on any row used to share one line
  // under the bar, with no name and no count.
  assert.match(bar, /<MotionFold open=\{Boolean\(note\)\}>/)
  assert.match(bar, /className="cv-team-note"/)
  assert.match(bar, /act\(session, \(\) => stopChat\(session\.id\)\)/)
  assert.match(bar, /act\(session, \(\) => interruptChat\(session\.id\)\)/)
  // A note belongs to the state the row was in: it goes when the row moves on.
  assert.match(bar, /note && note\.status === session\.status \? note\.text : null/)
  const css = source('team.css')
  assert.match(css, /\.cv-team-note \{/)
})

test('Clean runs on the daemon that runs the lead, never on a copy here', () => {
  // A lead on another machine was cleaned on this computer's copy: it failed,
  // or said "already removed" while the worktree stayed where it was.
  assert.match(bar, /const teamApi = typeof chatApi === 'function' \? chatApi\(chat\.id\) : api/)
  assert.match(bar, /await teamApi\.cleanWorkerWorktree\(chat\.id, session\.id, \{ force \}\)/)
  assert.doesNotMatch(bar, /await api\.cleanWorkerWorktree\(/)
})

test('a worker waiting for the user opens beside the lead at the decision it waits on', () => {
  assert.match(bar, /className="cv-team-state cv-team-state--ask"/)
  assert.match(bar, /requestBeside\(\{ from: chat\.id, chat: session\.id, decision: session\.attention\?\.id \?\? null \}\)/)
  const placement = source('team-placement.js')
  assert.match(placement, /export function requestBeside\(\{ from, chat, decision = null \}\)/)
  assert.match(placement, /fn\(\{ from, chat, decision \}\)/)
  // Both shells hand the decision to the chat as the place to scroll to.
  for (const shell of ['App.jsx', 'web/WebShell.jsx']) {
    const text = source(shell)
    assert.match(text, /if \(decision\) setSearchMessage\(\{ chat(: [a-zA-Z]+)?, message: decision \}\)/, shell)
  }
  // And a decision is somewhere to scroll to.
  const view = source('ChatView.jsx')
  assert.match(view, /<section key=\{item\.id\} className=\{`cv-node cv-input-panel\$\{item\.pending \? ' is-pending' : ''\}`\} data-search-message=\{item\.id\} tabIndex=\{-1\}>/)
  const question = source('QuestionCard.jsx')
  assert.match(question, /data-search-message=\{item\.id\}/)
})
