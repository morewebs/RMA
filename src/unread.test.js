// Since you last looked: the record per chat, what counts as moved, the
// quiet mark's rules, and the sidebar wiring that applies them. The unit
// half runs on plain objects; the wiring half reads the two source files,
// the style this repo uses for a surface with no renderer.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const store = new Map()
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
  clear: () => store.clear(),
}

const {
  SEEN_CAP,
  activityAt,
  isBusy,
  isUnread,
  listHasUnread,
  loadSeen,
  markSeen,
  normalizeSeen,
  recordSeen,
  seedSeen,
  storeSeen,
  unreadIds,
} = await import('./unread.js')
const { STATUSES, displayWord, isBusy: statusIsBusy } = await import('./status-words.js')

const row = (over = {}) => ({ id: 'chat-1', status: 'idle', updatedAt: 200, ...over })

test('a chat that moved after the last look is unread; one that did not is not', () => {
  assert.equal(isUnread({ 'chat-1': 100 }, row()), true)
  assert.equal(isUnread({ 'chat-1': 200 }, row()), false)
  assert.equal(isUnread({ 'chat-1': 300 }, row()), false)
})

test('a chat with no record is not marked: first sight is not news', () => {
  assert.equal(isUnread({}, row()), false)
  assert.equal(isUnread({ 'chat-1': undefined }, row()), false)
})

test('a chat mid-turn is not marked: nothing has arrived to read yet', () => {
  // The busy rule is status-words.js, which answers the same for the sidebar's
  // `running` and the daemon's `working`: this walks all six statuses in both
  // vocabularies and proves the row follows it exactly.
  for (const status of STATUSES) {
    const busy = statusIsBusy(status)
    assert.equal(isBusy(row({ status })), busy, status)
    assert.equal(isBusy(row({ status: displayWord(status) })), busy, `${status} as its display word`)
    if (busy) assert.equal(isUnread({ 'chat-1': 1 }, row({ status })), false, `${status} is mid-turn`)
  }
  // A waiting harness has produced the thing to read, and a failed turn is
  // news too: both mark when they moved.
  assert.equal(isUnread({ 'chat-1': 1 }, row({ status: 'waiting' })), true)
  assert.equal(isUnread({ 'chat-1': 1 }, row({ status: 'failed' })), true)
})

test('the polled status counts too, when the live one is not there', () => {
  assert.equal(isUnread({ 'chat-1': 1 }, row({ status: undefined, polledStatus: 'running' })), false)
  assert.equal(isUnread({ 'chat-1': 1 }, row({ status: undefined, polledStatus: 'waiting' })), true)
})

test('a poll-only mid-turn chat is not marked, though the sidebar calls a missing live status idle', () => {
  // The row Sidebar.jsx actually builds: liveStatus null until the chat has a
  // record, status that null filled in as 'idle', and the poll's own word for
  // what the harness is doing. Reading status before the poll sees 'idle' and
  // marks a turn that has not finished, on the first paint after a load.
  const working = row({ liveStatus: null, status: 'idle', polledStatus: 'running', updatedAt: 200 })
  assert.equal(isBusy(working), true, 'the poll says the harness is mid-turn')
  assert.equal(isUnread({ 'chat-1': 1 }, working), false, 'so nothing has arrived to read yet')
  // The same row, waiting: the question has arrived, so the move marks.
  const waiting = row({ liveStatus: null, status: 'idle', polledStatus: 'waiting', updatedAt: 200 })
  assert.equal(isBusy(waiting), false)
  assert.equal(isUnread({ 'chat-1': 1 }, waiting), true)
})

test('a row with no activity stamp, or no id, is never marked', () => {
  assert.equal(isUnread({ 'chat-1': 1 }, row({ updatedAt: 0 })), false)
  assert.equal(isUnread({ 'chat-1': 1 }, row({ updatedAt: undefined })), false)
  assert.equal(isUnread({ 'chat-1': 1 }, row({ id: null })), false)
  assert.equal(activityAt({ updatedAt: 'later' }), 0)
})

test('first sight seeds a record, and only for chats that have none', () => {
  const first = seedSeen({}, [row({ id: 'a', updatedAt: 500 }), row({ id: 'b', updatedAt: 700 })])
  assert.deepEqual(first, { a: 500, b: 700 })
  // An existing record is not touched: that is the whole point of a record.
  const kept = seedSeen({ a: 100 }, [row({ id: 'a', updatedAt: 500 })])
  assert.deepEqual(kept, { a: 100 })
  // Nothing to add returns the same map, so the caller can skip a write.
  const seen = { a: 100 }
  assert.equal(seedSeen(seen, [row({ id: 'a', updatedAt: 500 })]), seen)
})

test('seeding a backlog leaves nothing unread', () => {
  const rows = [row({ id: 'a', updatedAt: 10 }), row({ id: 'b', updatedAt: 20 })]
  const seen = seedSeen({}, rows)
  assert.equal(unreadIds(seen, rows).size, 0)
  // ...and the same rows moving afterwards are unread.
  const moved = [row({ id: 'a', updatedAt: 11 }), row({ id: 'b', updatedAt: 20 })]
  assert.deepEqual([...unreadIds(seen, moved)], ['a'])
})

