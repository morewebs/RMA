// The sidebar's pin and page rules, and the pins the view draws from them.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

// The module reads and writes localStorage at call time, not at import.
const store = new Map()
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
  clear: () => store.clear(),
}

const {
  CHATS_PAGE,
  SIDEBAR_STYLES,
  sidebarSections,
  CHAT_SORTS,
  PROJECT_PAGE,
  STATUS_FILTERS,
  appSections,
  arrangeByHand,
  arrangeChatRows,
  chatDropIntent,
  chatMark,
  filterIn,
  filterLine,
  followSort,
  holdFiltered,
  isFiltering,
  loadChatFilter,
  loadSidebarStyle,
  loadChatOrders,
  loadChatSort,
  loadPins,
  markLabel,
  matchingIds,
  moreHint,
  nestTeams,
  normalizeFilter,
  ordersForManual,
  pinnedRows,
  planList,
  placePin,
  promptedAt,
  reorderChatRows,
  runTitleParts,
  sortChatRows,
  sortOfList,
  splitPinnedRows,
  storeChatFilter,
  storeSidebarStyle,
  storeChatOrders,
  storeChatSort,
  storePins,
  toggleFilter,
  togglePin,
  withoutBotChats,
} = await import('./sidebar-list.js')

const row = (id, over = {}) => ({ id, title: id, ...over })
const rows = (n, prefix = 'c') => Array.from({ length: n }, (_, i) => row(`${prefix}${i + 1}`))

test('pins leave their project once, in saved order, without pulling unpinned team members along', () => {
  const a = row('a', { workspace: '/one' })
  const b = row('b', { workspace: '/two', parent: 'a' })
  const c = row('c', { workspace: '/one', parent: 'a' })
  assert.deepEqual(splitPinnedRows([a, b, c], ['b', 'waiting', 'a']), { pinned: [b, a], regular: [c] })
})

// ---- the order of a list ----

const ids = (list) => list.map((r) => r.id)
const DATED = [
  row('b', { title: 'Plan 10', createdAt: 20, lastPromptAt: 90, updatedAt: 500 }),
  row('c', { title: 'plan 2', createdAt: 30, updatedAt: 40 }),
  row('a', { title: 'Zebra', createdAt: 10, lastPromptAt: 95, updatedAt: 96 }),
]

test('each sort reads one fact, and none of them reads what a chat does by itself', () => {
  assert.deepEqual(CHAT_SORTS.map(({ label }) => label), ['Newest first', 'Recent activity', 'Name', 'Manual order'])
  assert.deepEqual(ids(sortChatRows(DATED, 'newest')), ['c', 'b', 'a'])
  assert.deepEqual(ids(sortChatRows(DATED, 'recent')), ['a', 'b', 'c'])
  assert.deepEqual(ids(sortChatRows(DATED, 'name')), ['c', 'b', 'a'], 'numbers in a name count as numbers')
  assert.deepEqual(ids(sortChatRows(DATED, 'manual', ['b', 'a', 'c'])), ['b', 'a', 'c'])
  // A turn moves updatedAt, status and unread at every step. No row moves.
  const busy = DATED.map((r, i) => ({ ...r, updatedAt: 9000 - i, status: 'running' }))
  for (const { id } of CHAT_SORTS) {
    const order = id === 'manual' ? ['b', 'a', 'c'] : undefined
    assert.deepEqual(ids(sortChatRows(busy, id, order)), ids(sortChatRows(DATED, id, order)), id)
  }
  assert.deepEqual(ids(DATED), ['b', 'c', 'a'], 'the rows given are left as they were')
})

test('ties break on the id, whatever order the rows arrive in', () => {
  const same = [row('b', { title: 'One' }), row('c', { title: 'One' }), row('a', { title: 'One' })]
  for (const { id } of CHAT_SORTS) {
    assert.deepEqual(ids(sortChatRows(same, id)), ['a', 'b', 'c'], id)
    assert.deepEqual(ids(sortChatRows([...same].reverse(), id)), ['a', 'b', 'c'], id)
  }
})

// ---- what the chats are grouped by ----

