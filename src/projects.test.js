import { test } from 'node:test'
import assert from 'node:assert/strict'

import { followLeads, heldStates, projectIndex, projectLine, projectName, projectFor, projectWorkspace, sections, unreadProjects, waitingProjects } from './projects.js'
import { filterProjectRows, orderProjects, projectRows } from './project-workflow.js'
import { nestTeams } from './sidebar-list.js'

const P1 = { id: 'p1', folders: ['/home/u/website'] }
const P2 = { id: 'p2', folders: ['/home/u/daemon'] }

test('a project is named by its first folder', () => {
  assert.equal(projectName(P1), 'website')
  assert.equal(projectName({ id: 'x', folders: [] }), 'project')
  assert.equal(projectName(null), 'project')
})

test('a chat belongs to the project whose folders hold its workspace', () => {
  assert.equal(projectFor([P1, P2], '/home/u/website')?.id, 'p1')
  assert.equal(projectFor([P1, P2], '/home/u/elsewhere'), null)
  // A project-less chat names no workspace at all.
  assert.equal(projectFor([P1, P2], null), null)
  assert.equal(projectFor([P1, P2], undefined), null)
})

test('sections splits chats into projects and one flat list', () => {
  const rows = [
    { id: 'a', workspace: '/home/u/website' },
    { id: 'b', workspace: null }, // project-less
    { id: 'c', workspace: '/home/u/daemon' },
    { id: 'd', workspace: '/home/u/unregistered' },
  ]
  const out = sections([P1, P2], rows)
  assert.deepEqual(
    out.projects.map((g) => [g.project.id, g.items.map((r) => r.id)]),
    [
      ['p1', ['a']],
      ['p2', ['c']],
    ],
  )
  assert.deepEqual(out.flat.map((r) => r.id), ['b', 'd'])
})

test('a registered project with no chats is still listed, with its count', () => {
  const out = sections([P1, P2], [{ id: 'a', workspace: '/home/u/website' }])
  assert.deepEqual(
    out.projects.map((g) => [g.project.id, g.items.length]),
    [
      ['p1', 1],
      ['p2', 0],
    ],
    'registering a folder must not end with the project missing from the list',
  )
  assert.deepEqual(out.flat, [])
})

test('a project with no chats comes back even when nothing is running', () => {
  const out = sections([P1], [])
  assert.equal(out.projects.length, 1)
  assert.deepEqual(out.projects[0].items, [])
})

// ---- the grouping cost ----

const ROWS = Array.from({ length: 200 }, (_, i) => ({
  id: `c${i}`,
  workspace: i % 2 ? `/work/alpha` : `/work/beta`,
}))

test('sections through an index is one lookup per row, never a scan of every project', () => {
  const projects = [
    { id: 'p1', name: 'Alpha', folders: ['/work/alpha'] },
    { id: 'p2', name: 'Beta', folders: ['/work/beta'] },
  ]
  const index = projectIndex(projects)
  let lookups = 0
  const counting = { get: (key) => (lookups++, index.get(key)) }
  // Once the index exists, a project's folders are never read again: a getter
  // that throws proves the scan is gone.
  for (const project of projects) {
    Object.defineProperty(project, 'folders', {
      get() {
        throw new Error('scanned every project per row')
      },
    })
  }
  const grouped = sections(projects, ROWS, counting)
  assert.equal(lookups, ROWS.length, 'one lookup per row')
  assert.equal(grouped.projects.find((g) => g.project.id === 'p1').items.length, 100)
  assert.equal(grouped.projects.find((g) => g.project.id === 'p2').items.length, 100)
})

test('the index and the old scan group identically, first project winning', () => {
  const projects = [
    { id: 'first', name: 'First', folders: ['/work/shared'] },
    { id: 'second', name: 'Second', folders: ['/work/shared'] },
  ]
  const rows = [{ id: 'a', workspace: '/work/shared' }, { id: 'b', workspace: '/work/nowhere' }]
  assert.deepEqual(sections(projects, rows, projectIndex(projects)), sections(projects, rows))
  assert.deepEqual(projectFor(projects, '/work/shared').id, 'first')
  assert.deepEqual(projectIndex(projects).get('/work/shared').id, 'first')
})

test('unread counts are collected in one pass', () => {
  const projects = [
    { id: 'p1', name: 'Alpha', folders: ['/work/alpha'] },
    { id: 'p2', name: 'Beta', folders: ['/work/beta'] },
  ]
  const index = projectIndex(projects)
  const rows = [
    { id: 'c1', workspace: '/work/alpha' },
    { id: 'c2', workspace: '/work/beta' },
    { id: 'c3', workspace: '/work/nowhere' },
    { id: 'c4', workspace: '/work/alpha' },
  ]
  const unread = new Set(['c1', 'c2', 'c3'])
  assert.deepEqual([...unreadProjects(rows, unread, index)].sort(), ['p1', 'p2'])
  assert.equal(unreadProjects(rows, new Set(), index).size, 0)
})

// ---- what a project's head says ----