test('a look records the stamp it showed and never moves it backwards', () => {
  const one = recordSeen({}, 'chat-1', 200)
  assert.deepEqual(one, { 'chat-1': 200 })
  assert.equal(recordSeen(one, 'chat-1', 100), one, 'a stale window cannot un-read')
  assert.equal(recordSeen(one, 'chat-1', 200), one, 'nothing new, nothing written')
  assert.deepEqual(recordSeen(one, 'chat-1', 300), { 'chat-1': 300 })
  assert.equal(recordSeen(one, null, 300), one)
  assert.equal(recordSeen(one, 'chat-1', Number.NaN), one)
})

test('a chat deleted and recreated reads as new: its record belonged to the old id', () => {
  const seen = { 'chat-old': 1000 }
  const recreated = row({ id: 'chat-new', updatedAt: 1000 })
  assert.equal(isUnread(seen, recreated), false)
  assert.deepEqual(seedSeen(seen, [recreated]), { 'chat-old': 1000, 'chat-new': 1000 })
})

test('a damaged stored value reads as no records and never throws', () => {
  for (const raw of ['{not json', '["a"]', '"a string"', '42', 'null']) {
    localStorage.clear()
    localStorage.setItem('openremote-chat-seen', raw)
    assert.deepEqual(loadSeen(), {}, raw)
  }
})

test('stored junk entries are dropped and the newest keep their place', () => {
  assert.deepEqual(normalizeSeen({ a: 1, b: 'soon', c: Number.NaN, d: -5, e: 0, '': 9 }), { a: 1 })
  const many = Object.fromEntries(Array.from({ length: SEEN_CAP + 5 }, (_, i) => [`c${i}`, i + 1]))
  const kept = normalizeSeen(many)
  assert.equal(Object.keys(kept).length, SEEN_CAP)
  assert.ok(kept[`c${SEEN_CAP + 4}`], 'the newest stamp is kept')
  assert.equal(kept.c0, undefined, 'the oldest is the one dropped')
})

test('the records round-trip through their own key', () => {
  localStorage.clear()
  const seen = storeSeen({ 'chat-1': 1234 })
  assert.deepEqual(seen, { 'chat-1': 1234 })
  assert.ok(localStorage.getItem('openremote-chat-seen'))
  assert.deepEqual(loadSeen(), { 'chat-1': 1234 })
})

test('a list says it holds something unread, without a count', () => {
  const unread = new Set(['b'])
  assert.equal(listHasUnread([row({ id: 'a' }), row({ id: 'b' })], unread), true)
  assert.equal(listHasUnread([row({ id: 'a' })], unread), false)
  assert.equal(listHasUnread([], unread), false)
  assert.equal(listHasUnread(null, unread), false)
  assert.equal(listHasUnread([row({ id: 'b' })], null), false)
})

test('a chat can be marked by hand, and the mark goes both ways', () => {
  const at = 2000
  // Marked read: the record is the activity that was on screen, so the row is
  // not drawn unread any more.
  const read = markSeen({ 'chat-1': 1000 }, 'chat-1', at, 'read')
  assert.deepEqual(read, { 'chat-1': at })
  assert.equal(isUnread(read, row({ id: 'chat-1', updatedAt: at })), false)
  // Marked unread: the record sits under the activity, so the row reads as
  // moved even though nothing arrived.
  const unread = markSeen(read, 'chat-1', at, 'unread')
  assert.deepEqual(unread, { 'chat-1': at - 1 })
  assert.equal(isUnread(unread, row({ id: 'chat-1', updatedAt: at })), true)
  // And back again: the manual mark is not one-way.
  const again = markSeen(unread, 'chat-1', at, 'read')
  assert.deepEqual(again, { 'chat-1': at })
  assert.equal(isUnread(again, row({ id: 'chat-1', updatedAt: at })), false)
})

test('a manual mark leaves every other chat alone, and survives unknown input', () => {
  const seen = { 'chat-1': 1000, 'chat-2': 500, 'chat-3': 900 }
  assert.deepEqual(markSeen(seen, 'chat-1', 2000, 'read'), { 'chat-1': 2000, 'chat-3': 900, 'chat-2': 500 })
  // already under the activity: it reads unread, and a second mark is not a
  // change, so the caller keeps the same map and skips its write.
  assert.equal(markSeen(seen, 'chat-1', 2000, 'unread'), seen)
  assert.deepEqual(markSeen({ 'chat-1': 2000 }, 'chat-1', 2000, 'unread'), { 'chat-1': 1999 })
  // An unknown chat gets a record: the person asked for the mark, and a chat
  // with no record would otherwise be silently not marked.
  assert.deepEqual(markSeen(seen, 'chat-new', 2000, 'unread'), {
    'chat-new': 1999,
    'chat-1': 1000,
    'chat-3': 900,
    'chat-2': 500,
  })
  // A null map, a missing id, a stamp that is not one, and a direction that is
  // neither: the map comes back as it was, never a throw.
  assert.deepEqual(markSeen(null, 'chat-1', 2000, 'read'), { 'chat-1': 2000 })
  assert.deepEqual(markSeen(null, 'chat-1', 2000, 'unread'), { 'chat-1': 1999 })
  assert.deepEqual(markSeen(seen, '', 2000, 'read'), seen)
  assert.deepEqual(markSeen(seen, 'chat-1', 0, 'unread'), seen)
  assert.deepEqual(markSeen(seen, 'chat-1', Number.NaN, 'unread'), seen)
  assert.deepEqual(markSeen(seen, 'chat-1', 2000, 'sideways'), seen)
})