test('grouped by App, each App holds its chats from every project, and no chat moves a section', () => {
  const list = [
    row('a', { harness: 'codex', workspace: '/one', updatedAt: 1 }),
    row('b', { harness: 'claude', workspace: '/one', updatedAt: 9 }),
    row('c', { harness: 'codex', workspace: null, updatedAt: 5 }),
    row('d', { workspace: '/two' }),
  ]
  const nameOf = (app) => ({ codex: 'Codex', claude: 'Claude Code' })[app]
  const seen = (rows) => appSections(rows, nameOf).map(({ app, name, items }) => [app, name, ids(items)])
  assert.deepEqual(seen(list), [['claude', 'Claude Code', ['b']], ['codex', 'Codex', ['a', 'c']], ['', 'Other', ['d']]])
  assert.deepEqual(seen(list.map((r) => ({ ...r, updatedAt: 100 - (r.updatedAt ?? 0), status: 'running' }))), seen(list))
  assert.deepEqual(appSections([]), [])
})

test('a worker under an App nests beneath its lead only when both run on it', () => {
  const lead = row('lead', { harness: 'claude' })
  const same = row('same', { harness: 'claude', parent: 'lead', spawnedAt: 1 })
  const other = row('other', { harness: 'codex', parent: 'lead', spawnedAt: 2 })
  const { top, kids } = nestTeams([lead, same, other], (r) => r.harness)
  assert.deepEqual(ids(top), ['lead', 'other'])
  assert.deepEqual(ids(kids.get('lead')), ['same'])
})

test('requests and live turns surface once and return to their pins after completion', () => {
  const request = { id: 'ask', status: 'running', attention: { kind: 'question' } }
  const pin = { id: 'pin', status: 'running', lastPromptAt: 5, updatedAt: 100 }
  const worker = { id: 'worker', status: 'running', lastPromptAt: 8, parent: 'pin' }
  const away = { id: 'away', status: 'running', offline: true }
  const rows = [request, pin, worker, away]
  const pins = ['ask', 'pin']
  assert.deepEqual(sidebarSections(rows, pins, true), { running: [worker, pin], pinned: [], regular: [away] })
  assert.deepEqual(sidebarSections(rows, pins, false), { running: [], pinned: [pin], regular: [worker, away] })
  request.attention = null
  request.status = 'idle'
  pin.status = 'idle'
  assert.deepEqual(sidebarSections(rows, pins, true), { running: [worker], pinned: [request, pin], regular: [away] })
  for (const group of ['waiting', 'running', 'recent']) {
    assert.equal(chatDropIntent({ id: 'a', group }, { id: 'b', group }), null)
  }
})

test('the grouping survives a reload, and an App keeps an order made by hand', () => {
  store.clear()
  assert.equal(loadSidebarStyle(), 'activity')
  store.set('openremote-chat-group', 'project')
  assert.equal(loadSidebarStyle(), 'activity')
  store.set('openremote-chat-group', 'app')
  assert.equal(loadSidebarStyle(), 'app')
  for (const id of ['activity', 'project', 'app']) {
    storeSidebarStyle(id)
    assert.equal(loadSidebarStyle(), id)
  }
  store.set('openremote-sidebar-style', 'machine')
  assert.equal(loadSidebarStyle(), 'activity')
  assert.deepEqual(SIDEBAR_STYLES.map(({ name }) => name), ['Activity', 'Projects', 'Apps'])
  storeChatOrders({ 'local:app:codex': ['b', 'a'], 'local:nonsense': ['a'] })
  assert.deepEqual(loadChatOrders(), { 'local:app:codex': ['b', 'a'] })
})

test('a chat dragged to another App goes nowhere', () => {
  assert.equal(chatDropIntent({ id: 'a', group: 'app:codex' }, { group: 'app:claude', id: 'b', side: 'before' }), null)
  assert.equal(chatDropIntent({ id: 'a', group: 'app:codex' }, { group: 'app:codex', id: 'c', side: 'before' }), 'reorder')
})

// ---- which chats a list shows ----

const MIXED = [
  row('a', { harness: 'codex', status: 'running', executor: 'm1' }),
  row('b', { harness: 'codex', status: 'idle', executor: 'm2' }),
  row('c', { harness: 'claude', status: 'idle', executor: 'm1' }),
  row('d', { harness: 'claude', status: 'waiting', attention: { kind: 'approval' }, executor: 'm2' }),
]
const matching = (filter, unread = new Set(['b', 'c'])) => [...matchingIds(MIXED, normalizeFilter(filter), unread)]