test('a project head states its own chats, and how many are waiting', () => {
  // Open, the rows are on screen, each with its own mark: the head repeats
  // none of it.
  assert.equal(projectLine({ chats: 3, waiting: 0 }, { collapsed: false }), null)
  assert.equal(projectLine({ chats: 3, waiting: 2 }, { collapsed: false }), null)
  // Collapsed, nobody can see the chats: the tally answers the question the
  // collapsed row raises.
  assert.deepEqual(projectLine({ chats: 3, waiting: 0 }, { collapsed: true }), [
    { kind: 'chats', text: '3 chats' },
  ])
  assert.deepEqual(projectLine({ chats: 3, waiting: 1 }, { collapsed: true }), [
    { kind: 'chats', text: '3 chats' },
    { kind: 'waiting', text: '1 waiting' },
  ])
  assert.deepEqual(projectLine({ chats: 1 }, { collapsed: true }), [{ kind: 'chats', text: '1 chat' }])
  // An empty project looks like any other, so a zero is never said.
  assert.equal(projectLine({ chats: 0 }, { collapsed: true }), null)
  assert.equal(projectLine({}, { collapsed: false }), null)
  assert.equal(projectLine(), null)
})

test('the head counts waiting with the row rule, not a second one', () => {
  const projects = [
    { id: 'p1', name: 'Alpha', folders: ['/work/alpha'] },
    { id: 'p2', name: 'Beta', folders: ['/work/beta'] },
  ]
  const index = projectIndex(projects)
  // The waiting chats Needs you lists. Each also keeps its place in its project.
  const waiting = [
    // Waiting by its live status, whatever the poll says: the row's amber.
    { id: 'a', workspace: '/work/alpha', liveStatus: 'waiting', polledStatus: 'idle' },
    // Waiting only by the poll.
    { id: 'b', workspace: '/work/alpha', polledStatus: 'waiting' },
    // Busy is not waiting.
    { id: 'c', workspace: '/work/alpha', liveStatus: 'working', polledStatus: 'waiting' },
    // The live status wins both ways: idle now, though the poll still says waiting.
    { id: 'd', workspace: '/work/alpha', liveStatus: 'idle', polledStatus: 'waiting' },
    // Another project's chat.
    { id: 'e', workspace: '/work/beta', liveStatus: 'waiting' },
    // A chat outside every project names no workspace the index knows.
    { id: 'f', workspace: null, liveStatus: 'waiting' },
  ]
  const counts = waitingProjects(waiting, index)
  assert.equal(counts.get('p1'), 2, 'only a and b are waiting by the rule')
  assert.equal(counts.get('p2'), 1, 'e is beta\'s, and the count lives per project')
  assert.equal(counts.size, 2, 'the project-less waiting chat belongs to no head')
  // The grouping is untouched by the tally.
  const out = sections(projects, [{ id: 'g', workspace: '/work/alpha' }], index)
  assert.equal(out.projects[0].items.length, 1)
  assert.equal(out.projects[0].waiting, undefined, 'sections does not count waiting; the head does')
  // The tally is one pass, and the same row can only be counted once.
  assert.deepEqual([...waitingProjects([waiting[0], waiting[0]], index).values()], [2])
  assert.equal(waitingProjects(undefined, index).size, 0)
  assert.equal(waitingProjects(waiting, null).size, 0)
})
// ---- a folded project still says what runs and what failed inside it ----

test('a folded head rolls up its failed and running chats; an open one leaves them to the rows', () => {
  // Folded, nothing inside can be seen, so a failure or a running turn would
  // hide behind the fold. The head says both, after the tally and the waiting
  // count, and says nothing of a state no chat is in.
  assert.deepEqual(projectLine({ chats: 4, waiting: 1, failed: 1, running: 2 }, { collapsed: true }), [
    { kind: 'chats', text: '4 chats' },
    { kind: 'waiting', text: '1 waiting' },
    { kind: 'failed', text: '1 failed' },
    { kind: 'running', text: '2 running' },
  ])
  assert.deepEqual(projectLine({ chats: 2, failed: 0, running: 1 }, { collapsed: true }), [
    { kind: 'chats', text: '2 chats' },
    { kind: 'running', text: '1 running' },
  ])
  // Open, the rows are on screen: the head keeps to what it said before.
  assert.equal(projectLine({ chats: 4, failed: 1, running: 2 }, { collapsed: false }), null)
})

test('the rollup counts failed and running chats in either vocabulary, and never an away copy', () => {
  const rows = [
    { status: 'failed' },
    { status: 'running' },
    { status: 'working' },
    { status: 'starting' },
    { status: 'idle' },
    { status: 'stopped' },
    // Waiting chats are counted by waitingProjects.
    { status: 'waiting' },
    // A copy whose device is away has no trustworthy status.
    { status: 'failed', offline: true },
    null,
  ]
  assert.deepEqual(heldStates(rows), { failed: 1, running: 3 })
  assert.deepEqual(heldStates([]), { failed: 0, running: 0 })
  assert.deepEqual(heldStates(), { failed: 0, running: 0 })
})

// ---- a worker follows its lead's project ----

