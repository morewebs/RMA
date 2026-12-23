// Agent teams as the console derives them from the session list: who works
// for whom, and what a lead's status says of its whole team.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { descendantsOf, discardCopy, foldsTeamResult, isTeamTool, leadOf, rolledStatus, teamDot, teamGlance, teamTool, workersOf, workerLine } from './team.js'

const chat = (id, status, parent = null, at = 0) => ({
  id,
  status,
  parent: parent ? { chat: parent, depth: 1, spawned_at: at } : undefined,
})

const sessions = [
  chat('lead', 'idle'),
  chat('b', 'working', 'lead', 20),
  chat('a', 'idle', 'lead', 10),
  chat('a1', 'waiting', 'a', 30),
  chat('other', 'failed'),
]

test('workers come in the order they were started', () => {
  assert.deepEqual(workersOf(sessions, 'lead').map((s) => s.id), ['a', 'b'])
})

test('everything under a chat, parents before their own workers, with depth', () => {
  assert.deepEqual(
    descendantsOf(sessions, 'lead').map(({ session, depth }) => [session.id, depth]),
    [['a', 1], ['a1', 2], ['b', 1]],
  )
})

test('a loop in the links ends where it closes', () => {
  const loop = [chat('x', 'idle', 'y'), chat('y', 'idle', 'x')]
  assert.deepEqual(descendantsOf(loop, 'x').map(({ session }) => session.id), ['y'])
})

test('a worker knows its lead, and a chat with none has none', () => {
  assert.equal(leadOf(sessions, sessions[1]).id, 'lead')
  assert.equal(leadOf(sessions, sessions[0]), null)
})

test('waiting beats failed beats running, and a quiet team leaves the own status', () => {
  assert.equal(rolledStatus('idle', ['running', 'waiting']), 'waiting')
  assert.equal(rolledStatus('running', ['failed']), 'failed')
  assert.equal(rolledStatus('idle', ['running']), 'running')
  assert.equal(rolledStatus('idle', ['idle', 'stopped']), 'idle')
})

test('the team dot speaks for what is under a chat alone', () => {
  assert.equal(teamDot(sessions, 'lead'), 'waiting')
  assert.equal(teamDot(sessions, 'other'), null)
})

test('only the team tools are team tools', () => {
  assert.ok(isTeamTool('mcp__openremote__agents_spawn'))
  assert.ok(isTeamTool('mcp__openremote__agents_query'))
  assert.ok(isTeamTool('mcp__openremote__agents_act'))
  assert.ok(isTeamTool('mcp__openremote__rma_tool_schema'))
  assert.ok(!isTeamTool('mcp__openremote__browser_click'))
  assert.ok(!isTeamTool(undefined))
})

test('compact team tool labels and folding match legacy semantics', () => {
  const spawnCard = teamTool('mcp__openremote__agents_act', {
    action: 'spawn',
    harness: 'codex',
    workspace: 'worktree',
    brief: 'Add tests',
  })
  assert.equal(spawnCard.label, 'Started a Codex worker (worktree): Add tests')
  const diffCard = teamTool(
    'mcp__openremote__agents_query',
    { action: 'diff', agent: 'b', stat: true },
    { sessions },
  )
  assert.equal(diffCard.label, 'Inspect diff for A new task')
  assert.equal(diffCard.detail, 'summary only')
  assert.ok(foldsTeamResult('mcp__openremote__agents_query', { action: 'diff' }))
  assert.ok(foldsTeamResult('mcp__openremote__rma_tool_schema', {}))
  assert.ok(!foldsTeamResult('mcp__openremote__agents_query', { action: 'list' }))
})

test('a held-back clean says what would be lost and what the branch keeps', () => {
  const session = { title: 'Add mul', parent: { worktree_branch: 'rma/w-1234abcd' } }
  assert.equal(
    discardCopy({ session, changes: 2 }),
    'Add mul has 2 changes it never committed. Cleaning deletes them: branch rma/w-1234abcd keeps only what was committed.',
  )
  assert.match(discardCopy({ session, changes: 1 }), /has 1 change it never committed\./)
  // A daemon that did not count still gets a sentence, and no branch name is made up.
  assert.equal(
    discardCopy({ session: { title: 'Add mul' }, changes: 0 }),
    'Add mul has changes it never committed. Cleaning deletes them: its branch keeps only what was committed.',
  )
})

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('a worker row says what it does, or what it asks', () => {
  const now = 10 * 3_600_000
  const line = (session) => workerLine(session, now)
  assert.deepEqual(line({ status: 'working', updated_at: now }), { text: 'Working', own: false, action: null, more: 0 })
  assert.equal(line({ status: 'idle', updated_at: now - 4 * 60_000 }).text, 'Idle 4m ago')
  assert.equal(line({ status: 'stopped', updated_at: now - 2 * 3_600_000 }).text, 'Stopped 2h ago')
  assert.equal(line({ status: 'idle' }).text, 'Idle', 'no time is made up')
  // The question itself, marked as the chat's own words so privacy mode blurs it.
  assert.deepEqual(line({ status: 'waiting', attention: { kind: 'question', text: 'Both keys?', count: 3 } }),
    { text: 'Both keys?', own: true, action: 'Answer', more: 2 })
  assert.deepEqual(line({ status: 'waiting', attention: { kind: 'approval', text: null, count: 1 } }),
    { text: 'Needs your approval', own: false, action: 'Review', more: 0 })
  assert.equal(line({ status: 'waiting' }).action, 'Open', 'a daemon that names no reason still gets a way in')
})