test('a filter takes any choice within a part, and every part at once', () => {
  assert.deepEqual(matching({}), ['a', 'b', 'c', 'd'])
  assert.deepEqual(matching({ status: ['unread'] }), ['b', 'c'])
  assert.deepEqual(matching({ status: ['working'] }), ['a'])
  assert.deepEqual(matching({ status: ['waiting'] }), ['d'])
  assert.deepEqual(matching({ status: ['unread', 'working'] }), ['a', 'b', 'c'])
  assert.deepEqual(matching({ status: ['unread'], apps: ['codex'] }), ['b'])
  assert.deepEqual(matching({ apps: ['codex', 'claude'], machines: ['m2'] }), ['b', 'd'])
  assert.deepEqual(matching({ apps: ['gone'] }), [])
})

test('a filter is kept as it was chosen, repaired, and says itself in words', () => {
  store.clear()
  assert.equal(isFiltering(loadChatFilter()), false)
  let filter = toggleFilter(loadChatFilter(), 'apps', 'codex')
  filter = toggleFilter(filter, 'status', 'working')
  filter = toggleFilter(filter, 'status', 'unread')
  storeChatFilter(filter)
  assert.deepEqual(loadChatFilter(), { status: ['unread', 'working'], apps: ['codex'], machines: [] })
  assert.equal(filterLine(filter, (_part, id) => id.toUpperCase()), 'Unread, Working, CODEX')
  assert.equal(isFiltering(toggleFilter(toggleFilter(toggleFilter(filter, 'apps', 'codex'), 'status', 'working'), 'status', 'unread')), false)
  store.set('openremote-chat-filter', '{"status":["nonsense",4],"apps":"codex"}')
  assert.deepEqual(loadChatFilter(), { status: [], apps: [], machines: [] })
  store.set('openremote-chat-filter', '{')
  assert.equal(isFiltering(loadChatFilter()), false)
  assert.deepEqual(STATUS_FILTERS.map(({ label }) => label), ['Unread', 'Working', 'Needs you'])
})

test('a machine is a choice of Cloud, so Local reads past it and keeps it', () => {
  const filter = normalizeFilter({ apps: ['codex'], machines: ['m1'] })
  assert.deepEqual(filterIn(filter, 'local'), { status: [], apps: ['codex'], machines: [] })
  assert.equal(filterIn(filter, 'cloud'), filter)
})

test('a filtered list lets no row go and takes none in while the person is in it', () => {
  const shown = (held) => [...held.ids].sort()
  const at = (held, matches, over = {}) => holdFiltered(held, { view: 'unread', matches: new Set(matches), ...over })
  let held = at(null, ['a', 'b'])
  assert.deepEqual(shown(held), ['a', 'b'])
  // Read by opening it, or finished in the background: it stays, and the same
  // answer is the same object, so nothing is drawn again.
  assert.equal(at(held, ['b']), held)
  // A new match waits for the pointer and the keyboard to leave.
  assert.equal(at(held, ['a', 'b', 'c'], { still: false }), held)
  held = at(held, ['a', 'b', 'c'])
  assert.deepEqual(shown(held), ['a', 'b', 'c'])
  // Opening a chat keeps it, and lets go of what stopped matching before.
  held = at(held, ['b', 'c'], { active: 'b', still: false })
  assert.deepEqual(shown(held), ['b', 'c'])
  held = at(held, ['c'], { active: 'b' })
  assert.deepEqual(shown(held), ['b', 'c'])
  held = at(held, ['c'], { active: 'c' })
  assert.deepEqual(shown(held), ['c'])
  // Another filter, or Local for Cloud, starts again.
  assert.deepEqual(shown(at(held, ['d'], { view: 'codex' })), ['d'])
})

test('the name of a run splits before when it ran, and other names stay whole', () => {
  assert.deepEqual(runTitleParts('Failing tests - Dec 24, 6:00 PM'), { head: 'Failing tests', end: ' - Dec 24, 6:00 PM' })
  assert.deepEqual(runTitleParts('Build - nightly - Dec 24, 6:00 PM'), { head: 'Build - nightly', end: ' - Dec 24, 6:00 PM' })
  assert.equal(runTitleParts('Renamed by hand'), null)
  assert.equal(runTitleParts(null), null)
})

