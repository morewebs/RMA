// Agent teams as the console derives them from the session list: who works
// for whom, and what a lead's status says of its whole team.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { awayFromLead, descendantsOf, discardCopy, foldsTeamResult, isTeamTool, leadOf, rolledStatus, rosterOrder, teamDot, teamGlance, teamTool, workersOf, workerLine } from './team.js'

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

test('a worker names its machine only when its lead runs on another one', () => {
  const here = { id: 'lead' }
  assert.equal(awayFromLead({ executor: 'box' }, here, 'desk'), 'box')
  assert.equal(awayFromLead({ executor: 'desk' }, here, 'desk'), null)
  assert.equal(awayFromLead({}, here, 'desk'), null)
  assert.equal(awayFromLead({ executor: 'box' }, { executor: 'box' }, 'desk'), null)
  // The lead is on a server, and its worker on this computer.
  assert.equal(awayFromLead({}, { executor: 'box' }, 'desk'), 'desk')
  assert.equal(awayFromLead({}, here, null), null)
})

test('a start on another machine says which, and an id is not a name', () => {
  const start = (machine) => teamTool('mcp__openremote__agents_spawn', { harness: 'codex', title: 'Run it', machine }, { ask: true }).label
  assert.equal(start('hetzner-1'), 'Start a Codex worker on hetzner-1: Run it')
  assert.equal(start('0b8f4c1e-5d7a-4f3b-9c2d-1a2b3c4d5e6f'), 'Start a Codex worker on another machine: Run it')
  for (const here of ['local', 'This', ' ', undefined, 7]) assert.equal(start(here), 'Start a Codex worker: Run it')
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
  // Repositories inside it, on their own and beside changes.
  assert.equal(
    discardCopy({ session, changes: 0, inside: ['lib', 'docs'] }),
    'Add mul has other Git repositories in its folder (lib, docs). They may hold unsaved work, and cleaning deletes them.',
  )
  assert.match(discardCopy({ session, changes: 1, inside: ['lib'] }), /committed\. Other Git repositories in its folder \(lib\) go too\.$/)
  // Commits on no branch, on their own and beside the rest.
  assert.equal(discardCopy({ session, commits: 1 }), 'Add mul has 1 commit that is on no branch. Cleaning deletes it for good.')
  assert.equal(
    discardCopy({ session, changes: 2, commits: 3, inside: ['lib'] }),
    'Add mul has 2 changes it never committed, and 3 commits that are on no branch. Cleaning deletes them all for good. Other Git repositories in its folder (lib) go too.',
  )
  assert.match(discardCopy({ session, commits: 2, inside: ['lib'] }), /^Add mul has 2 commits that are on no branch\..*\(lib\) go too\.$/)
})

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('a worker row says what it does, or what it asks', () => {
  const now = 10 * 3_600_000
  const line = (session) => workerLine(session, now)
  assert.deepEqual(line({ status: 'working', updated_at: now }), { text: 'Working', own: false, action: null, more: 0, age: null })
  assert.deepEqual([line({ status: 'idle', updated_at: now - 4 * 60_000 })].map(({ text, age }) => [text, age]), [['Idle 4m ago', '4m']])
  assert.equal(line({ status: 'idle', updated_at: now }).text, 'Idle just now')
  assert.equal(line({ status: 'stopped', updated_at: now - 2 * 3_600_000 }).text, 'Stopped 2h ago')
  assert.equal(line({ status: 'idle' }).text, 'Idle', 'no time is made up')
  // The question itself, marked as the chat's own words so privacy mode blurs it.
  assert.deepEqual(line({ status: 'waiting', attention: { kind: 'question', text: 'Both keys?', count: 3 } }),
    { text: 'Both keys?', own: true, action: 'Answer', more: 2, age: null })
  assert.deepEqual(line({ status: 'waiting', attention: { kind: 'approval', text: null, count: 1 } }),
    { text: 'Needs your approval', own: false, action: 'Review', more: 0, age: null })
  assert.equal(line({ status: 'waiting' }).action, 'Open', 'a daemon that names no reason still gets a way in')
})

test('whoever waits rises to the top, and the order holds while the list is in use', () => {
  const member = (id, status, since, depth = 1) => ({ session: { id, status, attention: since ? { since } : null }, depth })
  const members = [member('a', 'working'), member('b', 'waiting', 20, 2), member('c', 'idle'), member('d', 'waiting', 10)]
  const ids = (list) => list.map(({ session }) => session.id).join('')
  assert.equal(ids(rosterOrder(members)), 'dbac', 'longest waiting first, then the tree')
  assert.equal(rosterOrder(members)[1].depth, 1, 'out of the tree it wears no indent')
  assert.equal(ids(rosterOrder(members, ['a', 'b', 'c'])), 'abcd', 'held order stays, a new worker joins at the end')
  assert.equal(ids(members), 'abcd', 'the list it was given is untouched')
})

test('a worker row never re-cuts its name, and its actions are reachable without a pointer', () => {
  const row = source('WorkerRow.jsx')
  const css = source('team.css')
  // The status column keeps the room this row's actions need.
  assert.match(row, /'--cv-team-actions': actions\.length/)
  assert.match(css, /minmax\(calc\(var\(--cv-team-actions, 0\) \* 26px - 5px\), auto\)/)
  assert.match(css, /:has\(\.cv-team-actions :focus-visible\)\) \.cv-team-actions \{ opacity: 1;/)
  // Icon buttons have names, and touch gets the same actions as a worded menu.
  assert.match(row, /className="cv-team-btn" aria-label=\{label\} title=\{title\} onClick=\{run\}/)
  assert.match(row, /<ContextMenu anchor=\{menu\} label="Worker actions"/)
  assert.match(css, /@media \(hover: none\) \{[\s\S]*?\.cv-team--card \.cv-team-menu \{ display: grid; \}/)
  assert.match(css, /\.cv-team:not\(\.cv-team--card\) \.cv-team-name \{ overflow-wrap: anywhere; white-space: normal; \}/)
  assert.match(css, /\.cv-team-title \{[^}]*white-space: nowrap;/)
  // Rows glide only when motion is wanted.
  assert.match(source('use-roster-order.js'), /if \(!before\?\.size \|\| still\(\)\) return/)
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
  // All that would go is in the question.
  assert.match(view, /setDiscard\(\{[^}]*commits: Number\(err\.body\?\.unreachable\) \|\| 0, inside \}\)/)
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