test('a worker row has a set height, and its actions are reachable without a pointer', () => {
  const view = source('TeamBar.jsx')
  const css = source('team.css')
  assert.match(css, /\.cv-team--card \.cv-team-row \{ height: 48px;/)
  assert.match(css, /\.cv-team-row:is\(:hover, :has\(:focus-visible\)\) \.cv-team-actions \{ width: auto; overflow: visible; opacity: 1; \}/)
  // Icon buttons keep their words for a screen reader.
  for (const word of ['Interrupt', 'Stop', 'Clean']) assert.match(view, new RegExp(`<span className="cv-team-btn-label">${word}</span>`))
  // A phone shows the actions with their words, and a long name wraps.
  assert.match(css, /\.cv-team:not\(\.cv-team--card\) \.cv-team-name \{ overflow-wrap: anywhere; white-space: normal; \}/)
  assert.match(css, /\.cv-team-title \{[^}]*white-space: nowrap;/)
})

test('the question about a held-back clean unfolds under the rows and takes the focus', () => {
  const view = source('TeamBar.jsx')
  const css = source('team.css')
  // After the rows, in a fold: no row moves and the thread below is eased down.
  assert.match(view, /import MotionFold from '\.\/MotionFold\.jsx'/)
  assert.match(view, /className="cv-team-rows"[\s\S]*<MotionFold open=\{Boolean\(discard\)\}>\s*\{discard && \(\s*<div\s+className="cv-team-confirm"\s+role="alertdialog"/)
  // The answer that deletes nothing has the focus, Escape gives it, and the
  // button that asked gets the focus back.
  assert.match(view, /if \(discard\) keepButton\.current\?\.focus\(/)
  assert.match(view, /if \(event\.key !== 'Escape'\) return[\s\S]{0,120}event\.preventDefault\(\)\s+keep\(\)/)
  assert.match(view, /<button ref=\{keepButton\} type="button" className="cv-team-btn" onClick=\{keep\}>\s*Keep the worktree/)
  assert.match(view, /asker\.current = event\.currentTarget\s+clean\(session, false\)/)
  assert.match(view, /if \(asker\.current\?\.isConnected\) asker\.current\.focus\(/)
  // Only the second answer forces the clean.
  assert.equal(view.match(/clean\([^)]*, true\)/g)?.length, 1)
  assert.match(view, /onClick=\{\(\) => clean\(discard\.session, true\)\}\s*>\s*<Trash size=\{13\} \/>\s*Discard and clean/)
  // The worker's name is blurred in privacy mode like any chat title.
  assert.match(view, /<span className="pv">\{name\}<\/span>\s*\{text\.slice\(name\.length\)\}/)
  // A long name wraps, and the fade is dropped when motion is reduced.
  assert.match(css, /\.cv-team-confirm p \{[^}]*overflow-wrap: anywhere;/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{[\s\S]*?\.cv-team-confirm \{\s*animation: none;/)
  assert.match(css, /html\[data-reduce-motion\] \.cv-team-confirm \{\s*animation: none;/)
})

test('the header button says who works under a chat, and who waits for the user', () => {
  const under = (id, harness, status) => ({ id, harness, status, title: id, parent: { chat: 'lead', depth: 1, spawned_at: 1 } })
  assert.equal(teamGlance([{ id: 'lead' }], 'lead'), null, 'no workers, no button')
  const sessions = [{ id: 'lead' }, under('a', 'opencode', 'idle'), under('b', 'codex', 'waiting'), under('c', 'opencode', 'idle')]
  const glance = teamGlance(sessions, 'lead')
  assert.equal(glance.count, 3)
  assert.deepEqual(glance.apps, ['opencode', 'codex'], 'each App once')
  assert.equal(glance.dot, 'waiting')
  assert.equal(glance.summary, '1 waiting for you, 2 idle')
  assert.deepEqual(glance.waiting.map((s) => s.id), ['b'])
})

test('the workers island is there by default, outlives being hidden, and opens again for an answer that needs reading', () => {
  const view = source('TeamBar.jsx')
  assert.match(view, /hidden=\{floating && !shown\}/)
  assert.match(view, /setNote\(session, errorCopy\(err\), \{ whileLive \}\)\s+reveal\.current\?\.\(\)/)
  // Beside the text it stays through Esc and a press elsewhere.
  assert.match(view, /const passing = floating && shown && over/)
  // No click to see it: it shows until somebody hides it.
  assert.match(source('settings.js'), /show_workers: raw\.show_workers !== false/)
  assert.match(source('ChatView.jsx'), /const teamShown = teamDocks \? teamWanted : teamOver/)
  assert.match(view, /useEscLayer\(passing,/)
})