test('recent activity is the last message the user sent, then the creation time, then the last change', () => {
  assert.equal(promptedAt({ lastPromptAt: 3, createdAt: 2, updatedAt: 9 }), 3)
  assert.equal(promptedAt({ lastPromptAt: null, createdAt: 2, updatedAt: 9 }), 2)
  assert.equal(promptedAt({ updatedAt: 9 }), 9)
  assert.equal(promptedAt(null), 0)
})

test('a new chat goes first in a Manual list, where Show N more cannot hide it', () => {
  const list = [...DATED, row('old', { createdAt: 5 }), row('new', { createdAt: 60 })]
  assert.deepEqual(ids(sortChatRows(list, 'manual', ['b', 'c', 'a'])), ['new', 'old', 'b', 'c', 'a'])
})

test('the lists dragged before there was a sort stay as they were dragged', () => {
  store.clear()
  const orders = { 'local:flat': ['a'], 'local:project:one': ['b'] }
  const first = loadChatSort(orders)
  assert.deepEqual(first, { sort: 'newest', manual: ['local:flat', 'local:project:one'] })
  assert.equal(sortOfList(first, 'local:flat'), 'manual')
  assert.equal(sortOfList(first, 'local:project:two'), 'newest')
  // Once a choice is stored it is the answer, whatever orders are kept.
  storeChatSort({ sort: 'name', manual: [] })
  assert.deepEqual(loadChatSort(orders), { sort: 'name', manual: [] })
  store.set('openremote-chat-sort', '{"sort":"updated","manual":[]}')
  assert.equal(loadChatSort({}).sort, 'newest')
  store.set('openremote-chat-sort', '{"sort":"recent","manual":["local:flat","local:flat",4,"nowhere"]}')
  assert.deepEqual(loadChatSort({}), { sort: 'recent', manual: ['local:flat'] })
  store.clear()
})

test('a drag makes one list Manual and leaves the others on the shared sort', () => {
  const shared = { sort: 'newest', manual: [] }
  const dragged = arrangeByHand(shared, 'local:flat')
  assert.deepEqual(dragged, { sort: 'newest', manual: ['local:flat'] })
  assert.equal(arrangeByHand(dragged, 'local:flat'), dragged)
  assert.deepEqual(followSort(dragged, 'local:flat'), shared)
  assert.equal(followSort(shared, 'local:flat'), shared)
  const all = { sort: 'manual', manual: [] }
  assert.equal(arrangeByHand(all, 'local:flat'), all)
})

test('choosing Manual keeps every list in the order it is seen in', () => {
  const kept = { 'local:flat': ['x', 'y'] }
  const next = ordersForManual(kept, { 'local:flat': ['y', 'x'], 'local:project:one': ['b', 'a'], 'local:project:two': [] })
  assert.deepEqual(next, { 'local:flat': ['x', 'y'], 'local:project:one': ['b', 'a'] })
  assert.deepEqual(kept, { 'local:flat': ['x', 'y'] })
})

test('workers stay oldest first, and two started together keep one order', () => {
  const team = [row('lead'), row('w3', { parent: 'lead', spawnedAt: 2 }), row('w2', { parent: 'lead', spawnedAt: 1 }), row('w1', { parent: 'lead', spawnedAt: 1 })]
  assert.deepEqual(ids(nestTeams(team).kids.get('lead')), ['w1', 'w2', 'w3'])
})

// ---- a bot's chats ----

test('a bot chat leaves the lists, and only once the shell can open it in Bots', () => {
  const list = [row('mine', { botId: null }), row('bot', { botId: 'b1' }), row('helper', { parent: 'mine' })]
  assert.deepEqual(ids(withoutBotChats(list)), ['mine', 'helper'])
  assert.deepEqual(withoutBotChats(null), [])
  const sidebar = readFileSync(new URL('./Sidebar.jsx', import.meta.url), 'utf8')
  assert.match(sidebar, /onOpenBotChat \? withoutBotChats\(rows\) : rows/)
  assert.match(sidebar, /botId: ownerBot\(session, byId\)/, 'a worker belongs to the bot of its lead')
  assert.match(sidebar, /needsYou\(rows\)/, 'Needs you still finds them')
  assert.match(sidebar, /searching \? everywhere : \{ \.\.\.everywhere, rows: listRows \}/, 'and so does search')
  assert.match(sidebar, /row\.botId && onOpenBotChat \? onOpenBotChat\(row\.botId, row\.id\) : onSelect\(row\.id\)/)
})

