// The sidebar's two claims that only its source can show.
//
// Unregistering a project used to act on the first press, on a 22px trash two
// pixels from the project's new-chat button, with no undo anywhere. It now asks
// once through the shared row-confirm rules, which the plugins, MCP and
// endpoint panes already use, so there is one "armed row" rule in the app and
// not a second one here. And registering a folder must not end in a sidebar
// that dropped it: a registered project keeps its row and says, once open, that
// it has no chats yet. The view is JSX, so this reads it rather
// than rendering it, the way the other wiring tests do.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = readFileSync(new URL('./Sidebar.jsx', import.meta.url), 'utf8').replace(/\r\n/g, '\n')
const css = readFileSync(new URL('./sidebar.css', import.meta.url), 'utf8').replace(/\r\n/g, '\n')

test('an empty Pinned section only appears as a drop target for a pinnable chat', () => {
  assert.match(source, /const canDropOnPins = !searching && draggedRow\n/)
  assert.match(source, /\{\(pinned\.length > 0 \|\| canDropOnPins\) && \(\s*<section className="sb-pinned"/)
  assert.match(source, /\{canDropOnPins && \(\s*<span className="sb-pin-drop-label">/)
})

test('with nothing pinned, the place to drop takes no room, so no row moves', () => {
  assert.match(source, /className="sb-pinned" data-over=\{pinned\.length \? undefined : 'true'\}/)
  assert.match(css, /\.sb-pinned\[data-over\] \{[^}]*height: 0;/)
  assert.match(css, /\.sb-pinned\[data-over\] > \.sb-pinned-head \{[^}]*position: absolute;/)
})

test('project actions ask before unregistering', () => {
  assert.ok(
    source.includes("from './row-confirm.js'"),
    'the sidebar uses the shared armed-row rules instead of a private confirm',
  )
  assert.ok(
    source.includes('armRow(current, project.id)'),
    'the first press arms the project',
  )
  assert.ok(
    source.includes('rowIsArmed(armed, project.id)'),
    'the armed project is the one the rules name',
  )
  // The menu button opens actions; it must not also unregister.
  const trash = source.indexOf('className="sb-project-more"')
  assert.ok(trash >= 0, 'project actions have a visible menu button')
  const end = source.indexOf('</button>', trash)
  const handler = source.slice(trash, end)
  assert.equal(
    handler.includes('removeProject('),
    false,
    'the first press must not unregister: only the confirm branch may',
  )
})

test('the confirm is the same spot, and Escape keeps the project', () => {
  const confirm = source.indexOf('className="sb-unregister"')
  assert.ok(confirm >= 0, 'the armed row swaps in the word that acts')
  const end = source.indexOf('</button>', confirm)
  const handler = source.slice(confirm, end)
  assert.ok(handler.includes('Escape'), 'Escape disarms')
  assert.ok(handler.includes('clearRow()'), 'and clears through the shared rule')
  assert.ok(
    handler.includes('removeProject(project.remoteProjectId ?? project.id, project.projectMachine ?? null)'),
    'the second press acts',
  )
  // The confirm takes the keyboard when it replaces the trash, so the keyboard
  // path lands on it rather than at the start of the document. The panes' armed
  // rows do the same through use-armed-row's callback ref.
  assert.ok(handler.includes('autoFocus'), 'the confirm is focused where it appears')
})

test('a registered project with no chats keeps its row and says so', () => {
  // A folded head says how many chats it holds and wears the most pressing
  // state among them; an open one leaves both to its rows. projects.js owns the
  // words. The count holds the workers nested under a lead, so it matches the
  // rows, and waiting chats are among the project's own.
  assert.ok(
    source.includes('const chatCount = pinnedCount + items.reduce((n, row) => n + 1 + teamSize(row), 0)'),
    'the head counts pinned chats and workers too',
  )
  assert.ok(source.includes('{held && ('), 'and draws it only when there is something to say')
  assert.match(source, /className="project-count" aria-hidden="true">\{chatCount > 0 \? chatCount : null\}/, 'a zero is never drawn')
  assert.match(source, /<span className="attention-a11y">\{heldWords\}<\/span>/, 'the words are there for a screen reader')
  assert.match(source, /held\?\.find\(\(part\) => part\.kind !== 'chats'\)\?\.kind/, 'waiting, then failed, then running')
  const empty = source.indexOf('items.length === 0')
  assert.ok(empty >= 0, 'an empty project has its own state')
  const emptyLine = source.slice(empty, source.indexOf('</p>', empty))
  assert.ok(
    emptyLine.includes("'No chats yet'"),
    'and says it in one line rather than reading as an absence',
  )
  // A project whose folder is gone is its own sentence rather than reading as empty:
  // its chats have fallen to the flat list, so "No chats yet" would be the wrong news.
  assert.ok(
    emptyLine.includes("This project's folder is gone"),
    'and a folder-less project says what happened to it',
  )
  assert.match(emptyLine, /relocatedChatsLine\(pinnedCount\)/)
})

test('the generic empty lines yield to a registered project', () => {
  assert.ok(
    source.includes('listRows.length === 0 && grouped.projects.length === 0'),
    'with a project on screen, its own line is the one that speaks',
  )
  assert.ok(
    source.includes('grouped.flat.length === 0 && listRows.length > 0'),
    'and no line talks about chats outside projects when there are no chats at all',
  )
})

test('the local sync icon follows the chat name in the title line', () => {
  const title = source.slice(source.indexOf('className="chat-title-line"'), source.indexOf('{group === PINNED && !row.device'))
  assert.match(title, /<RowTitle row=\{row\} \/><\/span>\s*\{mode === 'local' && row\.synced && \(/)
  assert.match(title, /<Cloud[^>]*className="chat-synced"[^>]*aria-label="Syncs to your devices"/)
})

test('the chat list is one Tab stop, and the arrows walk it', () => {
  // A Tab per row plus a Tab per row's hover archive button put the view's
  // first control 40-odd Tabs away once the list held a few dozen chats, which
  // made the console unusable from the keyboard. One row carries the stop and
  // the arrows move inside the list, the way a listbox behaves.
  assert.match(source, /const \[rovingId, setRovingId\] = useState\(null\)/, 'the roving stop has a home')
  assert.match(source, /const rovingRow = rovingId && order\.includes\(rovingId\) \? rovingId : order\[0\]/)
  assert.match(source, /data-chat-row=\{row\.id\}/, 'a row can be found again after a re-render')
  assert.match(source, /tabIndex=\{rovingRow === row\.id \? 0 : -1\}/, 'exactly one row is in the Tab order')
  assert.match(source, /moveRoving\(row\.id, to\)/, 'the arrows move between rows')
  assert.match(source, /'ArrowDown' \? 1 : e\.key === 'ArrowUp' \? -1/, 'up and down walk the list')
  // The row's actions button is a pointer shortcut: archiving from the
  // keyboard is Mod+Shift+A or the palette's row, and leaving the button in
  // the order would double the cost of every row again.
  assert.match(source, /className="chat-more"[\s\S]{0,220}tabIndex=\{-1\}/, 'the actions button stays out of the Tab order')
  assert.match(source, /aria-keyshortcuts="Shift\+F10"/)
  assert.match(source, /e\.key === 'ContextMenu' \|\| \(e\.shiftKey && e\.key === 'F10'\)[\s\S]{0,140}openChatMenu\(row, e\.currentTarget\)/)
})
test('a row that vanishes under the keyboard hands its place to its neighbour', () => {
  // The roving stop already falls back to the first row; this is the person's
  // place. The effect watches the drawn order and acts only when the row that
  // held the keyboard has gone and focus was dropped to the body - a focus
  // that landed on another control clears the memory instead, so a list nobody
  // has touched never takes the keyboard.
  assert.ok(source.includes("const orderKey = order.join('|')"), 'one effect per order, not per render')
  assert.ok(
    source.includes('if (!held || (order.includes(held) && focusedRowNode.current?.isConnected)) return'),
    'a row that is still mounted is left exactly where it is',
  )
  assert.ok(
    source.includes('if (document.activeElement && document.activeElement !== document.body) {'),
    'a person who moved on is not pulled back',
  )
  assert.ok(source.includes('const at = before.indexOf(held)'), 'the index the row held')
  assert.ok(
    source.includes('order[Math.min(Math.max(at, 0), order.length - 1)]'),
    'the neighbour at the same index, clamped, or the first row',
  )
  assert.ok(
    source.includes('[data-chat-row="${CSS.escape(target)}"]'),
    'and the row that took its place receives the keyboard',
  )
  assert.ok(source.includes('}, [orderKey])'), 'keyed on the order string, not the array')
  assert.ok(source.includes('focusedRow.current = row.id'), 'the row says it holds the keyboard')
})
test('a chat row offers its copies where the copy can work', () => {
  // The rule, the write and the two sentences are chat-markdown.js's, the
  // same module the palette's row reads, so the two ways in cannot drift.
  assert.match(source, /import \{ canCopyChat, chatMarkdown, copiedLine \} from '\.\/chat-markdown\.js'/)
  assert.match(source, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  // Only where there is something to write: a row that answered "nothing to
  // copy" after a press is worse than one that is not offered. The order is
  // the shared list's (chat-menu.test.js).
  const menu = source.slice(source.indexOf('const menuItems = (row, at = null) => {'), source.indexOf('// The Mobile tile'))
  assert.match(menu, /canCopyChat\(chats\?\.\[row\.id\], options\)/, 'gated on the module rule')
  assert.match(menu, /'copy-clean': copyable\(\{ conversationOnly: true \}\) && /)
  assert.match(menu, /copy: copyable\(\) && \{ onSelect: \(\) => copyChat\(row\.id\) \}/)
  // The write is the window's own clipboard, and the answer is the module's
  // sentence, announced in the sidebar's transient line rather than dropped.
  assert.match(source, /navigator\.clipboard\?\.writeText\?\.\(file\.text\)/)
  assert.match(source, /write\.then\(\(\) => setCopyNote\(copiedLine\(file\)\)\)/)
  assert.match(source, /\.catch\(\(err\) => setCopyNote\(errorCopy\(err\)\)\)/)
  assert.match(source, /setCopyNote\('Nothing to copy in this chat\.'\)/)
  assert.match(source, /setCopyNote\('Could not copy: this window has no clipboard\.'\)/)
  assert.match(source, /\{copyNote && \(\s*<div className="chat-undo" role="status">/)
})
test('a row menu keeps the items it opened with', () => {
  // The copy item is gated on the chat's transcript being in this window, and
  // a transcript can arrive while the menu is open. Rebuilding the rows then
  // would insert one in the middle and shift every later index, and the menu
  // moves its highlight by index - so the target would move under the
  // keyboard. The rows are built once, when the menu opens, and kept with it.
  assert.match(source, /items: menuItems\(row, \{ x: e\.clientX, y: e\.clientY \}\)/)
  assert.match(source, /setMenu\(\{/)
  assert.match(source, /x: e\.clientX,/)
  assert.match(source, /y: e\.clientY,/)
  assert.match(source, /items: menuItems\(row, \{ x: e\.clientX, y: e\.clientY \}\),/)
  // More refreshes its shortcut ticks; ordinary row menus keep their snapshot.
  assert.match(source, /items=\{menu\.more \? moreItems\(\) : menu\.organizing \? organizationItems\(menu\.organizing\) : menu\.items\}/, 'only More and organization menus rebuild their items')
  assert.doesNotMatch(source, /menuItems\(menu\.row\)/, 'the open menu never rebuilds its rows')
})
test('a search opens the projects it matches, whatever the person folded', () => {
  // The grouped rows only draw while a project is open, so a folded project
  // would hide the one matching chat from the field the person is typing in.
  assert.ok(
    source.includes('const openedBySearch = useMemo(() => {'),
    'the search decides which projects to open',
  )
  assert.ok(source.includes('filterProjectRows(orderedProjects, rows, query, projectFilter)'))
  assert.ok(source.includes('ids.add(project.id)'), 'the already-filtered projects open during search')
  assert.ok(
    source.includes('const folded = (id) => !!collapsed[id] && !openedBySearch.has(id)'),
    'one rule for folded, used by the head and the keyboard order',
  )
  assert.ok(
    source.includes('if (folded(project.id)) return []'),
    'the arrows walk into a project the search opened, and skip its folded rows',
  )
  assert.match(source, /const isCollapsed = folded\(project\.id\)/, 'the head uses the same rule')
  assert.match(source, /if \(!folded\(project\.id\) && !\(machineHeads && machineFolded\(project\.projectMachine\)\)\) lists\.set/, 'only open lists take placement actions')
})

test('the folded projects are remembered, and stale ids are forgotten', () => {
  assert.ok(source.includes("const COLLAPSED_KEY = 'openremote-collapsed-projects'"))
  assert.ok(source.includes('const [collapsed, setCollapsed] = useState(loadCollapsed)'))
  assert.ok(
    source.includes('if (next[id]) delete next[id]'),
    'a project that was folded open is dropped from the stored map, not stored as false',
  )
  assert.ok(source.includes('storeCollapsed(next)'), 'and the change is written at the press')
  // A stale id cannot fold a project that takes it later.
  assert.ok(source.includes('pruneCollapsedProjects(current, projects, projectsAnswered)'))
  assert.ok(source.includes('storeCollapsed(kept)'))
})
test('a row whose stream is between attempts says reconnecting in its tooltip', () => {
  // The same word the pane header uses, from the one constant, read off the
  // console's per-chat mirror. No dot and no status change: a stopped
  // transcript must not read as an agent still thinking.
  assert.match(source, /import \{ RECONNECTING \} from '\.\/pane-header\.js'/)
  assert.match(source, /\breconnecting\b[^}\n]*\} = useConsole\(\)/)
  assert.match(source, /title=\{reconnecting\?\.\[row\.id\] \? `\$\{row\.title\} - \$\{RECONNECTING\}` : rowTitle\(row, group\)\}/)
})
test('the attention section uses the chat list without reading per-chat decisions', () => {
  assert.match(source, /attention: attentionForSession\(session, live\)/)
  assert.match(source, /<NeedsYouDock count=\{needs\.count\}>\{needs\.chats\.map\(attentionItem\)\}<\/NeedsYouDock>/)
  assert.doesNotMatch(source, /api.decisions\(|missingLines|rememberLine/)
})
test('nothing that happens in the background takes room from the rows', () => {
  // Needs you is a sibling of the list, after it, so it takes its height from
  // the end. The list keeps that height at its end while the dock is away, or
  // one read to the bottom would drop when the last request is answered.
  assert.ok(source.indexOf('<NeedsYouDock') > source.indexOf('</nav>'))
  assert.match(css, /\.sidebar:not\(:has\(> \.sb-needs\)\) > \.sb-list \{\s*padding-bottom: calc\(var\(--space-2\) \+ var\(--sb-dock-height\)\)/)
  assert.match(css, /--sb-dock-height: 34px/)
  // The archive's and the copy's lines lie over the list's end.
  assert.match(css, /\.sb-notes \{[^}]*height: 0;/)
  // The slot is drawn with nothing in it too, so a mark never shortens a name.
  assert.match(source, /if \(!mark\) return <span className="sb-mark" \/>/)
})

test('section buttons are always there, and those of one project wait for the pointer', () => {
  assert.doesNotMatch(css, /\.sb-projects-head:not\(:hover/)
  assert.doesNotMatch(css, /:is\(\.sb-section-add, \.sb-project-organize\) \{\s*opacity: 0/)
  assert.match(css, /\.sb-project-new,\n\.sb-project-more \{[^}]*opacity: 0;[^}]*pointer-events: none;/)
  for (const [, body] of css.matchAll(/[^{}]*\.project-head[^{}]*\{([^{}]*)/g)) {
    assert.doesNotMatch(body, /background: (?!transparent)/, 'a project is a heading and never has a fill')
  }
})

test('a row that can be dragged keeps the cursor of a button until the drag begins', () => {
  assert.doesNotMatch(css, /cursor: (grab|default);/)
  assert.match(css, /\.sidebar:has\(\[data-project-dragging='true'\], \[data-dragging='true'\]\) button \{\s*cursor: grabbing;/)
})

test('a menu of a sidebar button starts at the button and closes when the list scrolls', () => {
  assert.match(source, /<ContextMenu [^>]*anchorAlign="left"/)
  const menu = readFileSync(new URL('./ContextMenu.jsx', import.meta.url), 'utf8')
  assert.match(menu, /\['scroll', \(e\) => \{ if \(anchor && e\.target\.contains\?\.\(anchor\)\) shut\(\) \}, true\]/)
  assert.match(menu, /attached \?\? fitPointerMenu\(/, 'a right-click menu sits at the pointer')
})

test('grouped by App, the projects keep their own folds and a row says which project it is in', () => {
  assert.match(source, /storeCollapsed\(next, APPS_COLLAPSED_KEY\)/)
  assert.match(source, /\{byApp && group && [^\n]*<span className="chat-place pv">/)
  assert.match(source, /grouped\.apps\.flatMap\(\(\{ app \}\) => appFolded\(app\) \? \[\] : appPlans\.get\(app\)\.shown\.flatMap\(walk\)\)/, 'the keyboard walks the sections')
})

test('a filter narrows the lists, never Needs you or a search, and says so', () => {
  assert.match(source, /const filtering = isFiltering\(filter\) && !searching/)
  assert.match(source, /const needs = useMemo\(\(\) => needsYou\(rows\), \[rows\]\)/)
  assert.match(source, /still: !sessionsAnswered \|\| !\(inList\.pointer \|\| inList\.keyboard\)/)
  assert.match(source, /className="sb-filter-line"[\s\S]{0,700}>Clear<\/button>/)
  assert.match(source, /useEffect\(\(\) => \{ storeChatFilter\(chatFilter\) \}, \[chatFilter\]\)/)
  assert.match(css, /\.chat-row\[data-held\][^{]*\{\s*opacity: 0\.55;/)
})

test('New chat and Bots stay while the other tools scroll away under a clean edge', () => {
  const above = source.slice(source.indexOf('<div className="sb-actions">'), source.indexOf('<div className="sb-notes">'))
  assert.match(above, /<SidebarTools [^>]*tools=\{fixed\}/)
  const list = source.slice(source.indexOf('<nav className="sb-list"'))
  assert.match(list, /<SidebarTools [^>]*[\s\S]{0,80}tools=\{scrolling\} more=\{more\}/)
  // Drawn over the rows' last pixel, so it moves nothing when scrolling starts.
  assert.match(source, /toggleAttribute\('data-scrolled', currentTarget\.scrollTop > 0\)/)
  assert.match(css, /\.sb-actions::after \{[^}]*position: absolute;[^}]*opacity: 0;/)
  assert.match(css, /\.sidebar\[data-scrolled\] > \.sb-actions::after \{\s*opacity: 1;/)
})

test('rows sit 31px apart with a mouse, and farther apart under a finger', () => {
  assert.match(css, /\.sidebar \{[^}]*--sb-row-height: 30px;\s*--sb-row-gap: 1px;/)
  assert.match(css, /@media \(hover: none\) \{\s*\.sidebar \{\s*--sb-row-height: 32px;\s*--sb-row-gap: 2px;/)
  assert.match(css, /\.app-frame\.is-mobile \.sidebar \{\s*--sb-row-height: 46px;\s*--sb-row-gap: 2px;/)
})

test('the keyboard shows a cut-off name in full, as the tooltip does for the pointer', () => {
  assert.match(source, /\{\.\.\.cutTitle\.events\}/)
  const hook = readFileSync(new URL('./useCutTitle.jsx', import.meta.url), 'utf8')
  assert.match(hook, /row\.matches\(':focus-visible'\)/)
  assert.match(hook, /name\.scrollWidth/)
})

test('the menu is a few rows that open their choices, and a drag makes one list Manual', () => {
  const menu = source.slice(source.indexOf('const organizationItems = (choices) => {'), source.indexOf('const openedBySearch'))
  const rows = ["label: 'Sort chats by'", "label: 'Sort projects by'", "label: 'Group chats by'", "label: 'Filter by'", "'Expand' : 'Collapse'"].map((text) => menu.indexOf(text))
  assert.ok(rows.every((at, i) => at > (rows[i - 1] ?? 0)), 'chats, projects, groups, filter, folds, in that order')
  assert.match(menu, /byApp \? \{ disabled: true, hint: 'Grouped by App' \}/, 'the project sort says why it is off')
  assert.match(menu, /submenu: choice\(CHAT_SORTS, chatSort\.sort, chooseChatSort\)/)
  assert.match(menu, /many: true, keepOpen: true, checked: filter\[part\]\.includes\(id\)/)
  assert.match(source, /setChatSort\(\(current\) => arrangeByHand\(current, key\)\)/)
  assert.match(source, /useEffect\(\(\) => \{ storeChatSort\(chatSort\) \}, \[chatSort\]\)/, 'and the choice survives a reload')
})

test('a chat row menu offers Move to project, and a refusal keeps the daemon words', () => {
  // The row the menu carries, and the picker the app already has behind it:
  // "No project" first, the current project marked, and the route as the only
  // place a chat's project changes.
  const at = source.indexOf('const menuItems = (row, at = null) => {')
  assert.ok(at >= 0, 'the row menu takes the position the picker opens at')
  // Read through the end of menuItems even as new actions join the menu.
  const end = source.indexOf('\n  }', at)
  assert.ok(end > at, 'the row menu has a closing brace')
  const menu = source.slice(at, end)
  assert.match(menu, /move: \([^\n]*projectsAnswered\) && !paired && !row\.native && \{/)
  assert.match(menu, /setMoving\(\{ row, at \}\)/)
  assert.match(source, /const moveTargets = \(place\) => place\.list/, 'no destinations until the machine answers')
  assert.match(source, /note=\{movingPlace\.note\}/, 'loading or unreachable is explained in the picker')
  assert.match(source, /place\.list\.filter\(\(project\) => !folderless\(project\)\)/, 'a project without a folder is not a destination')
  assert.match(source, /\{ id: 'none', name: 'No project' \}/)
  assert.match(source, /<PickerMenu[\s\S]{0,500}label="Move to project"/)
  // The route has one home now: the console's moveChat, through useMoveChat,
  // which asks first (move-wiring.test.js). A failure is still the daemon's
  // sentence on this list's own status line, not a swallowed one.
  assert.match(source, /useMoveChat\(\{ onNote: setCopyNote \}\)/)
})