// A worker in a worktree runs in a folder no project lists.
const TEAM = [
  { id: 'lead', workspace: '/home/u/website', updatedAt: 5 },
  { id: 'w1', workspace: '/data/worktrees/w-1', parent: 'lead', spawnedAt: 2, updatedAt: 9 },
  { id: 'w2', workspace: '/home/u/website', parent: 'lead', spawnedAt: 1, updatedAt: 6 },
  // A worker's own worker, two worktrees down.
  { id: 'w1a', workspace: '/data/worktrees/w-1a', parent: 'w1', spawnedAt: 3, updatedAt: 7 },
  { id: 'solo', workspace: '/data/worktrees/w-9' },
]

test('a worker in a worktree is grouped in its lead\'s project, not in the flat list', () => {
  const index = projectIndex([P1, P2])
  const rows = followLeads(TEAM, index)
  const out = sections([P1, P2], rows, index)
  assert.deepEqual(out.projects[0].items.map((r) => r.id), ['lead', 'w1', 'w2', 'w1a'])
  assert.deepEqual(out.flat.map((r) => r.id), ['solo'])
  // The folder it really runs in is untouched: only the grouping follows the lead.
  const w1 = rows.find((r) => r.id === 'w1')
  assert.equal(w1.workspace, '/data/worktrees/w-1')
  assert.equal(projectWorkspace(w1), '/home/u/website')
  // Every project rule reads the same placement.
  assert.deepEqual(projectRows(P1, rows).map((r) => r.id), ['lead', 'w1', 'w2', 'w1a'])
  assert.deepEqual(filterProjectRows([P1, P2], rows, '', 'p1').rows.map((r) => r.id), ['lead', 'w1', 'w2', 'w1a'])
  assert.deepEqual([...unreadProjects(rows, new Set(['w1a']), index)], ['p1'])
  assert.deepEqual(orderProjects([P2, P1], rows, { sort: 'recent' }).map((p) => p.id), ['p1', 'p2'])
})

test('it nests under its lead there, oldest first', () => {
  const index = projectIndex([P1, P2])
  const groupOf = (row) => index.get(projectWorkspace(row))
  const nest = nestTeams(followLeads(TEAM, index), groupOf)
  assert.deepEqual(nest.top.map((r) => r.id), ['lead', 'solo'])
  assert.deepEqual(nest.kids.get('lead').map((r) => r.id), ['w2', 'w1'])
  assert.deepEqual(nest.kids.get('w1').map((r) => r.id), ['w1a'])
  // By its folder alone the worktree worker stood outside its lead's project.
  assert.deepEqual(nestTeams(TEAM, groupOf).top.map((r) => r.id), ['lead', 'w1', 'solo'])
})

test('a worker keeps its own project, and a list with nothing to place comes back as it was', () => {
  const index = projectIndex([P1, P2])
  // Its own folder is a project: it belongs there, whatever its lead's is.
  const own = [
    { id: 'lead', workspace: '/home/u/website' },
    { id: 'w', workspace: '/home/u/daemon', parent: 'lead' },
  ]
  assert.equal(followLeads(own, index), own)
  // A lead outside every project gives its worker nothing to follow.
  const loose = [
    { id: 'lead', workspace: '/tmp/scratch' },
    { id: 'w', workspace: '/data/worktrees/w-1', parent: 'lead' },
  ]
  assert.equal(followLeads(loose, index), loose)
  // Neither does a lead that is not on the list, or a link that loops.
  const gone = [{ id: 'w', workspace: '/data/worktrees/w-1', parent: 'archived' }]
  assert.equal(followLeads(gone, index), gone)
  const loop = [
    { id: 'a', workspace: '/x', parent: 'b' },
    { id: 'b', workspace: '/y', parent: 'a' },
  ]
  assert.equal(followLeads(loop, index), loop)
  // A folder on another machine is another folder, even with the same path, and a
  // worker there still belongs to its lead's project.
  const machines = projectIndex([{ id: 'm1', folders: ['/srv/app'], projectMachine: 'one' }])
  const far = [
    { id: 'lead', workspace: '/srv/app', projectMachine: 'one' },
    { id: 'w', workspace: '/wt/1', parent: 'lead', projectMachine: 'one' },
    { id: 'x', workspace: '/wt/2', parent: 'lead', projectMachine: 'two' },
  ]
  const placed = followLeads(far, machines)
  assert.equal(machines.get(projectWorkspace(placed[1]))?.id, 'm1')
  assert.equal(machines.get(projectWorkspace(placed[2]))?.id, 'm1')
  assert.equal(placed[2].projectMachine, 'two')
  // The same from a lead here, whose machine has no name in the list.
  const [, away] = followLeads([
    { id: 'lead', workspace: '/home/u/website', projectMachine: null },
    { id: 'w', workspace: '/home/u/website', parent: 'lead', projectMachine: 'two' },
  ], index)
  assert.equal(index.get(projectWorkspace(away))?.id, P1.id)
  assert.equal(away.projectMachine, 'two')
  assert.equal(followLeads(null, index).length, 0)
})