// ---- the status slot ----

test('a row wears one mark, the most pressing fact about it', () => {
  const asks = row('asks', { status: 'running', attention: { kind: 'approval' } })
  const failed = row('failed', { status: 'failed', attention: null })
  const runs = row('runs', { status: 'working', attention: null })
  const rests = row('rests', { status: 'idle', attention: null })
  assert.equal(chatMark([rests]), null)
  assert.equal(chatMark([rests], true), 'unread')
  assert.equal(chatMark([runs], true), 'running')
  assert.equal(chatMark([failed], true), 'failed')
  assert.equal(chatMark([asks], true), 'waiting')
  // A lead speaks for its workers too.
  assert.equal(chatMark([rests, runs, failed]), 'failed')
  assert.equal(chatMark([rests, failed, asks]), 'waiting')
  // An away copy's last status is stale, and an answered question is a turn.
  assert.equal(chatMark([{ ...failed, offline: true }]), null)
  assert.equal(chatMark([row('answered', { status: 'waiting', attention: null })]), 'running')
  assert.equal(markLabel('waiting'), 'Needs you')
  assert.equal(markLabel(null), null)
})

test('manual order survives new activity, new chats and rows temporarily missing from the list', () => {
  const natural = ['a', 'b', 'c'].map(id => row(id))
  const order = reorderChatRows([], natural, 'c', 'a', 'before')
  assert.deepEqual(order, ['c', 'a', 'b'])
  const now = [row('new'), row('b'), row('a')]
  const updated = reorderChatRows(order, now, 'b', 'a', 'before')
  assert.deepEqual(updated, ['new', 'c', 'b', 'a'])
  assert.deepEqual(arrangeChatRows([row('a'), row('b'), row('newer'), row('c'), row('new')], updated).map(r => r.id),
    ['newer', 'new', 'c', 'b', 'a'])
  assert.equal(reorderChatRows(order, natural, 'a', 'b', 'before'), order)
  assert.equal(reorderChatRows(order, natural, 'b', 'not-here', 'after'), order)
  assert.equal(reorderChatRows(order, natural, 'not-here', 'b', 'after'), order)
  assert.equal(reorderChatRows(order, natural, 'a', 'b', 'invalid'), order)
})

test('the pin shelf inserts and reorders by ID without changing the order of other pins', () => {
  const original = ['a', 'missing', 'c']
  assert.deepEqual(placePin(original, 'b', 'c', 'before'), ['a', 'missing', 'b', 'c'])
  assert.deepEqual(placePin(original, 'c', 'a', 'before'), ['c', 'a', 'missing'])
  assert.deepEqual(placePin(original, 'b'), ['b', 'a', 'missing', 'c'])
  assert.equal(placePin(original, 'a', 'c', 'invalid'), original)
  assert.equal(placePin(original, 'a', 'a', 'after'), original)
  assert.equal(placePin(original, 'a', 'stale', 'after'), original)
})

test('row drops only arrange a single list or place a pin, never reassign a project', () => {
  const project = { id: 'a', group: 'project:one' }
  const after = { id: 'b', group: 'project:one', side: 'after' }
  const shelf = { group: 'pinned' }
  assert.equal(chatDropIntent(project, after), 'reorder')
  assert.equal(chatDropIntent(project, { ...after, group: 'flat' }), null)
  assert.equal(chatDropIntent(project, { ...after, group: 'project:two' }), null)
  assert.equal(chatDropIntent(project, { ...after, id: 'a' }), null)
  assert.equal(chatDropIntent({ ...project, group: null }, after), null)
  assert.equal(chatDropIntent(project, after, true), null)
  assert.equal(chatDropIntent(project, shelf), 'pin')
  assert.equal(chatDropIntent({ id: 'worker', group: null }, shelf), 'pin')
  assert.equal(chatDropIntent({ id: 'pin', group: 'pinned' }, after), null)
  assert.equal(chatDropIntent({ id: 'pin', group: 'pinned' }, shelf), 'pin')
})