// ---- the sidebar wiring ----

const sidebar = readFileSync(new URL('./Sidebar.jsx', import.meta.url), 'utf8')
const css = readFileSync(new URL('./sidebar.css', import.meta.url), 'utf8')

test('the sidebar reads and writes the records through the module', () => {
  assert.match(sidebar, /from '\.\/unread\.js'/)
  assert.match(sidebar, /useState\(\(\) => loadSeen\(\)\)/)
  assert.match(sidebar, /remember\(seedSeen\(seenRef\.current, rows\)\)/)
  assert.match(sidebar, /remember\(recordSeen\(seenRef\.current, row\.id, row\.updatedAt\)\)/)
})

test('looking at a chat marks it read only while the window is being looked at', () => {
  assert.match(sidebar, /if \(!watched \|\| !active\) return/)
  assert.match(sidebar, /const unread = useMemo\(\(\) => unreadIds\(seen, rows\), \[seen, rows\]\)/)
})

test('a chat own menu marks it read or unread, by the state it is drawn in', () => {
  // The rule the menu calls is the module's, and the label is the state's: a
  // chat with a quiet mark offers to clear it, a read one offers to bring it
  // back. The item sits beside Open, because it is a look-level action.
  assert.match(sidebar, /label: unread\.has\(row\.id\) \? 'Mark as read' : 'Mark as unread'/)
  assert.match(
    sidebar,
    /remember\(markSeen\(seenRef\.current, row\.id, row\.updatedAt, unread\.has\(row\.id\) \? 'read' : 'unread'\)\)/,
  )
  assert.ok(
    sidebar.indexOf("label: 'Open'") < sidebar.indexOf("label: unread.has(row.id) ? 'Mark as read'"),
    'the mark sits after Open',
  )
  assert.ok(
    sidebar.indexOf("label: unread.has(row.id) ? 'Mark as read'") < sidebar.indexOf('aroundMenu(before, chatMenuItems('),
    'and before the menu every place shares',
  )
})

test('the mark is on the row, and the list heads carry their own', () => {
  assert.match(sidebar, /data-unread=\{unread\.has\(row\.id\) \? 'true' : undefined\}/)
  assert.match(sidebar, /data-unread=\{unreadIn\.has\(project\.id\) \? 'true' : undefined\}/)
  assert.match(sidebar, /data-unread=\{listHasUnread\(grouped\.flat, unread\) \? 'true' : undefined\}/)
})

test('ordering never consults the mark', () => {
  // The lists are ordered by the sort the user chose (sidebar-list.test.js),
  // and never by updatedAt, which every event of a turn moves.
  assert.match(sidebar, /sortChatRows\(items, sortOfList\(chatSort, key\), chatOrders\[key\]\)/)
  assert.doesNotMatch(sidebar, /\.sort\([^\n]*updatedAt/)
  assert.doesNotMatch(sidebar, /\.sort\([\s\S]{0,160}unread/)
  assert.doesNotMatch(sidebar, /unread[^)]*\.sort\(/)
})

test('an unread row has a brighter name and a dot, never a fill, and waiting keeps the amber dot', () => {
  // With a fill on every unread row, several rows looked selected at once.
  assert.match(css, /\.chat-row\[data-unread='true'\] \.chat-title \{\s*color: var\(--text-1\);\s*\}/)
  assert.doesNotMatch(css, /\.chat-row\[data-unread='true'\] \{/)
  assert.match(css, /\.sb-mark > i \{\s*width: 6px;\s*height: 6px;/)
  assert.match(css, /\.sb-mark\[data-mark='waiting'\] > i \{[^}]*background: var\(--attention\)/)
  assert.match(sidebar, /<StatusMark mark=\{chatMark\([^\n]*unread\.has\(row\.id\), unsent\.has\(row\.id\)\)\} \/>/)
  // Waiting uses the same attention color as a pending decision in chat.
  assert.match(css, /\.dot--waiting \{\s*\r?\n\s*background: var\(--attention\)/)
  // And the list mark is a text tier, not a colour.
  assert.match(css, /\.project-head\[data-unread='true'\][\s\S]{0,120}color: var\(--text-1\)/)
})