test('manual order round trips independently for each view and list; invalid storage is ignored', () => {
  storeChatOrders({ 'local:flat': ['a', 'a', null, ''], 'cloud:project:one': ['b'], 'local:project:two': [] })
  assert.deepEqual(loadChatOrders(), { 'local:flat': ['a'], 'cloud:project:one': ['b'] })
  store.set('openremote-chat-order', '{invalid json')
  assert.deepEqual(loadChatOrders(), {})
  store.set('openremote-chat-order', '{"__proto__":["a"],"local:project:one":["b"]}')
  assert.deepEqual(loadChatOrders(), { 'local:project:one': ['b'] })
})

test('a pin goes to the front, unpinning takes it out, and pins keep that order', () => {
  let pins = []
  pins = togglePin(pins, 'a')
  pins = togglePin(pins, 'b')
  pins = togglePin(pins, 'c')
  // Newest pin first, the order a person pinned them in.
  assert.deepEqual(pins, ['c', 'b', 'a'])
  pins = togglePin(pins, 'b')
  assert.deepEqual(pins, ['c', 'a'])
  // No id is no change: the same list comes back, so the caller can skip a write.
  assert.equal(togglePin(pins, ''), pins)
  assert.equal(togglePin(pins, null), pins)
  // The pins round-trip through this device's own key, repaired.
  storePins(pins)
  assert.deepEqual(loadPins(), ['c', 'a'])
  storePins(['a', 'a', 7, null, 'b'])
  assert.deepEqual(loadPins(), ['a', 'b'])
})

test('pinned chats do not take up space in the regular page', () => {
  const items = rows(7)
  const selected = splitPinnedRows(items, ['c5', 'c2'])
  const plan = planList(selected.regular)
  assert.deepEqual(selected.pinned.map((r) => r.id), ['c5', 'c2'])
  assert.deepEqual(plan.shown.map((r) => r.id), ['c1', 'c3', 'c4', 'c6', 'c7'])
})

test('a pin whose chat is gone is skipped, and a moved chat keeps its pin', () => {
  const listA = [row('a1'), row('a2')]
  const listB = [row('b1'), row('b2')]
  const pins = ['a2', 'deleted']
  // Deleted: no row, no empty row.
  assert.deepEqual(pinnedRows(listA, pins).map((r) => r.id), ['a2'])
  // Moved: the group's own rows decide, so the pin shows where the chat is now.
  assert.deepEqual(splitPinnedRows(listA, pins).pinned.map((r) => r.id), ['a2'])
  assert.deepEqual(splitPinnedRows(listB, pins).pinned, [])
  assert.deepEqual(splitPinnedRows([row('a2', { workspace: '/new' }), row('x')], pins).pinned, [row('a2', { workspace: '/new' })])
})

test('a pinned chat that is also the open one is drawn once, at the top', () => {
  const { pinned, regular } = splitPinnedRows(rows(6), ['c1'])
  const plan = planList(regular, { keep: (r) => r.id === 'c1' })
  assert.deepEqual(pinned.map((r) => r.id), ['c1'])
  assert.equal(plan.shown.some((r) => r.id === 'c1'), false)
  assert.equal([...pinned, ...plan.shown].filter((r) => r.id === 'c1').length, 1)
})

test('the page holds five per project and fifteen for the flat list, and Show more reveals the rest', () => {
  assert.equal(PROJECT_PAGE, 5)
  assert.equal(CHATS_PAGE, 15)
  const plan = planList(rows(9))
  assert.equal(plan.shown.length, PROJECT_PAGE)
  assert.equal(plan.next, 9 - PROJECT_PAGE)
  // One press shows the rest of that list, not one more page of it.
  const more = planList(rows(9), { expanded: true })
  assert.equal(more.shown.length, 9)
  assert.deepEqual(more.next, 0)
  // The flat list's own page.
  const flat = planList(rows(40), { page: CHATS_PAGE })
  assert.equal(flat.shown.length, CHATS_PAGE)
  // The open chat stays in view wherever it sits, and the count is what is
  // actually left out.
  const late = planList(rows(9), { keep: (r) => r.id === 'c9' })
  assert.equal(late.shown.length, PROJECT_PAGE + 1)
  assert.equal(late.next, 3)
})

test('the sidebar draws pins, the Show more line and the menu items from these rules', () => {
  const sidebar = readFileSync(new URL('./Sidebar.jsx', import.meta.url), 'utf8')
  const css = readFileSync(new URL('./sidebar.css', import.meta.url), 'utf8')
  assert.match(sidebar, /from '\.\/sidebar-list\.js'/)
  assert.match(sidebar, /const \[pins, setPins\] = useState\(loadPins\)|useState\(\(\) => loadPins\(\)\)/)
  assert.match(sidebar, /planList\(sortChatRows\(items, sortOfList\(chatSort, key\), chatOrders\[key\]\)/)
  assert.match(sidebar, /planFor\('flat', 'flat', grouped\.flat/)
  assert.match(sidebar, /sidebarSections\(listed, pins, activity\)/)
  assert.match(sidebar, /aria-label="Pinned chats"/)
  assert.match(sidebar, /pinned\.map\(\(row\) => chatRow\(row, PINNED\)\)/)
  // The line is drawn only while something is left out, and names it.
  assert.match(sidebar, /Show \{plan\.next\} more/)
  assert.match(sidebar, /moreLine\(project\.id, plan\)/)
  assert.match(sidebar, /moreLine\(activity \? 'recent' : 'flat', flatPlan\)/)
  // The pin is in the row's own menu. A pinned row is only ever drawn under the
  // Pinned heading, which says it.
  assert.match(sidebar, /label: pinned \? 'Unpin' : 'Pin'/)
})

// ---- what "Show N more" leaves out ----

test('the page names the rows it leaves out, so a hint can say what they are up to', () => {
  const list = rows(8)
  const plan = planList(splitPinnedRows(list, ['c1']).regular, { keep: (r) => r.id === 'c8' })
  // c1 is pinned, c2..c6 the page, c8 kept: c7 alone is out of sight.
  assert.deepEqual(plan.hidden.map((r) => r.id), ['c7'])
  assert.equal(plan.next, plan.hidden.length)
  assert.deepEqual(planList(list, { expanded: true }).hidden, [])
})

test('"Show N more" hints at a failure or a running turn among what it leaves out', () => {
  // Ported from br-sidebar b941184's dot on the line, in main's words: a long
  // list never hides a failure behind the page.
  assert.deepEqual(moreHint([{ status: 'failed' }, { status: 'working' }, { status: 'idle' }, { status: 'running' }]), [
    { kind: 'failed', text: '1 failed' },
    { kind: 'running', text: '2 running' },
  ])
  assert.deepEqual(moreHint([{ status: 'starting' }]), [{ kind: 'running', text: '1 running' }])
  // A waiting chat keeps its place, so the page can leave one out too.
  assert.deepEqual(moreHint([{ status: 'idle', attention: { kind: 'question' } }, { status: 'failed', attention: null }]), [
    { kind: 'waiting', text: '1 waiting' },
    { kind: 'failed', text: '1 failed' },
  ])
  // Nothing to say, or an away copy's stale status: no hint at all.
  assert.equal(moreHint([{ status: 'idle' }, { status: 'stopped' }]), null)
  assert.equal(moreHint([{ status: 'failed', offline: true }]), null)
  assert.equal(moreHint([]), null)
})

test('the sidebar draws the hint, and the quiet unread step, on both Show more lines', () => {
  const sidebar = readFileSync(new URL('./Sidebar.jsx', import.meta.url), 'utf8')
  const css = readFileSync(new URL('./sidebar.css', import.meta.url), 'utf8')
  const at = sidebar.indexOf('const moreLine = (key, plan) => {')
  assert.ok(at > 0, 'one line, drawn for a project and for the flat list')
  const line = sidebar.slice(at, at + 1600)
  assert.match(line, /const hint = moreHint\(plan\.hidden\.flatMap\(withTeam\)\)/)
  assert.match(line, /data-unread=\{listHasUnread\(plan\.hidden, unread\) \? 'true' : undefined\}/)
  assert.match(line, /className="sb-more-hint"/)
  assert.match(line, /part\.kind === 'failed' \? ' is-failed' : ''/)
  assert.match(css, /\.sb-more\[data-unread='true'\]/)
  assert.match(css, /\.sb-more-hint \{/)
})

test('a chat that holds a message that was not sent wears a mark, under a question and a failure', () => {
  assert.equal(chatMark([{ status: 'idle' }], true, true), 'unsent')
  assert.equal(chatMark([{ status: 'running' }], false, true), 'unsent')
  assert.equal(chatMark([{ status: 'failed' }], false, true), 'failed')
  assert.equal(markLabel('unsent'), 'Message not sent')
})
