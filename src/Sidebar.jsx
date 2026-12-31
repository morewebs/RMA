import SearchResetButton from './SearchResetButton.jsx'
import MotionFold from './MotionFold.jsx'
import { followSelection, rowPositions, settleRows } from './surface-motion.js'
import ComponentBoundary, { RenderPart } from './ComponentBoundary.jsx'
import { cloneElement, Fragment, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowSquareOut,
  ArrowUp,
  ArrowsDownUp,
  ArrowsInLineVertical,
  ArrowsOutLineVertical,
  CaretDown,
  ChatCircle,
  CheckCircle,
  Circle,
  ClockCounterClockwise,
  Cloud,
  Copy,
  Desktop,
  DotsThree,
  FolderOpen,
  FolderPlus,
  FolderSimple,
  FunnelSimple,
  House,
  PushPin,
  PushPinSlash,
  MagnifyingGlass,
  Plus,
  SlidersHorizontal,
  SquaresFour,
  TerminalWindow,
  TrashSimple,
  UsersThree,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import AttentionRowContent from './AttentionRowContent.jsx'
import NeedsYouDock from './NeedsYouDock.jsx'
import MachinesBadge from './MachinesBadge.jsx'
import SidebarFooter from './SidebarFooter.jsx'
import SidebarTools, { ToolIcon } from './SidebarTools.jsx'
import { moreTools, shortcutShown, splitShortcuts, toggleShortcut } from './sidebar-tools.js'
import { savePrefs } from './settings.js'
import { useCutTitle } from './useCutTitle.jsx'
import { visibleToolsForMode } from './integration-mode.js'
import { SidebarSkeleton } from './web/ConsoleSkeleton.jsx'
import { useConsole } from './state/console.jsx'
import { chatStatus } from './state/reducer.js'
import { dockedChats } from './features/notify/waiting.js'
import { openFiles } from './features/files/open-files.js'
import { openTerminal } from './features/terminal/open-terminal.js'
import { attentionForSession, attentionTitle, isAttentionRow, needsYou } from './needs-you.js'
import { ownerBot, sessionsById } from './bot-chats.js'
import { chatLabel } from './bot-names.js'
import { duplicatedNames, folderless, followLeads, heldStates, projectFor, projectIndex, projectLine, projectName, projectWorkspace, sections, unreadProjects, waitingProjects } from './projects.js'
import { activeSessions } from './archive.js'
import { cloudAnswered, deviceName, machinesKnown, otherMachines, sessionsForMode, signedIn, signedOut } from './cloud.js'
import { lastMachines, lastProjectsOf, useMachineProjects } from './use-machine-projects.js'
import { accountProjects, machineGroups, machineNote } from './machine-projects.js'
import { hasTauri, isMobile } from './platform.js'
import { usePhoneLayout } from './phone-layout.js'
import { CHAT_DRAG_TYPE, acceptsChatDrop, chatDragPayload } from './split.js'
import { setSidebarDraggedChat } from './workspace-layout.js'
import { useMoveChat } from './useMoveChat.jsx'
import { dropMoves } from './move-chat.js'
import './move.css'
import './native-chats.css'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import { outbox } from './outbox.js'
import { waitingMessages } from './waiting-messages.js'
import { listHasUnread, loadSeen, markSeen, recordSeen, seedSeen, storeSeen, unreadIds } from './unread.js'
import { HarnessMark } from './brand-marks.jsx'
import { harnessLabel } from './harness-names.js'
import ContextMenu from './ContextMenu.jsx'
import { chatMenuItems } from './ChatMenu.jsx'
import { openChatActions } from './chat-menu-host.js'
import { machineMarks } from './machine-marks.js'
import { aroundMenu, newTitleRow } from './chat-menu.js'
import { useDeleteChat } from './useDeleteChat.jsx'
import { useShareChat } from './useShareChat.jsx'
import { useMoveAway } from './use-move-away.js'
import { useSyncChat } from './useSyncChat.jsx'
import { chatRights } from './chat-header.js'
import { shownTitle, titleWriter } from './rename-chat.js'
import { RECONNECTING } from './pane-header.js'
import { canCopyChat, chatMarkdown, copiedLine } from './chat-markdown.js'
import { errorCopy } from './error-copy.js'
import {
  CHATS_PAGE, CHAT_GROUPS, CHAT_SORTS, PROJECT_PAGE, STATUS_FILTERS, appSections, arrangeByHand, chatDropIntent, chatMark, filterIn, filterLine, followSort, holdFiltered,
  isFiltering, loadChatFilter, loadChatGroup, loadChatOrders, loadChatSort, loadPins, markLabel, matchingIds, moreHint, nestTeams, normalizeFilter, ordersForManual,
  placePin, planList, promptedAt, relocatedChatsLine, reorderChatRows, runTitleParts, sortChatRows, sortOfList, splitPinnedRows, storeChatFilter, storeChatGroup, storeChatOrders,
  storeChatSort, storePins, toggleFilter, togglePin, withoutBotChats,
} from './sidebar-list.js'
import { usePrivacyMode } from './privacy.js'
import { useHint, useKeyLabel, useShortcut } from './keyboard.jsx'
import { rolledStatus } from './team.js'
import { usePlugins } from './plugins-host.jsx'
import { PluginGlyph } from './plugin-icons.jsx'
import { frontProject } from './plugin-runtime.js'
import { placeWords, useGitPlaces } from './git-places.js'
import { collapseOtherProjects, filterProjectRows, loadProjectPreferences, moveProject, orderProjects, placeProject, projectRows, pruneCollapsedProjects, storeProjectPreferences } from './project-workflow.js'
import './sidebar.css'
import './team.css'

// How long the archived line stays. Long enough to catch a mispress on a
// hover control, short enough that the sidebar keeps no history of its own.
const UNDO_MS = 8000

// How long the copy's line stays. Shorter than the archive's: it reports what
// just happened rather than offering a way back from it.
const COPY_NOTE_MS = 4000

// No overlay, as one stable value: a fresh object here would rebuild the rows
// memo on every render of a sidebar with no rename in flight.
const NO_TITLES = {}
const NO_MACHINES = []
const NO_PROJECTS = []
// This computer, where a computer is named by its id.
const HERE = 'here'
const NO_POPOUTS = []
const PINNED = 'pinned'
const PROJECT_DRAG_TYPE = 'application/x-openremote-project'
const projectGroup = (id) => `project:${id}`
const appGroup = (id) => `app:${id}`
const PROJECT_SORTS = [{ id: 'manual', label: 'Manual order' }, { id: 'name', label: 'Name' }, { id: 'recent', label: 'Recent activity' }]

// The end of "Sort ..." on a row whose list is Manual and of the line after it.
const SORT_WORDS = { newest: 'newest first', recent: 'by recent activity', name: 'by name' }

// The slot at a row's end. It is always there, so a mark that comes or goes
// moves nothing beside it.
function StatusMark({ mark }) {
  if (!mark) return <span className="sb-mark" />
  return (
    <span className="sb-mark" data-mark={mark} role="img" aria-label={markLabel(mark)}>
      {mark === 'running'
        ? <svg viewBox="0 0 12 12" aria-hidden="true"><circle cx="6" cy="6" r="4.75" /><circle cx="6" cy="6" r="4.75" /></svg>
        : <i />}
    </span>
  )
}

// A rule's runs differ only at the end of their names, so the middle gives way.
function RowTitle({ row }) {
  const parts = row.ruleId ? runTitleParts(row.title) : null
  return parts ? <><span className="chat-title-head">{parts.head}</span><span className="chat-title-end">{parts.end}</span></> : row.title
}

// Which projects the person has folded away. The sidebar's own view state,
// stored on this computer beside the seen map: folding a project is a
// preference about a place, not something the daemon should carry. Ids are the
// key, so a renamed project stays folded; the map is pruned against the
// projects the daemon answers, so an id that no longer exists is forgotten
// instead of folding a future project that happens to reuse it.
const COLLAPSED_KEY = 'openremote-collapsed-projects'
const MACHINES_COLLAPSED_KEY = 'openremote-collapsed-machines'
const APPS_COLLAPSED_KEY = 'openremote-collapsed-apps'
const CHATS_COLLAPSED_KEY = 'openremote-collapsed-chats'

function loadCollapsed(key = COLLAPSED_KEY) {
  try {
    const parsed = JSON.parse(localStorage.getItem(key) ?? '{}')
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {}
    const out = {}
    for (const [id, value] of Object.entries(parsed)) if (value === true) out[id] = true
    return out
  } catch {
    return {}
  }
}

function storeCollapsed(map, key = COLLAPSED_KEY) {
  try {
    localStorage.setItem(key, JSON.stringify(map))
  } catch {
    /* storage unavailable: the arrangement lasts this run */
  }
}

const NO_NATIVE_ROWS = []

export default function Sidebar({
  botSlot,
  open,
  active,
  mode,
  teamOffers = 0,
  teamNews = false,
  web = false,
  paired = false,
  onMode,
  onSelect,
  machinesLabel = 'Machines',
  machineShortcut = null,
  onSplit,
  onAddProject,
  onNewChatIn,
  // A new chat on a computer, and its page. Without the first, a computer's
  // heading only folds.
  onNewChatOn = null,
  onOpenMachine = null,
  onReveal,
  searchMode = 'palette',
  tools,
  onToolsChange = null,
  onOpenSearch,
  // The browser's pane: the tile in this column asks for it, and the shell owns
  // whether it is open (the pane sits beside the chat, not inside it).
  onBrowser = null,
  browserOpen = false,
  draftUsage = null,
  canSplitChat = null,
  // The shell hosts the rename dialog above both surfaces that offer it, so
  // the row menu only asks for it. `renamedTitles` is the one-beat overlay of
  // names just saved, until the console's own record carries them.
  onRenameChat = null,
  renamedTitles = NO_TITLES,
  onPopOut = null,
  popoutChatIds = NO_POPOUTS,
  nativeHistory = null,
  nativeSessions = NO_NATIVE_ROWS,
  nativeLinks = null,
  // Opens a bot's chat in Bots. With it, those chats leave the lists here and
  // only Needs you and search still show them; without it nothing changes.
  onOpenBotChat = null,
}) {
  const { connection, sessions, chats, cloud, devices, devicesAnswered, thisDevice, machineId = null, projects: consoleProjects, projectsMachine = null, projectsAnswered: localProjectsAnswered, sessionsAnswered, summariesError, capabilities, removeProject, archived, setChatArchived, api, reconnecting, lateChats = null, regenerateTitle, titling, lastCapabilities } = useConsole()
  const usageChat = active == null ? draftUsage : chats[active] ?? sessions?.find(session => session.id === active)
  const canShowChatSkeleton = web && !sessionsAnswered && !summariesError
  const chatLoadText = web && summariesError ? 'Could not load chats. Retrying...' : 'Loading your chats…'
  const phone = usePhoneLayout()
  // In Cloud the projects are the whole account's, under the computer that
  // holds each. A phone holds none, and a browser's own list is the computer
  // it is looking at.
  const everywhere = mode === 'cloud' && !paired
  const phoneCloud = isMobile && !web && everywhere
  const ownMachine = phoneCloud ? null : web ? machineId : thisDevice
  const account = everywhere && signedIn(cloud) ? cloud.account?.id ?? null : null
  // Until the account and its computers are known, the ones it had last: the
  // list is right from the first frame, and does not rearrange itself.
  const guessing = everywhere && !web && (cloudAnswered(cloud) ? signedIn(cloud) && !machinesKnown(cloud, devices, devicesAnswered) : true)
  const guess = useMemo(() => {
    const last = guessing ? lastMachines() : null
    return last && (!account || last.account === account) ? last : null
  }, [guessing, account])
  const others = useMemo(() => guess
    ? guess.machines.filter(({ id }) => id !== ownMachine).sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id))
    : account ? otherMachines(devices, thisDevice, ownMachine) : NO_MACHINES,
  [guess, account, devices, thisDevice, ownMachine])
  // A browser that just moved to another computer has the last one's list
  // until this one answers.
  const ownListed = !web || !everywhere || projectsMachine === ownMachine
  const localProjects = useMemo(() => (ownListed ? consoleProjects : lastProjectsOf(account, ownMachine) ?? NO_PROJECTS),
    [ownListed, consoleProjects, account, ownMachine])
  const catalogs = useMachineProjects({
    api,
    machines: others,
    accountId: account ?? guess?.account ?? null,
    own: web && ownMachine ? { id: ownMachine, projects: ownListed && localProjectsAnswered ? consoleProjects : null } : null,
    enabled: open && connection.state === 'connected',
    signedOut: signedOut(cloud),
    // A browser can be anyone's.
    remember: !web,
  })
  const projects = useMemo(() => everywhere ? accountProjects(phoneCloud ? [] : localProjects, catalogs, { keyed: phoneCloud }) : localProjects,
    [everywhere, phoneCloud, catalogs, localProjects])
  const projectsAnswered = phoneCloud
    ? catalogs.length > 0 && catalogs.every(catalog => catalog.projects)
    : localProjectsAnswered
  const catalogById = useMemo(() => new Map(catalogs.map(catalog => [catalog.id, catalog])), [catalogs])
  // A phone with no list to show says why, once, for all of its computers.
  const phoneProjectNotice = !phoneCloud || guess?.machines.length ? null
    : !signedIn(cloud) ? cloud ? 'Sign in to see projects from your computer.' : 'Checking your Cloud connection…'
      : !others.length ? devicesAnswered && cloud.state === 'online' ? 'No computers are available for projects.' : 'Connecting to your computers…'
        : catalogs.some(catalog => catalog.projects) ? null
          : !catalogs.some(catalog => catalog.online) ? 'Your computers are offline.'
            : catalogs.some(catalog => catalog.failed) ? 'Could not load your projects. Retrying…' : null
  const machineAway = (id) => Boolean(id) && !guess && !catalogById.get(id)?.online
  const newChatInProject = (project) => onNewChatIn?.(project.remoteProjectId ?? project.id, project.projectMachine ?? null)
  // The views enabled plugins add: the Plugins group's tiles. A project's
  // plugin shows its tiles only while the user is in that project - a chat
  // of it, or one of the plugin's own views - as its tools ride only that
  // project's chats.
  const pluginHost = usePlugins()
  const contextProject = frontProject(active, { sessions, projects: localProjects, viewInfo: pluginHost?.viewInfo })
  const pluginViews = pluginHost?.viewsFor(contextProject) ?? []
  const privacy = usePrivacyMode()
  const [query, setQuery] = useState('')
  const [projectFilter, setProjectFilter] = useState(null)
  const [projectPreferences, setProjectPreferences] = useState(loadProjectPreferences)
  const listRef = useRef(null)
  const priorRows = useRef(null)
  const rememberRows = (kind) => { priorRows.current = rowPositions(listRef.current, kind) }
  useLayoutEffect(() => {
    if (!priorRows.current) return
    settleRows(listRef.current, priorRows.current)
    priorRows.current = null
  })
  const arrangeProjects = (change) => {
    rememberRows('project')
    setProjectPreferences(current => {
      const next = typeof change === 'function' ? change(current) : change
      storeProjectPreferences(next)
      return next
    })
  }
  const [searchFocused, setSearchFocused] = useState(false)
  const navigationHighlight = searchFocused ? null : active
  // The project menu can still filter its own chats without changing the
  // global preference. An inline query never silently filters palette mode.
  const inlineSearch = searchMode === 'inline' || !onOpenSearch || Boolean(projectFilter)
  useEffect(() => {
    if (inlineSearch) return
    setQuery('')
    setSearchFocused(false)
  }, [inlineSearch])
  const [collapsed, setCollapsed] = useState(loadCollapsed)
  // Each grouping keeps its own folds, so going back to one finds it as it was.
  const [collapsedApps, setCollapsedApps] = useState(() => loadCollapsed(APPS_COLLAPSED_KEY))
  const [collapsedMachines, setCollapsedMachines] = useState(() => loadCollapsed(MACHINES_COLLAPSED_KEY))
  const foldMachine = (machine, fold) => setCollapsedMachines((current) => {
    const next = { ...current, [machine ?? HERE]: fold }
    if (!fold) delete next[machine ?? HERE]
    storeCollapsed(next, MACHINES_COLLAPSED_KEY)
    return next
  })
  const foldApps = (next) => {
    setCollapsedApps(next)
    storeCollapsed(next, APPS_COLLAPSED_KEY)
  }
  const [chatsCollapsed, setChatsCollapsed] = useState(() => {
    try { return localStorage.getItem(CHATS_COLLAPSED_KEY) === 'true' } catch { return false }
  })
  const setChatsFolded = (folded) => {
    setChatsCollapsed(folded)
    try { localStorage.setItem(CHATS_COLLAPSED_KEY, String(folded)) } catch { /* this run only */ }
  }
  const chatsListId = useId()
  const [revealedProject, setRevealedProject] = useState(null)
  // The leads whose workers are folded away (open by default).
  const [foldedTeams, setFoldedTeams] = useState({})
  // The project waiting on a "unregister?" answer. The sidebar's trash sits
  // two pixels from the project's new-chat button, and unregistering has no
  // undo, so the first press arms the row and the second acts. row-confirm.js
  // owns the rule (one armed row at a time, no id, no arming) so this surface
  // and the panes that remove plugins cannot drift apart.
  const [armed, setArmed] = useState(null)
  const [menu, setMenu] = useState(null)
  const cutTitle = useCutTitle()
  // The chat whose move is being picked for, and where the picker opens: the
  // row menu is gone by then, so its press position is the anchor.
  const [moving, setMoving] = useState(null)
  const deletion = useDeleteChat()
  // The archive's way back. Archive is a hover button at the row's edge, so a
  // mispress otherwise costs a hunt through Settings > Archived chats that a
  // first-time user does not know exists. One line, for a moment after the
  // act, replaced by a second archive rather than stacked - the same
  // one-at-a-time rule the armed rows follow. Not the notice stack: that
  // lives in the shell, and this is the list the control lives in.
  const [undo, setUndo] = useState(null)

  // The line outlives nothing: eight seconds, or the next archive, or the
  // sidebar going away. A row that lingered would teach people to ignore it.
  useEffect(() => {
    if (!undo) return
    const timer = setTimeout(() => setUndo(null), UNDO_MS)
    return () => clearTimeout(timer)
  }, [undo])

  // The copy's own transient line: the same rule as the archive's, a little
  // shorter, because it reports a thing that already happened rather than
  // offering a way back from one.
  const [copyNote, setCopyNote] = useState(null)
  useEffect(() => {
    if (!copyNote) return
    const timer = setTimeout(() => setCopyNote(null), COPY_NOTE_MS)
    return () => clearTimeout(timer)
  }, [copyNote])
  // Moving chats between projects (useMoveChat.jsx): the picker below and a
  // drop on a project head both ask first, and what a move did, or the
  // daemon's own words for why it didn't, lands on the copy's status line.
  const move = useMoveChat({ onNote: setCopyNote })
  const sharing = useShareChat({ onNote: setCopyNote })
  const syncing = useSyncChat({ onNote: setCopyNote })
  const moveAway = useMoveAway()
  // The chat row being dragged, and the place a drop would move it into (a
  // project's id, or 'flat' for the Chats section): lit only where a drop
  // would actually move it.
  const [dragging, setDragging] = useState(null)
  const [dropOn, setDropOn] = useState(null)
  const [rowDrop, setRowDrop] = useState(null)
  const [projectDrag, setProjectDrag] = useState(null)
  // What this console has looked at, per chat: the stamp each chat showed
  // the last time it was read. Read once at mount from this computer's own
  // key, never on the boot path, so a damaged record cannot take the first
  // paint. The ref carries the newest value to the effects below, so the two
  // of them cannot overwrite each other's fresh write with a stale copy.
  const [seen, setSeen] = useState(() => loadSeen())
  const seenRef = useRef(seen)
  seenRef.current = seen
  const remember = (next) => {
    if (next === seenRef.current) return
    seenRef.current = next
    setSeen(next)
    storeSeen(next)
  }
  const [pins, setPins] = useState(loadPins)
  const [chatOrders, setChatOrders] = useState(loadChatOrders)
  const [chatSort, setChatSort] = useState(() => loadChatSort(chatOrders))
  const [chatGroup, setChatGroup] = useState(loadChatGroup)
  useEffect(() => { storeChatGroup(chatGroup) }, [chatGroup])
  const byApp = chatGroup === 'app'
  const [chatFilter, setChatFilter] = useState(loadChatFilter)
  useEffect(() => { storeChatFilter(chatFilter) }, [chatFilter])
  // Whether the pointer is over the list or the keyboard is on one of its rows:
  // a filtered list takes no new row while it is.
  const [inList, setInList] = useState({ pointer: false, keyboard: false })
  const [revealedChat, setRevealedChat] = useState(null)
  useEffect(() => { storePins(pins) }, [pins])
  useEffect(() => { storeChatOrders(chatOrders) }, [chatOrders])
  useEffect(() => { storeChatSort(chatSort) }, [chatSort])
  useEffect(() => { setRevealedChat(null) }, [active])
  // Which lists have been opened up past their page for this session: the
  // list grows, the stored order does not.
  const [showAll, setShowAll] = useState(() => new Set())
  const showMore = (key) => setShowAll((current) => new Set(current).add(key))

  // Local: everything that runs on this computer. Cloud: every synced chat,
  // named by the device it runs on when that isn't this one.
  const ownRows = useMemo(() => {
    const localHistory = mode === 'local' && !paired && !web && !isMobile
      ? nativeSessions.filter((row) => !row.nativeArchived)
      : NO_NATIVE_ROWS
    const byId = sessionsById(sessions)
    return sessionsForMode(activeSessions([...(sessions ?? []), ...localHistory], archived), mode, thisDevice).map((session) => {
      const elsewhere = session.executor && session.executor !== thisDevice
      const device = elsewhere ? (devices ?? []).find((d) => d.id === session.executor) : null
      // A chat on screen has a live status from its own stream; every chat has
      // the poll's. They are kept apart because the dot shows the live one and
      // the waiting rule needs to know which it is reading (needs-you.js).
      const live = chats[session.id]
      const liveStatus = live?.status ?? null
      return {
        id: session.id,
        native: session.native === true,
        title: shownTitle(
          renamedTitles[session.id],
          // The live stream's title when it has one, else the poll's, and the
          // console's one word for "nothing yet" (shape.js) when neither does.
          // A bot's chat shows only where it needs you, under the bot's name.
          chatLabel(session, live),
        ),
        // A chat nobody has opened here still shows what the poll knows, so a
        // chat running in the background brightens like an open one. A copy
        // whose device is away has no trustworthy status, so it rests.
        status: liveStatus ?? (elsewhere && !device?.online ? 'idle' : chatStatus(session.status) ?? 'idle'),
        liveStatus,
        polledStatus: chatStatus(session.status),
        attention: attentionForSession(session, live),
        harness: session.harness,
        workspace: session.workspace ?? null,
        updatedAt: session.updated_at ?? 0,
        createdAt: session.created_at ?? null,
        lastPromptAt: session.last_prompt_at ?? null,
        // The bot this chat belongs to, through its lead for a worker.
        botId: ownerBot(session, byId),
        ruleId: session.rule_id ?? null,
        device: elsewhere ? deviceName(devices, session.executor) : null,
        // A copy's last status is stale while its device is away.
        offline: elsewhere && !device?.online,
        synced: Boolean(session.executor),
        // The device that runs it, which is where its projects live.
        executor: session.executor ?? null,
        projectMachine: everywhere && session.executor !== ownMachine ? session.executor ?? null : null,
        // The chat that started this one, when its agent did.
        parent: session.parent?.chat ?? null,
        spawnedAt: session.parent?.spawned_at ?? 0,
      }
    })
  }, [sessions, archived, chats, mode, devices, thisDevice, renamedTitles, everywhere, ownMachine, paired, web, nativeSessions])
  // Built once per projects change, not per row per beat: the grouping used
  // to scan every project's folders for every chat, which is chats x projects
  // x folders on every beat.
  const folders = useMemo(() => projectIndex(projects), [projects])
  // A worker in its own worktree runs in a folder no project lists. It is
  // placed in its lead's project here, once, so the sections, the counts and
  // the nesting below all read the same place for it.
  const rows = useMemo(() => followLeads(ownRows, folders), [ownRows, folders])

  // Chats whose names came after the list was drawn wait for "Show ... more
  // chats" at its end: put in by themselves, they would move the rows around them.
  const listRows = useMemo(() => {
    const own = onOpenBotChat ? withoutBotChats(rows) : rows
    return lateChats ? own.filter((row) => !lateChats.ids.has(row.id) || row.id === active) : own
  }, [rows, onOpenBotChat, lateChats, active])
  const lateCount = lateChats ? rows.filter((row) => lateChats.ids.has(row.id) && !(row.botId && onOpenBotChat)).length : 0
  // Where a chat runs is worth saying only when there is a choice: with every
  // chat on one computer, each row would repeat its name.
  const machineIds = mode === 'cloud'
    ? [...new Set([...listRows.map((row) => row.executor), ...(web ? [] : [thisDevice])].filter(Boolean))].sort().join(' ') : ''
  const machineMark = useMemo(() => {
    const ids = machineIds.split(' ')
    return ids.length > 1 ? machineMarks(ids.map((id) => ({ id, name: deviceName(devices, id) }))) : null
  }, [machineIds, devices])
  const openChat = (row) => row.botId && onOpenBotChat ? onOpenBotChat(row.botId, row.id) : onSelect(row.id)
  const openChatById = (id) => {
    const row = rows.find((other) => other.id === id)
    return row ? openChat(row) : onSelect(id)
  }

  const placeOf = useGitPlaces(
    paired ? null : api,
    rows.filter((row) => !row.native && (web ? row.executor === machineId : !row.device)).map((row) => row.workspace),
  )
  // This computer comes first. A browser's own takes its place among the rest,
  // so looking at another one does not rearrange the list.
  const machineOrder = useMemo(() => {
    if (!web) return [...(ownMachine || !phoneCloud ? [null] : []), ...others.map(({ id }) => id)]
    return [...others, ...(ownMachine ? [{ id: null, name: deviceName(devices, ownMachine) }] : [])]
      .sort((a, b) => a.name.localeCompare(b.name)).map(({ id }) => id)
  }, [others, web, phoneCloud, ownMachine, devices])
  const orderedProjects = useMemo(() => {
    const rank = new Map(machineOrder.map((id, i) => [id, i]))
    const at = (project) => rank.get(project.projectMachine ?? null) ?? -1
    return orderProjects(projects, listRows, projectPreferences).sort((a, b) => at(a) - at(b))
  }, [projects, listRows, projectPreferences, machineOrder])
  const searching = Boolean(query.trim() || projectFilter)
  const filtered = useMemo(() => {
    const everywhere = filterProjectRows(orderedProjects, rows, query, projectFilter)
    // A search looks through a bot's chats too. The lists at rest do not.
    return searching ? everywhere : { ...everywhere, rows: listRows }
  }, [orderedProjects, rows, listRows, query, projectFilter, searching])
  // The ids that should carry the quiet mark. Ordering never consults it, so
  // nothing jumps under the pointer when a mark appears or clears.
  const unread = useMemo(() => unreadIds(seen, rows), [seen, rows])
  const unsent = useSyncExternalStore(outbox.subscribe, outbox.chatsUnsent)
  const waitingToGo = useSyncExternalStore(waitingMessages.subscribe, waitingMessages.chats)
  const holdsMessage = (row) => unsent.has(row.id) || waitingToGo.has(row.id)
  // The filter narrows Pinned, Projects and Chats. A search looks past it, and
  // Needs you never reads it. Which rows stay is holdFiltered's rule.
  const filter = useMemo(() => filterIn(chatFilter, mode), [chatFilter, mode])
  const filtering = isFiltering(filter) && !searching
  const matches = useMemo(() => filtering ? matchingIds(listRows, filter, unread) : null, [filtering, listRows, filter, unread])
  const heldRows = useRef(null)
  heldRows.current = matches && holdFiltered(heldRows.current, {
    view: `${mode} ${JSON.stringify(filter)}`,
    matches,
    active,
    still: !sessionsAnswered || !(inList.pointer || inList.keyboard),
  })
  const heldIds = heldRows.current?.ids ?? null
  const listed = useMemo(() => heldIds ? filtered.rows.filter((row) => heldIds.has(row.id)) : filtered.rows, [filtered, heldIds])
  // Search can reveal results without changing the saved fold.
  const chatsExpanded = !chatsCollapsed || searching
  const filterProject = (projects ?? []).find(p => p.id === projectFilter)
  useEffect(() => {
    if (projectsAnswered && projectFilter && !filterProject) setProjectFilter(null)
  }, [projectsAnswered, projectFilter, filterProject])

  // The chats that are blocked on a person, oldest wait first. This group
  // ignores the search field on purpose: a search narrows the lists below, and
  // a chat whose harness is starving should not be hidden by a query typed for
  // something else.
  const needs = useMemo(() => needsYou(rows), [rows])
  // The title bar counts only the waiting chats this bar does not show.
  useEffect(() => dockedChats.set(open && !botSlot ? needs.chats.map((row) => row.id) : []), [open, botSlot, needs])
  useEffect(() => () => dockedChats.set([]), [])

  // The chat list is one Tab stop, not one per row. A working sidebar holds
  // dozens of chats, and a Tab per row (plus a Tab for each row's hover archive
  // button) put the first control of the view 40-odd Tabs away, which makes
  // the whole console unusable from the keyboard. Exactly one row carries
  // tabindex 0; the arrows move between rows, Home and End go to the ends, and
  // the archive button stays a pointer shortcut (Mod+Shift+A and the palette
  // already own archiving from the keyboard).
  const [rovingId, setRovingId] = useState(null)

  // The two sections: registered projects with their chats, then the flat
  // Chats list - every chat that belongs to no project. A waiting chat keeps
  // its place here, with an amber mark, and Needs you lists it as well.
  const { pinned, regular } = useMemo(() => splitPinnedRows(listed, pins), [listed, pins])
  const pinnedIn = useMemo(() => {
    const counts = new Map()
    for (const row of pinned) {
      const project = folders.get(projectWorkspace(row))
      if (project) counts.set(project.id, (counts.get(project.id) ?? 0) + 1)
    }
    return counts
  }, [pinned, folders])
  // A worker nests under the chat that started it, when that chat is in the
  // same list: the lists hold the chats that stand on their own, and each
  // lead carries its workers (oldest first). A worker whose lead is archived,
  // filtered out, pinned, or in a different project stands on its own. The
  // Pinned and Needs you sections contain just the named rows.
  const home = useCallback((row) => byApp ? row.harness : folders.get(projectWorkspace(row)), [byApp, folders])
  const nest = useMemo(() => nestTeams(regular, home), [regular, home])
  // An arrangement can put a chat below the page or back inside a folded
  // team. Reveal just that branch rather than opening every hidden chat.
  const revealedBranch = new Set()
  for (let id = revealedChat; id && !revealedBranch.has(id); id = nest.parents.get(id)) revealedBranch.add(id)
  const teamOpen = (id) => !foldedTeams[id] || (revealedBranch.has(id) && id !== revealedChat)
  const rest = nest.top
  // The sections under the heading: projects and then the chats of none, or one
  // for each App.
  const split = useCallback((inProjects, list) => byApp
    ? { projects: [], flat: [], apps: appSections(list, (app) => harnessLabel(app, capabilities?.harnesses)) }
    : { ...sections(inProjects, list, folders), apps: [] }, [byApp, folders, capabilities])
  const grouped = useMemo(() => {
    const all = split(filtered.projects, rest)
    return filtering ? { ...all, projects: all.projects.filter(({ items }) => items.length > 0) } : all
  }, [filtered.projects, rest, split, filtering])
  // The lists without the filter, which is what an order made by hand is for.
  const whole = useMemo(() => {
    if (!filtering) return grouped
    const { regular } = splitPinnedRows(listRows, pins)
    return split(orderedProjects, nestTeams(regular, home).top)
  }, [filtering, grouped, listRows, pins, orderedProjects, split, home])
  // Every lead's workers among all the rows, for the status a lead's row
  // shows of its whole team, wherever each worker is listed.
  const teams = useMemo(() => nestTeams(rows).kids, [rows])
  const rolled = (row, seen = new Set()) => {
    if (seen.has(row.id)) return row.status
    seen.add(row.id)
    return rolledStatus(
      row.status,
      (teams.get(row.id) ?? []).map((kid) => rolled(kid, seen)),
    )
  }
  const teamOf = (row, seen = new Set()) => {
    if (seen.has(row.id)) return []
    seen.add(row.id)
    return [row, ...(teams.get(row.id) ?? []).flatMap((kid) => teamOf(kid, seen))]
  }
  // The names two or more projects share, so each head can say which folder it is.
  // Two computers may each have one: their headings tell those apart.
  const sharedNames = useMemo(() => new Map([...new Set((projects ?? []).map((project) => project.projectMachine))]
    .map((machine) => [machine, duplicatedNames(projects.filter((project) => project.projectMachine === machine))])), [projects])

  // Which project groups hold an unread chat: one pass over the rows, where a
  // count per group re-walked every group.
  const unreadIn = useMemo(() => unreadProjects(listRows, unread, folders), [listRows, unread, folders])
  // How many of each project's chats are waiting, for its head while it is
  // folded and their own marks are out of sight.
  const waitingIn = useMemo(() => waitingProjects(listRows, folders), [listRows, folders])

  const toggleProject = (id) => {
    setRevealedProject(collapsed[id] ? id : null)
    setCollapsed((c) => {
      const next = { ...c }
      if (next[id]) delete next[id]
      else next[id] = true
      storeCollapsed(next)
      return next
    })
  }

  // A project's menu - right-click its head (or the keyboard's menu key on
  // it). "Remove project" arms the same in-row confirm the trash does, so
  // unregistering still takes a second press on the head itself.
  const revealFolder = async (folder) => {
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      await invoke('reveal_in_folder', { path: folder })
    } catch (err) {
      setCopyNote(`Couldn't open the folder: ${err?.message ?? err}`)
    }
  }
  const collapseOthers = (id) => {
    setCollapsed(() => {
      const next = collapseOtherProjects(projects, id)
      storeCollapsed(next)
      return next
    })
  }
  const projectMenuItems = (project, shownName, folderIsGone) => {
    const folder = project.folders?.[0]
    const pinned = projectPreferences.pins.includes(project.id)
    const at = orderedProjects.findIndex(p => p.id === project.id)
    const canMove = delta => {
      const neighbor = orderedProjects[at + delta]
      return !searching && !filtering && Boolean(neighbor) && neighbor.projectMachine === project.projectMachine &&
        projectPreferences.pins.includes(neighbor.id) === pinned
    }
    return [
      { label: 'New chat', icon: <Plus size={14} />, disabled: folderIsGone || !onNewChatIn || machineAway(project.projectMachine), onSelect: () => newChatInProject(project) },
      { label: pinned ? 'Unpin' : 'Pin', icon: pinned ? <PushPinSlash size={14} /> : <PushPin size={14} />, onSelect: () => arrangeProjects(current => ({ ...current, pins: togglePin(current.pins, project.id) })) },
      { label: 'Move up', icon: <ArrowUp size={14} />, disabled: !canMove(-1), onSelect: () => arrangeProjects(current => moveProject(orderedProjects, project.id, -1, current)) },
      { label: 'Move down', icon: <ArrowDown size={14} />, disabled: !canMove(1), onSelect: () => arrangeProjects(current => moveProject(orderedProjects, project.id, 1, current)) },
      { label: 'Search chats', icon: <MagnifyingGlass size={14} />, onSelect: () => {
        setProjectFilter(project.id)
        setQuery('')
        requestAnimationFrame(() => searchRef.current?.focus())
      } },
      { label: 'Mark all as read', icon: <CheckCircle size={14} />, disabled: !projectRows(project, rows).some(row => unread.has(row.id)), onSelect: () => {
        let next = seenRef.current
        for (const row of projectRows(project, rows)) next = recordSeen(next, row.id, row.updatedAt)
        remember(next)
      } },
      { divider: true },
      ...(folder && !folderIsGone && !paired
        ? [
            { label: 'Files', icon: <FolderOpen size={14} />, disabled: machineAway(project.projectMachine), onSelect: () => openFiles({ machine: project.projectMachine ?? null, path: folder }) },
            { label: 'Terminal', icon: <TerminalWindow size={14} />, disabled: machineAway(project.projectMachine), onSelect: () => openTerminal({ machine: project.projectMachine ?? null, folder }) },
          ]
        : []),
      // The system's own file manager: the phone and the web console have no
      // folder of this computer's to show in it.
      ...(hasTauri && !isMobile && !web && !folderIsGone && !project.projectMachine
        ? [{ label: 'Open folder', icon: <ArrowSquareOut size={14} />, onSelect: () => revealFolder(folder) }]
        : []),
      ...(folder
        ? [
            {
              label: 'Copy path',
              icon: <Copy size={14} />,
              onSelect: async () => {
                try {
                  if (!navigator.clipboard?.writeText) throw new Error('This window has no clipboard')
                  await navigator.clipboard.writeText(folder)
                  setCopyNote('Path copied.')
                } catch (err) { setCopyNote(errorCopy(err)) }
              },
            },
          ]
        : []),
      { label: 'Organize', icon: <ArrowsInLineVertical size={14} />, submenu: [
        { label: folded(project.id) ? 'Expand project' : 'Collapse project', icon: <CaretDown size={14} />, onSelect: () => toggleProject(project.id) },
        {
          label: 'Collapse all others',
          icon: <ArrowsInLineVertical size={14} />,
          disabled: !(projects ?? []).some(other => other.id !== project.id && !collapsed[other.id]),
          onSelect: () => collapseOthers(project.id),
        },
      ] },
      ...(!paired ? [{ divider: true }, {
        label: 'Remove project',
        icon: <TrashSimple size={14} />,
        hint: 'Chats stay',
        danger: true,
        onSelect: () => {
          setArmed((current) => armRow(current, project.id))
          // The menu returns focus when it unmounts. Focus the replacement
          // confirmation after that hand-back, so Escape can keep the project.
          requestAnimationFrame(() => document.querySelector(`[data-project-id="${CSS.escape(project.id)}"] .sb-unregister`)?.focus())
        },
      }] : []),
    ]
  }

  // A choice in the menu is for every list. Lists the user dragged since keep
  // their order in store, for the next time Manual is chosen.
  const chooseChatSort = (sort) => {
    rememberRows('chat')
    if (sort === 'manual' && !searching) setChatOrders((current) => ordersForManual(current,
      Object.fromEntries(Object.entries(arrangement.current.drawn).map(([key, items]) => [key, items.map((row) => row.id)]))))
    setChatSort({ sort, manual: [] })
  }
  const changeFilter = (next) => {
    rememberRows('chat')
    setChatFilter(next)
  }
  // What a filter can name, read when the menu opens so its rows hold still.
  const filterChoices = () => ({
    apps: [...new Set([...listRows.map((row) => row.harness), ...filter.apps])].filter(Boolean)
      .sort((a, b) => filterName('apps', a).localeCompare(filterName('apps', b))),
    machines: mode === 'cloud' ? [...new Set([...listRows.map((row) => row.executor), ...filter.machines])].filter(Boolean)
      .sort((a, b) => filterName('machines', a).localeCompare(filterName('machines', b))) : [],
  })
  const filterName = (part, id) => String((part === 'apps' ? harnessLabel(id, capabilities?.harnesses) : deviceName(devices, id)) ?? id)
  const filterWords = filtering ? filterLine(filter, filterName) : null
  const chooseGroup = (group) => {
    rememberRows('chat')
    setChatGroup(group)
  }
  const foldable = byApp ? whole.apps.map(({ app }) => app) : (projects ?? []).map((project) => project.id)
  const allFolded = foldable.length > 0 && foldable.every((id) => (byApp ? collapsedApps : collapsed)[id])
  const foldAll = (fold) => {
    const next = fold ? Object.fromEntries(foldable.map((id) => [id, true])) : {}
    if (byApp) return foldApps(next)
    setCollapsed(next)
    return storeCollapsed(next)
  }

  // `choices` is what filterChoices found as the menu opened.
  const organizationItems = (choices) => {
    const choice = (list, current, choose) => list.map(({ id, label }) => ({ label, checked: current === id, onSelect: () => choose(id) }))
    const filters = (part, list) => list.map(({ id, label, icon }) => ({
      label, icon, many: true, keepOpen: true, checked: filter[part].includes(id),
      onSelect: () => changeFilter((current) => toggleFilter(current, part, id)),
    }))
    return [
      { label: 'Sort chats by', icon: <ArrowsDownUp size={14} />, submenu: choice(CHAT_SORTS, chatSort.sort, chooseChatSort) },
      { label: 'Sort projects by', icon: <FolderSimple size={14} />, ...(byApp ? { disabled: true, hint: 'Grouped by App' } : {
        submenu: choice(PROJECT_SORTS, projectPreferences.sort, (sort) => arrangeProjects((current) => ({ ...current, sort }))) }) },
      { label: 'Group chats by', icon: <SquaresFour size={14} />, submenu: choice(CHAT_GROUPS, chatGroup, chooseGroup) },
      { label: 'Filter by', icon: <FunnelSimple size={14} />, submenu: [
        { header: 'Status' },
        ...filters('status', STATUS_FILTERS.map(({ mark, ...status }) => ({ ...status, icon: <span aria-hidden="true"><StatusMark mark={mark} /></span> }))),
        ...(choices.apps.length > 0 ? [{ header: 'App' }] : []),
        ...filters('apps', choices.apps.map((id) => ({ id, label: filterName('apps', id), icon: <HarnessMark harness={id} size={14} /> }))),
        ...(choices.machines.length > 1 ? [
          { header: 'Machine' },
          ...filters('machines', choices.machines.map((id) => ({ id, label: filterName('machines', id), icon: <Desktop size={14} /> }))),
        ] : []),
      ] },
      { divider: true },
      { label: `${allFolded ? 'Expand' : 'Collapse'} all ${byApp ? 'Apps' : 'projects'}`, disabled: foldable.length === 0,
        icon: allFolded ? <ArrowsOutLineVertical size={14} /> : <ArrowsInLineVertical size={14} />, onSelect: () => foldAll(!allFolded) },
    ]
  }

  // A search opens the projects it matches, whatever the person had folded
  // away: the grouped rows only draw while a project is open, so a folded
  // project would hide the one matching chat from the field the person is
  // typing in, and the search would look broken rather than narrow. The fold
  // comes back as soon as the query is cleared, because the stored map is
  // untouched by this.
  const openedBySearch = useMemo(() => {
    const ids = new Set()
    const q = query.trim().toLowerCase()
    if (!q && !projectFilter) return ids
    for (const { project, items } of grouped.projects) {
      ids.add(project.id)
    }
    return ids
  }, [grouped, query, projectFilter])

  // A project is folded only when the person folded it and no search is
  // showing something inside it.
  const folded = (id) => !!collapsed[id] && !openedBySearch.has(id)
  const machineFolded = (machine) => !!collapsedMachines[machine ?? HERE] && !searching
  const appFolded = (app) => !!collapsedApps[app] && !searching

  // The projects the daemon no longer lists are forgotten, so their ids cannot
  // fold a different project that takes the same id later.
  useEffect(() => {
    // Another computer's projects can be missing because it is away, not gone.
    if (signedIn(cloud)) return
    setCollapsed((current) => {
      const kept = pruneCollapsedProjects(current, projects, projectsAnswered)
      if (kept === current) return current
      storeCollapsed(kept)
      return kept
    })
  }, [projects, projectsAnswered, cloud])

  // The keyboard's walk through the list goes in the order it reads: pins,
  // each open project's chats, and the flat Chats list. A folded project's
  // chats are skipped, like the eye skips them - unless a search has opened it.
  // The walk visits what is drawn, not what is paged away: a row nobody can
  // see is a row the arrows must not land on.
  const searchRef = useRef(null)
  const planFor = (group, more, items, page) => {
    const key = `${mode}:${group}`
    return planList(sortChatRows(items, sortOfList(chatSort, key), chatOrders[key]), {
      page,
      expanded: phoneCloud || searching || showAll.has(more),
      keep: (row) => row.id === active || revealedBranch.has(row.id),
    })
  }
  const flatPlan = planFor('flat', 'flat', grouped.flat, CHATS_PAGE)
  const projectPlans = new Map(grouped.projects.map(({ project, items }) =>
    [project.id, planFor(projectGroup(project.id), project.id, items, PROJECT_PAGE)]))
  const appPlans = new Map(grouped.apps.map(({ app, items }) => [app, planFor(appGroup(app), appGroup(app), items, CHATS_PAGE)]))
  const lists = new Map([[PINNED, { shown: pinned }]])
  if (chatsExpanded) lists.set('flat', flatPlan)
  // A computer that holds no projects yet is listed too, once it has said so: a
  // chat or a project can start there. So is one that is on and does not say.
  const machineHeads = machineGroups(grouped.projects, byApp || searching || filtering ? [] : machineOrder.filter((id) => (
    id ? catalogById.get(id)?.projects || !phoneProjectNotice && catalogById.get(id)?.failed && !machineAway(id) : localProjectsAnswered)))
  for (const { project } of grouped.projects) {
    if (!folded(project.id) && !(machineHeads && machineFolded(project.projectMachine))) lists.set(projectGroup(project.id), projectPlans.get(project.id))
  }
  for (const { app } of grouped.apps) if (!appFolded(app)) lists.set(appGroup(app), appPlans.get(app))
  const groupsByChat = new Map()
  for (const [group, plan] of lists) for (const row of plan.shown) groupsByChat.set(row.id, group)
  // Every list as it stands, folded ones and filtered rows too, by the key its
  // order is kept under.
  const drawn = Object.fromEntries([['flat', whole.flat], ...whole.projects.map(({ project, items }) => [projectGroup(project.id), items]),
    ...whole.apps.map(({ app, items }) => [appGroup(app), items])]
    .map(([group, items]) => {
      const key = `${mode}:${group}`
      return [key, sortChatRows(items, sortOfList(chatSort, key), chatOrders[key])]
    }))
  // Menus hold their rows while open, but a poll may have changed the chat's
  // list before an action is chosen.
  const arrangement = useRef(null)
  arrangement.current = { lists, drawn, groupsByChat, searching, mode, chatOrders, chatSort }
  // How many chats are drawn under a row: a project's count holds its
  // workers too, so it matches the rows under its head.
  const teamSize = (row) =>
    (nest.kids.get(row.id) ?? []).reduce((n, kid) => n + 1 + teamSize(kid), 0)
  // A row and every worker nested under it, for a folded head's rollup: a
  // worker that failed is as hidden by the fold as its lead.
  const withTeam = (row) => [row, ...(nest.kids.get(row.id) ?? []).flatMap(withTeam)]
  // A lead's open team is walked right after it, as it is drawn.
  const walk = (row) => [
    row.id,
    ...(teamOpen(row.id) ? (nest.kids.get(row.id) ?? []).flatMap(walk) : []),
  ]
  const order = [
    ...pinned.map((row) => row.id),
    ...grouped.projects.flatMap(({ project }) => {
      if (folded(project.id)) return []
      return projectPlans.get(project.id).shown.flatMap(walk)
    }),
    ...grouped.apps.flatMap(({ app }) => appFolded(app) ? [] : appPlans.get(app).shown.flatMap(walk)),
    ...(chatsExpanded ? flatPlan.shown.flatMap(walk) : []),
  ]
  const step = (pick) => () => {
    if (!order.length) return false
    const at = order.indexOf(active)
    openChatById(pick(at))
  }
  useShortcut('next-chat', step((at) => order[at === -1 ? 0 : Math.min(at + 1, order.length - 1)]))
  useShortcut('prev-chat', step((at) => order[at === -1 ? order.length - 1 : Math.max(at - 1, 0)]))
  useShortcut('first-chat', step(() => order[0]))
  useShortcut('last-chat', step(() => order[order.length - 1]))

  // The row that holds the list's single Tab stop, and the arrows that move it.
  // `order` is the same sequence the next/prev-chat shortcuts walk and the same
  // order the rows are drawn in, so a row that is collapsed away cannot hold a
  // stop no one can see.
  const rovingRow = rovingId && order.includes(rovingId) ? rovingId : order[0] ?? null
  const moveRoving = (fromId, to) => {
    if (!order.length) return
    const at = order.indexOf(fromId)
    if (at < 0) return
    const next = to === 'first' ? 0 : to === 'last' ? order.length - 1 : at + to
    const id = order[Math.max(0, Math.min(order.length - 1, next))]
    if (!id || id === fromId) return
    setRovingId(id)
    document.querySelector(`[data-chat-row="${CSS.escape(id)}"]`)?.focus()
  }

  // Keep the keyboard's place when the row it was on disappears. Archiving the
  // roving chat from the palette, a search that no longer matches it, or
  // collapsing its project all remove the element that held the list's single
  // Tab stop. The stop itself is safe (`rovingRow` falls back to the first
  // row), but the browser drops focus to the body when the focused element
  // goes, so the next Tab starts at the top of the document instead of beside
  // where the person was. This puts the keyboard on the row that took its
  // place (same index, clamped) or the first row.
  //
  // It stays out of the way in both directions. It runs only when a row that
  // was drawn has gone AND focus is on the body, which is what a removed
  // element leaves behind; a focus that moved to another control clears the
  // memory instead, so a list nobody has touched never takes the keyboard.
  const orderKey = order.join('|')
  const drawnOrder = useRef([])
  const focusedRow = useRef(null)
  const focusedRowNode = useRef(null)
  useEffect(() => {
    const before = drawnOrder.current
    drawnOrder.current = order
    const held = focusedRow.current
    if (!held || (order.includes(held) && focusedRowNode.current?.isConnected)) return
    if (document.activeElement && document.activeElement !== document.body) {
      focusedRow.current = null
      return
    }
    const at = before.indexOf(held)
    const target = order.includes(held) ? held : order.length ? order[Math.min(Math.max(at, 0), order.length - 1)] : null
    focusedRow.current = target
    if (!target) return
    setRovingId(target)
    document.querySelector(`[data-chat-row="${CSS.escape(target)}"]`)?.focus()
    // `order` is read through the key: the array is rebuilt every render and
    // only its membership matters here.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [orderKey])
  useShortcut('search-chats', () => {
    if (!inlineSearch) return onOpenSearch()
    if (!open) onReveal?.()
    // After the reveal renders, so the field is there to take focus.
    requestAnimationFrame(() => {
      searchRef.current?.focus()
      searchRef.current?.select()
    })
  })
  const hintNew = useHint('new-chat')
  const hintSearch = useHint('search-chats')
  const paletteKey = useKeyLabel('palette')

  // Attention without a toast: while the window cannot be looked at, the
  // document title carries how many chats are waiting. Looking at the window
  // again, or a waiting list that emptied, gives the console's own title back.
  // A background window still shows its title, so this is the quietest place
  // to put a count that is not a dialog. The desktop shell's real window
  // title and a taskbar flash are shell commands, which the console cannot
  // reach from here.
  const [watched, setWatched] = useState(true)
  const baseTitle = useRef('')
  // The string this effect last wrote. Anything else in the title at the next
  // beat means another writer owns it now, and that is the console's own title
  // from then on - so the base is read at the moment of the decision instead of
  // being a value cached at mount that can go stale.
  const writtenTitle = useRef(null)
  useEffect(() => {
    baseTitle.current = document.title
    const read = () => setWatched(!document.hidden && document.hasFocus())
    read()
    window.addEventListener('focus', read)
    window.addEventListener('blur', read)
    document.addEventListener('visibilitychange', read)
    return () => {
      window.removeEventListener('focus', read)
      window.removeEventListener('blur', read)
      document.removeEventListener('visibilitychange', read)
    }
  }, [])
  useEffect(() => {
    if (writtenTitle.current !== null && document.title !== writtenTitle.current) {
      baseTitle.current = document.title
    }
    const next = attentionTitle(baseTitle.current, needs.count, unread.size, watched)
    // Written only when it changed: a title that rewrote itself on every beat
    // would be worse than no title at all.
    if (document.title !== next) {
      writtenTitle.current = next
      document.title = next
    }
    return () => {
      // Leaving a title behind that somebody else wrote would be the same
      // rudeness as taking it in the first place, so the cleanup only puts the
      // console's own title back when the attention title is still ours.
      if (writtenTitle.current !== null && document.title !== writtenTitle.current) return
      const back = attentionTitle(baseTitle.current, 0, 0, true)
      if (document.title !== back) {
        writtenTitle.current = back
        document.title = back
      }
    }
  }, [needs.count, unread.size, watched])

  // The quiet mark's two halves. First sight of a chat is not news: a
  // backlog from before this existed, or a chat another device created,
  // gets its record at the stamp it had when this console first listed it.
  // Only what moves after that is marked.
  useEffect(() => {
    remember(seedSeen(seenRef.current, rows))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rows])

  // Looking at a chat marks it read - the chat on screen, and only while the
  // window is actually being looked at (visible and focused), which is the
  // same fact the title effect above reads. A chat left open in a
  // background window has not been read.
  useEffect(() => {
    if (!watched || !active) return
    const row = rows.find((r) => r.id === active)
    if (!row) return
    remember(recordSeen(seenRef.current, row.id, row.updatedAt))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [watched, active, rows])

  // A row that moves because of something the user did glides to its new place:
  // archiving or bringing back a chat, starting one, or, under Recent activity,
  // sending in one. Read here, before the rows are redrawn, so every way of
  // doing it counts, wherever it came from.
  const newest = chatSort.sort === 'recent' ? Math.max(0, ...rows.map(promptedAt)) : 0
  const lastMove = useRef(null)
  const moved = { archived, newest, sort: chatSort.sort, active: order.includes(active) ? active : null }
  if (lastMove.current && listRef.current) {
    const before = lastMove.current
    if (before.archived !== archived || (before.sort === moved.sort && before.newest < newest)
      || (moved.active && !drawnOrder.current.includes(moved.active))) rememberRows('chat')
  }
  lastMove.current = moved

  // Archiving from anywhere else - the pane's menu, its shortcut, the chat's
  // header - offers the same way back: the sidebar watches the archived set
  // and names the one chat that just left the list. The rows of the render
  // before are read, because the chat is no longer in this render's rows.
  // Several at once (a bulk change) is not one slip, so it offers nothing.
  const archivedBefore = useRef(archived)
  const rowsBefore = useRef(rows)
  useEffect(() => {
    const before = archivedBefore.current
    archivedBefore.current = archived
    if (!before || before === archived) return
    const added = [...archived].filter((id) => !before.has(id))
    if (added.length !== 1) return
    const row = rowsBefore.current.find((r) => r.id === added[0])
    // One that moved to another machine says so itself, and is not archived.
    if (row && !sessions.find((session) => session.id === row.id)?.moved_to) setUndo({ id: row.id, title: row.title })
  }, [archived])
  useEffect(() => {
    rowsBefore.current = rows
  }, [rows])

  const archive = (id) => {
    const row = rows.find((r) => r.id === id)
    // A lead with workers asks what becomes of them first: the list lets go
    // of the chat only once it is archived, and "never mind" leaves it be.
    Promise.resolve(setChatArchived(id, true)).then((done) => {
      if (done === false) return
      // Both ways in come through here (the row's actions menu and its context
      // menu), so the way back is offered whichever one the press came from.
      setUndo(row ? { id: row.id, title: row.title } : null)
      if (id === active) onSelect('new')
    })
  }

  // The same call the Settings list makes. Restoring puts the chat back in
  // the list it was archived from, with its own record untouched.
  const undoArchive = () => {
    if (!undo) return
    setChatArchived(undo.id, false)
    setUndo(null)
  }

  // Copying a chat as Markdown from its own row. The rule and the two
  // sentences live in chat-markdown.js (the same module the palette's row
  // reads), so the two ways in cannot say different things; this only asks,
  // writes, and shows what came back. A refusal names itself rather than
  // leaving the row silently unchanged.
  const copyChat = (id, options = {}) => {
    const chat = chats?.[id] ?? null
    // The capabilities carry the daemon's own name for a harness this build
    // has none for, so a plugin harness's turns are not signed with a raw id.
    const file = chat ? chatMarkdown(chat, { harnesses: capabilities?.harnesses, ...options }) : null
    if (!file) {
      setCopyNote('Nothing to copy in this chat.')
      return
    }
    const write = navigator.clipboard?.writeText?.(file.text)
    if (!write) {
      setCopyNote('Could not copy: this window has no clipboard.')
      return
    }
    write.then(() => setCopyNote(copiedLine(file))).catch((err) => setCopyNote(errorCopy(err)))
  }

  const copyTitle = (row) => {
    const write = navigator.clipboard?.writeText?.(row.title)
    if (!write) {
      setCopyNote('Could not copy: this window has no clipboard.')
      return
    }
    write.then(() => setCopyNote('Copied the title.')).catch((err) => setCopyNote(errorCopy(err)))
  }

  // The projects a chat can be moved to: out of every project first, then this
  // machine's projects. A chat's project is its folder, so the picker marks the
  // one the chat is in, and the daemon is the one that decides whether the
  // target is real.
  // A chat on another machine moves among that machine's projects, which
  // useMoveChat asks it for as the picker opens.
  const moveTargets = (place) => place.list
    ? [
        { id: 'none', name: 'No project' },
        ...place.list.filter((project) => !folderless(project)).map((project) => ({ id: project.id, name: projectName(project) })),
      ]
    : []

  // Where the chat is now, for the picker's mark: the project holding its
  // folder, or "none" when no project does.
  const currentProject = (row, place) => projectFor(place.list, row.workspace)?.id ?? 'none'

  // Moving a chat: the daemon decides and answers, and this says what it said.
  // A refusal keeps the daemon's own sentence, which names the reason (a turn
  // in flight, a project that is gone) better than anything this file could.
  // The route goes through the console's moveChat (useMoveChat), asked first
  // unless this device said not to.
  const moveTo = (id) => {
    const row = moving?.row
    setMoving(null)
    if (!row) return
    const place = move.placeOf(row)
    const project = id === 'none' ? null : ((place.list ?? []).find((p) => p.id === id) ?? null)
    if (!place.list || id === currentProject(row, place) || (id !== 'none' && folderless(project))) return
    move.moveTo(row, project, place)
  }
  const movingPlace = moving ? move.placeOf(moving.row) : null

  const focusArrangedChat = (id, projectId = null) => requestAnimationFrame(() => {
    const item = document.querySelector(`[data-chat-row="${CSS.escape(id)}"]`)
    const project = projectId == null ? null : document.querySelector(`[data-project-id="${CSS.escape(projectId)}"] .project-head`)
    const target = item ?? project ?? document.querySelector('.sb-list [data-chat-row][tabindex="0"]')
    target?.focus()
  })

  const pinChat = (row) => {
    const unpin = pins.includes(row.id)
    const project = folders.get(projectWorkspace(row))
    rememberRows('chat')
    setPins((current) => togglePin(current, row.id))
    setRevealedChat(unpin ? row.id : null)
    if (unpin) {
      if (byApp) {
        if (appFolded(row.harness)) foldApps({ ...collapsedApps, [row.harness]: false })
      } else if (project) {
        if (folded(project.id)) toggleProject(project.id)
        foldMachine(project.projectMachine, false)
      }
      else if (!project && !chatsExpanded) setChatsFolded(false)
    }
    setCopyNote(unpin ? 'Chat unpinned.' : 'Chat pinned.')
    focusArrangedChat(row.id, project?.id)
  }

  const placeChat = (id, target, restoreFocus = false) => {
    const view = arrangement.current
    const source = { id, group: view.groupsByChat.get(id) }
    const intent = chatDropIntent(source, target, view.searching)
    const list = view.lists.get(target.group)
    if (!intent || !list || (target.id && view.groupsByChat.get(target.id) !== target.group)) return
    if (intent === 'pin') {
      rememberRows('chat')
      setPins((current) => placePin(current, id, target.id, target.side))
      setRevealedChat(null)
      if (source.group !== PINNED) setCopyNote('Chat pinned.')
    } else {
      const key = `${view.mode}:${target.group}`
      // A list on a sort starts from the order it is seen in.
      const previous = (sortOfList(view.chatSort, key) === 'manual' && view.chatOrders[key]) || []
      const next = reorderChatRows(previous, view.drawn[key] ?? [], id, target.id, target.side)
      if (next === previous) return
      rememberRows('chat')
      setChatOrders((current) => ({ ...current, [key]: next }))
      setChatSort((current) => arrangeByHand(current, key))
      setRevealedChat(id)
    }
    if (restoreFocus) focusArrangedChat(id)
  }

  const moveChatWithinList = (id, delta) => {
    const view = arrangement.current
    const group = view.groupsByChat.get(id)
    const shown = view.lists.get(group)?.shown ?? []
    const at = shown.findIndex((row) => row.id === id)
    const neighbor = shown[at + delta]
    if (at >= 0 && neighbor) placeChat(id, { group, id: neighbor.id, side: delta < 0 ? 'before' : 'after' }, true)
  }

  const restoreChatOrder = (group, id) => {
    const view = arrangement.current
    if (view.searching || view.groupsByChat.get(id) !== group) return
    rememberRows('chat')
    setChatSort((current) => followSort(current, `${view.mode}:${group}`))
    setRevealedChat(id)
    setCopyNote(`Sorted ${SORT_WORDS[view.chatSort.sort]}.`)
    focusArrangedChat(id)
  }

  const finishChatDrag = () => {
    setSidebarDraggedChat(null)
    setDragging(null)
    setDropOn(null)
    setRowDrop(null)
  }

  const draggedRow = dragging && order.includes(dragging.id) && rows.find((row) => row.id === dragging.id)
  // An empty shelf is only useful as a target while dragging a chat into it.
  const canDropOnPins = !searching && draggedRow

  // A line indicates placement between rows; it never doubles as a folder move.
  const placementTarget = (group, id = null) => {
    const targetAt = (e) => {
      const rect = e.currentTarget.getBoundingClientRect()
      return { group, id, side: e.clientY < rect.top + rect.height / 2 ? 'before' : 'after' }
    }
    const accepts = (e, target) => acceptsChatDrop(e.dataTransfer?.types) && draggedRow &&
      chatDropIntent({ id: draggedRow.id, group: groupsByChat.get(draggedRow.id) }, target, searching)
    return {
      onDragOver: (e) => {
        const target = targetAt(e)
        if (!accepts(e, target)) return
        e.preventDefault()
        e.stopPropagation()
        e.dataTransfer.dropEffect = 'move'
        if (dropOn !== null) setDropOn(null)
        if (rowDrop?.group !== group || rowDrop.id !== id || rowDrop.side !== target.side) setRowDrop(target)
      },
      onDragLeave: (e) => {
        if (!e.currentTarget.contains(e.relatedTarget) && rowDrop?.group === group && rowDrop.id === id) setRowDrop(null)
      },
      onDrop: (e) => {
        const target = targetAt(e)
        if (!accepts(e, target)) return
        e.preventDefault()
        e.stopPropagation()
        placeChat(draggedRow.id, target)
        finishChatDrag()
      },
    }
  }

  // A drop on a project head (or the Chats title, for none): the row being
  // dragged moves there, asked first, when it runs on the machine whose
  // projects are listed here and it is not already there.
  const canDropIntoProject = (e, project) => !paired && !phoneCloud && projectsAnswered && (!project || !folderless(project)) &&
    acceptsChatDrop(e.dataTransfer?.types) && draggedRow && !project?.projectMachine &&
    dropMoves(localProjects, draggedRow, project, web && draggedRow.executor === machineId ? 'here' : move.accessOf(draggedRow))
  const dropTarget = (project, key) => ({
    onDragOver: (e) => {
      if (!canDropIntoProject(e, project)) {
        if (dropOn === key) setDropOn(null)
        return
      }
      e.preventDefault()
      e.dataTransfer.dropEffect = 'move'
      if (rowDrop !== null) setRowDrop(null)
      if (dropOn !== key) setDropOn(key)
    },
    onDragLeave: (e) => {
      if (!e.currentTarget.contains(e.relatedTarget) && dropOn === key) setDropOn(null)
    },
    onDrop: (e) => {
      if (!canDropIntoProject(e, project)) return
      e.preventDefault()
      finishChatDrag()
      move.moveTo(draggedRow, project, web && draggedRow.executor === machineId ? { list: projects } : undefined)
    },
  })

  // A project is dragged by its heading, but its chats move with the whole
  // block on screen. The separate drag type can never move a chat's folder.
  const projectPlacementTarget = (id) => {
    const sideAt = (e) => {
      const head = e.currentTarget.firstElementChild.getBoundingClientRect()
      return e.clientY < head.top + head.height / 2 ? 'before' : 'after'
    }
    const machineOf = (at) => orderedProjects.find((project) => project.id === at)?.projectMachine
    const accepts = (e, side) => !searching && projectDrag && e.dataTransfer?.types.includes(PROJECT_DRAG_TYPE) && machineOf(projectDrag.id) === machineOf(id) &&
      placeProject(orderedProjects, projectDrag.id, id, side, projectPreferences) !== projectPreferences
    return {
      onDragOver: (e) => {
        if (!projectDrag || !e.dataTransfer?.types.includes(PROJECT_DRAG_TYPE)) return
        const side = sideAt(e)
        if (!accepts(e, side)) {
          if (projectDrag.target === id) setProjectDrag({ id: projectDrag.id })
          return
        }
        e.preventDefault()
        e.dataTransfer.dropEffect = 'move'
        if (projectDrag.target !== id || projectDrag.side !== side) setProjectDrag({ id: projectDrag.id, target: id, side })
      },
      onDragLeave: (e) => {
        if (projectDrag?.target === id && !e.currentTarget.contains(e.relatedTarget)) setProjectDrag({ id: projectDrag.id })
      },
      onDrop: (e) => {
        const side = sideAt(e)
        if (!accepts(e, side) || e.dataTransfer.getData(PROJECT_DRAG_TYPE) !== projectDrag.id) return
        e.preventDefault()
        arrangeProjects(current => placeProject(orderedProjects, projectDrag.id, id, side, current))
        setProjectDrag(null)
      },
    }
  }

  // Right-click on a plugin's tile: open it, or open it in a new split.
  const viewMenuItems = (item) => {
    // Opened from here, in the project that is in front.
    const opened = () => pluginHost.noteOpened(item.key, contextProject)
    const split = (dir, before) => () => {
      opened()
      onSplit(item.key, dir, before)
    }
    return [
      {
        label: 'Open',
        icon: <PluginGlyph name={item.icon} size={14} />,
        onSelect: () => {
          opened()
          onSelect(item.key)
        },
      },
      ...(onSplit && !isMobile
        ? [
            { divider: true },
            { header: 'Split' },
            { label: 'Split right', inline: true, icon: <ArrowRight size={14} />, disabled: canSplitChat && !canSplitChat(item.key, 'row', false), onSelect: split('row', false) },
            { label: 'Split down', inline: true, icon: <ArrowDown size={14} />, disabled: canSplitChat && !canSplitChat(item.key, 'col', false), onSelect: split('col', false) },
            { label: 'Split left', inline: true, icon: <ArrowLeft size={14} />, disabled: canSplitChat && !canSplitChat(item.key, 'row', true), onSelect: split('row', true) },
            { label: 'Split up', inline: true, icon: <ArrowUp size={14} />, disabled: canSplitChat && !canSplitChat(item.key, 'col', true), onSelect: split('col', true) },
          ]
        : []),
    ]
  }

  const popoutSet = useMemo(() => new Set(popoutChatIds ?? []), [popoutChatIds])
  // Right-click on a chat, or its "...": what the list does with its row, the
  // splits, then the chat's own menu, the one list every place shares. An open
  // chat adds what only it can do. `at` is where the menu opened: the move
  // picker opens there too, because the menu itself is gone by then.
  const menuItems = (row, at = null) => {
    const split = (dir, before) => () => onSplit(row.id, dir, before)
    const canSplit = onSplit && !isMobile
    // Read once, so the label and the icon cannot disagree about the row.
    const pinned = pins.includes(row.id)
    const poppedOut = popoutSet.has(row.id)
    const group = groupsByChat.get(row.id)
    const shown = lists.get(group)?.shown ?? []
    const position = shown.findIndex((chat) => chat.id === row.id)
    // Only a list that left the sort the others follow can go back to it.
    const strayed = chatSort.sort !== 'manual' && chatSort.manual.includes(`${mode}:${group}`)
    const before = [
      { label: 'Open', icon: <ChatCircle size={14} />, onSelect: () => openChat(row) },
      ...(nativeLinks?.has(row.id) ? [{ label: 'View original history', icon: <ClockCounterClockwise size={14} />, onSelect: () => onSelect(nativeLinks.get(row.id)) }] : []),
      // Pinning is an arrangement of the list, like Open is a way into the
      // chat: it sits at the top, before the edit and split rows, and it is
      // the one action whose label is the row's own state.
      {
        label: pinned ? 'Unpin' : 'Pin',
        icon: pinned ? <PushPinSlash size={14} /> : <PushPin size={14} />,
        onSelect: () => pinChat(row),
      },
      ...(!searching && position >= 0 ? [
        ...(shown.length > 1 ? [
          { label: 'Move up', icon: <ArrowUp size={14} />, disabled: position === 0, onSelect: () => moveChatWithinList(row.id, -1) },
          { label: 'Move down', icon: <ArrowDown size={14} />, disabled: position === shown.length - 1, onSelect: () => moveChatWithinList(row.id, 1) },
        ] : []),
        ...(strayed ? [{ label: `Sort ${SORT_WORDS[chatSort.sort]}`, icon: <ClockCounterClockwise size={14} />, onSelect: () => restoreChatOrder(group, row.id) }] : []),
      ] : []),
      // Marking by hand, in the direction the row is drawn in: a chat with a
      // quiet mark offers to clear it, a read one offers to bring the mark
      // back (the person saw it on another device, or wants a reminder to
      // return). It sits beside Open because it is a look-level action on the
      // row, above the edit and split rows; the write goes through the same
      // remember path every other seen change uses.
      {
        label: unread.has(row.id) ? 'Mark as read' : 'Mark as unread',
        icon: unread.has(row.id) ? <CheckCircle size={14} /> : <Circle size={14} />,
        onSelect: () =>
          remember(markSeen(seenRef.current, row.id, row.updatedAt, unread.has(row.id) ? 'read' : 'unread')),
      },
      ...(canSplit && !row.native
        ? [
            { divider: true },
            { header: 'Split' },
            { label: 'Split right', inline: true, icon: <ArrowRight size={14} />, disabled: canSplitChat && !canSplitChat(row.id, 'row', false), onSelect: split('row', false) },
            { label: 'Split down', inline: true, icon: <ArrowDown size={14} />, disabled: canSplitChat && !canSplitChat(row.id, 'col', false), onSelect: split('col', false) },
            { label: 'Split left', inline: true, icon: <ArrowLeft size={14} />, disabled: canSplitChat && !canSplitChat(row.id, 'row', true), onSelect: split('row', true) },
            { label: 'Split up', inline: true, icon: <ArrowUp size={14} />, disabled: canSplitChat && !canSplitChat(row.id, 'col', true), onSelect: split('col', true) },
          ]
        : []),
    ]
    const copyable = (options) => canCopyChat(chats?.[row.id], options)
    const rights = chatRights(row, { web, paired, ofBot: Boolean(row.botId), cloudReady: signedIn(cloud) })
    return aroundMenu(before, chatMenuItems({
      ...openChatActions(row.id),
      // An open App history knows its unsent settings. Closed chats need
      // no mounted header to join Cloud.
      sync: rights.sync && (openChatActions(row.id).sync ?? syncing.menuItem(row)),
      leave: rights.move && moveAway(row),
      // An open chat knows whether it is shared, and brings Stop sharing.
      share: openChatActions(row.id).share ?? (sharing.allowed(row, !paired && !row.native) && { onSelect: () => sharing.ask(row) }),
      popout: onPopOut && !isMobile && !row.native && { label: poppedOut ? 'Focus separate window' : 'Open in new window', onSelect: () => onPopOut(row.id) },
      rename: onRenameChat && !row.native && { onSelect: () => onRenameChat(row.id) },
      // An open chat brings its own, and says there what went wrong.
      'new-title': openChatActions(row.id)['new-title'] ?? (onRenameChat && !paired && titleWriter(row, { capabilities, lastCapabilities, thisDevice })
        && newTitleRow(titling?.has(row.id), () => regenerateTitle(row.id).catch((err) => setCopyNote(errorCopy(err))))),
      // Only once the projects list has answered: before that the picker could
      // only say "No project", and a move would be a guess.
      move: (row.projectMachine ? catalogById.get(row.executor)?.projects : projectsAnswered) && !paired && !row.native && {
        onSelect: () => {
          move.prepare(row)
          setMoving({ row, at })
        },
      },
      // A chat with nothing to write here gets no row, rather than one that
      // answers "nothing to copy" after a press.
      'copy-clean': copyable({ conversationOnly: true }) && { onSelect: () => copyChat(row.id, { conversationOnly: true }) },
      copy: copyable() && { onSelect: () => copyChat(row.id) },
      'copy-title': { onSelect: () => copyTitle(row) },
      archive: !paired && { onSelect: () => archive(row.id) },
      delete: !paired && !row.native && { onSelect: () => deletion.ask(row) },
    }))
  }

  // One project: its head, and its chats under it.
  const projectSection = ({ project, items }) => {
    const isCollapsed = folded(project.id)
    const plan = projectPlans.get(project.id)
    const pinnedCount = pinnedIn.get(project.id) ?? 0
    // One reader of a project's name: projects.js owns the rule (and
    // answers "project" for a project whose folders are gone, where the
    // inline split this replaced would have thrown). A head whose name another
    // head also carries says which folder it is: two folders that end in the same
    // basename were otherwise identical rows, Remove and New chat included.
    const name = projectName(project)
    // A project whose folder is gone is not a live project called "project": its
    // chats have already fallen to the flat list, and there is nothing on disk to
    // point at, so the head says what it is.
    const folderIsGone = folderless(project)
    const shownName = folderIsGone ? 'A project with no folder' : name
    const duplicated = sharedNames.get(project.projectMachine)?.has(name)
    const nameSuffix = duplicated ? project.folders?.[0] : null
    const isArmed = !paired && rowIsArmed(armed, project.id)
    const isPinned = projectPreferences.pins.includes(project.id)
    const canDragProject = !phone && !isArmed && !searching && orderedProjects.some(other =>
      other.id !== project.id && other.projectMachine === project.projectMachine && projectPreferences.pins.includes(other.id) === isPinned)
    // What a folded head says of the chats it hides, workers included, or
    // null: their number and the most pressing state among them, so the
    // fold never hides a failure or a chat that waits.
    const chatCount = pinnedCount + items.reduce((n, row) => n + 1 + teamSize(row), 0)
    const held = projectLine({
      chats: chatCount,
      waiting: waitingIn.get(project.id) ?? 0,
      ...heldStates(items.flatMap(withTeam)),
    }, { collapsed: isCollapsed })
    const heldWords = held?.map((part) => part.text).join(', ')
    const heldMark = !isCollapsed ? null
      : held?.find((part) => part.kind !== 'chats')?.kind ?? (unreadIn.has(project.id) ? 'unread' : null)
    return (
      <section
        key={project.id}
        data-project-id={project.id}
        data-project-machine={project.projectMachine}
        data-menu-open={menu?.projectId === project.id ? 'true' : undefined}
        data-insertion={projectDrag?.target === project.id ? projectDrag.side : undefined}
        data-project-dragging={projectDrag?.id === project.id ? 'true' : undefined}
        className={`project${isArmed ? ' armed' : ''}${dropOn === project.id ? ' mv-drop' : ''}`}
        {...projectPlacementTarget(project.id)}
        // Focus or a click leaving the row is a decision to keep it:
        // the armed state never survives a look away.
        onBlur={(e) => {
          if (isArmed && !e.currentTarget.contains(e.relatedTarget)) {
            setArmed(clearRow())
          }
        }}
      >
        <button
          className="project-head"
          {...dropTarget(project, project.id)}
          draggable={canDragProject}
          title={[heldWords, canDragProject && 'Drag to reorder projects'].filter(Boolean).join('. ') || undefined}
          onDragStart={(e) => {
            if (!canDragProject) { e.preventDefault(); return }
            e.dataTransfer.setData(PROJECT_DRAG_TYPE, project.id)
            e.dataTransfer.effectAllowed = 'move'
            setMenu(null)
            setProjectDrag({ id: project.id })
          }}
          onDragEnd={() => setProjectDrag(null)}
          // Something inside is unread: the mark is the quiet step, and it
          // never carries a count of its own. The line beside the name is
          // the head's own sentence about what the project holds, below.
          data-unread={unreadIn.has(project.id) ? 'true' : undefined}
          onClick={() => toggleProject(project.id)}
          onContextMenu={(e) => {
            e.preventDefault()
            setMenu({ x: e.clientX, y: e.clientY, projectId: project.id, items: projectMenuItems(project, shownName, folderIsGone) })
          }}
          aria-expanded={!isCollapsed}
        >
          <span className={`project-caret${isCollapsed ? ' closed' : ''}`}>
            <CaretDown size={14} />
          </span>
          {isPinned && <PushPin size={14} className="sb-project-pin" aria-label="Pinned project" />}
          <span className="project-name pv">{shownName}</span>
          {nameSuffix && (
            <span className="project-count-part project-folder pv" title={nameSuffix}>
              {nameSuffix}
            </span>
          )}
          {isCollapsed && <StatusMark mark={heldMark} />}
          {held && (
            <span className="project-count" aria-hidden="true">{chatCount > 0 ? chatCount : null}</span>
          )}
          {held && <span className="attention-a11y">{heldWords}</span>}
        </button>
        {isArmed ? (
          <>
            {/* The trash is replaced in place by the word that acts, so
                a second press is a press on the same spot and cannot
                land on the `+` two pixels away. It is always visible
                while armed (a hover-only confirm is easy to miss) and
                Escape keeps. The line under it says what the press
                does; one fragment holds the pair, because a ternary
                branch is one expression. */}
            <button
              type="button"
              className="sb-unregister"
              autoFocus
              title="Remove this project from the list. Its chats move to Chats; the folder on disk is not touched."
              aria-label={`Remove ${shownName}`}
              aria-describedby="sb-unregister-note"
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault()
                  setArmed(clearRow())
                }
              }}
              onClick={async () => {
                setArmed(clearRow())
                try {
                  await removeProject(project.remoteProjectId ?? project.id, project.projectMachine ?? null)
                } catch (err) { setCopyNote(errorCopy(err)) }
              }}
            >
              Remove
            </button>
            <p className="sb-unregister-note" id="sb-unregister-note">
              Its chats move to Chats. The folder on disk is not touched.
            </p>
          </>
        ) : (
          <>
            {/* Match keyboard order to the visible actions: menu,
                then the new-chat shortcut at the far right. */}
            <button
              type="button"
              className="sb-project-more"
              title="Project actions"
              aria-label={`Actions for project ${shownName}`}
              aria-haspopup="menu"
              aria-expanded={menu?.projectId === project.id}
              onClick={e => {
                setMenu({ anchor: e.currentTarget, projectId: project.id, items: projectMenuItems(project, shownName, folderIsGone) })
              }}
            >
              <DotsThree size={20} weight="bold" />
            </button>
            <button
              type="button"
              className="sb-project-new"
              title={machineAway(project.projectMachine) ? `${machineName(project.projectMachine)} is offline` : `New chat in ${shownName}`}
              aria-label={`New chat in ${shownName}`}
              disabled={machineAway(project.projectMachine)}
              onClick={() => newChatInProject(project)}
            >
              <Plus size={20} weight="bold" />
            </button>
          </>
        )}
        <MotionFold open={!isCollapsed}>{!isCollapsed && (
          <div className="project-chat-list" data-project-reveal={!searching && revealedProject === project.id ? '' : undefined}>
            {items.length === 0 && (
              canShowChatSkeleton && !folderIsGone && !query.trim() && !pinnedCount ? (
                <SidebarSkeleton area="chats" nested>Loading your chats...</SidebarSkeleton>
              ) : (
                <p className="sb-empty sb-project-empty">
                  {folderIsGone
                    ? (paired ? "This project's folder is gone." : "This project's folder is gone. Remove the project to clear it.")
                    : query.trim()
                      ? 'No chats match this search.'
                      : relocatedChatsLine(pinnedCount)
                        ?? (sessionsAnswered ? 'No chats yet' : chatLoadText)}
                </p>
              )
            )}
            {plan.shown.map((row) => chatRow(row, projectGroup(project.id)))}
            {plan.next > 0 && moreLine(project.id, plan)}
          </div>
        )}</MotionFold>
      </section>
    )
  }

  // The heading over one computer's projects, for an account with several.
  const machineName = (machine) => machine ? catalogById.get(machine)?.name || 'Computer'
    : web ? deviceName(devices, ownMachine) : 'This computer'
  const machineMenuItems = (machine) => {
    const at = machine ?? (web ? ownMachine : null)
    const away = machineAway(machine)
    return [
      { label: 'New chat', icon: <Plus size={14} />, disabled: away, onSelect: () => onNewChatOn(at) },
      { label: 'Add a project', icon: <FolderPlus size={14} />, disabled: away, onSelect: () => onNewChatOn(at, { addProject: true }) },
      ...((machine ?? ownMachine) && onOpenMachine ? [{ divider: true }, { label: 'Open machine', icon: <Desktop size={14} />, onSelect: () => onOpenMachine(machine ?? ownMachine) }] : []),
    ]
  }
  const machineHead = (machine, groups, isFolded) => {
    const name = machineName(machine)
    const note = machine && !guess ? machineNote(catalogById.get(machine), connection.state === 'connected') : null
    const held = groups.flatMap(({ items }) => items.flatMap(withTeam))
    const heldLine = projectLine({ chats: held.length, waiting: held.filter(isAttentionRow).length, ...heldStates(held) }, { collapsed: isFolded })
    const heldWords = heldLine?.map((part) => part.text).join(', ')
    const menuOpen = menu?.machineHead === (machine ?? HERE)
    const open = (at) => setMenu({ ...at, machineHead: machine ?? HERE, label: name, items: machineMenuItems(machine) })
    return (
      <div className="sb-machine" data-machine-head={machine ?? HERE} data-menu-open={menuOpen ? 'true' : undefined}>
        <button type="button" className="sb-machine-head" aria-expanded={!isFolded} title={[name, heldWords].filter(Boolean).join('\n')}
          onClick={() => foldMachine(machine, !isFolded)}
          onContextMenu={(e) => { e.preventDefault(); if (onNewChatOn) open({ x: e.clientX, y: e.clientY }) }}>
          <span className={`sb-machine-name${machine || web ? ' pv' : ''}`}>{name}</span>
          {note && <span className="sb-machine-note">{note}</span>}
          <span className={`project-caret${isFolded ? ' closed' : ''}`}><CaretDown size={12} /></span>
          {isFolded && <StatusMark mark={heldLine?.find((part) => part.kind !== 'chats')?.kind ?? (listHasUnread(held, unread) ? 'unread' : null)} />}
          {heldLine && <span className="project-count" aria-hidden="true">{held.length}</span>}
          {heldLine && <span className="attention-a11y">{heldWords}</span>}
        </button>
        {onNewChatOn && <>
          <button type="button" className="sb-project-more" title="Machine actions" aria-label={`Actions for ${name}`} aria-haspopup="menu" aria-expanded={menuOpen}
            onClick={(e) => open({ anchor: e.currentTarget })}><DotsThree size={20} weight="bold" /></button>
          <button type="button" className="sb-project-new" title={machineAway(machine) ? `${name} is offline` : `New chat on ${name}`} aria-label={`New chat on ${name}`} disabled={machineAway(machine)}
            onClick={() => onNewChatOn(machine ?? (web ? ownMachine : null))}><Plus size={20} weight="bold" /></button>
        </>}
      </div>
    )
  }

  // The line under a list that has more to show. A page control, not a chat
  // row: the list's one Tab stop stays on the rows, and this line is reachable
  // like the head's own buttons. It reveals the rest of this list for this
  // session. After the count, a hint says what the rows it leaves out are up
  // to, workers included - a failure in red, a running turn quietly - and an
  // unread row among them lifts the line one text tier, the list heads' quiet
  // mark (ported from br-sidebar b941184's dot on the line).
  const moreLine = (key, plan) => {
    const hint = moreHint(plan.hidden.flatMap(withTeam))
    return (
      <button
        type="button"
        className="sb-more"
        data-unread={listHasUnread(plan.hidden, unread) ? 'true' : undefined}
        onClick={() => showMore(key)}
      >
        Show {plan.next} more
        {hint && (
          <span className="sb-more-hint">
            {hint.map((part) => (
              <span
                key={part.kind}
                className={`project-count-part${part.kind === 'waiting' ? ' is-waiting' : ''}${part.kind === 'failed' ? ' is-failed' : ''}`}
              >
                {part.text}
              </span>
            ))}
          </span>
        )}
      </button>
    )
  }

  // A double click on a row's name opens the rename dialog, the same one the
  // menu's Rename opens (ported from br-sidebar 4160f65, which made the name a
  // field in place; main renames in the shell's dialog). Desktop only: a phone
  // has no double click, and the web console offers no rename. The two clicks
  // inside it still open the chat, so the dialog opens over the chat it names.
  const renameOnDoubleClick = (id) =>
    onRenameChat && !isMobile && !paired
      ? (e) => {
          e.preventDefault()
          onRenameChat(id)
        }
      : undefined

  // A row, and under it its team when it leads one: the workers indented
  // behind a 1px line, foldable from the lead's caret.
  const chatRow = (row, group = null) => {
    const workers = nest.kids.get(row.id) ?? []
    if (!workers.length) return chatItem(row, 0, false, group)
    const open = teamOpen(row.id)
    return (
      <div key={row.id} className="chat-branch" data-insertion={rowDrop?.id === row.id ? rowDrop.side : undefined}>
        {chatItem(row, workers.length, open, group)}
        <MotionFold open={open}>{open && <div className="chat-team">{workers.map((worker) => chatRow(worker))}</div>}</MotionFold>
      </div>
    )
  }

  const openChatMenu = (row, anchor) => {
    const rect = anchor.getBoundingClientRect()
    setMenu({ anchor, chatId: row.id, items: menuItems(row, { x: rect.left, y: rect.bottom }) })
  }

  const chatItem = (row, workerCount, open, group) => (
    <ComponentBoundary key={row.id} label="Chat row"
      fallback={<button type="button" className="chat-row" onClick={() => openChat(row)}>Open chat</button>}>
      <RenderPart render={() => renderChatItem(row, workerCount, open, group)} />
    </ComponentBoundary>
  )

  // What a row has no room to say, one fact a line under its whole name: the
  // project of a pinned chat and the worktree a chat works in.
  const homeName = (row) => {
    const project = folders.get(projectWorkspace(row))
    return project ? projectName(project) : null
  }
  const rowTitle = (row, group) => {
    const here = !row.device || (web && row.executor === machineId)
    const project = byApp || group === PINNED ? folders.get(projectWorkspace(row)) : null
    const place = here && row.workspace ? placeWords(placeOf(row.workspace)) : null
    return [row.title, project && `In ${projectName(project)}`, machineMark && row.device && `On ${row.device}`, place?.worktree && place.title, holdsMessage(row) && markLabel(waitingToGo.has(row.id) ? 'held' : 'unsent')].filter(Boolean).join('\n')
  }

  // One chat in Needs you: the same chat as its row in the list, with what it
  // asks. The first is the dock's Tab stop and the arrows move between them.
  const attentionItem = (row, i) => (
    <ComponentBoundary key={row.id} label="Chat row"
      fallback={<button type="button" className="chat-row" onClick={() => openChat(row)}>Open chat</button>}>
      <div className="chat-item attention-item" data-menu-open={menu?.chatId === row.id ? 'true' : undefined}
        onContextMenu={(e) => {
          e.preventDefault()
          setMenu({ x: e.clientX, y: e.clientY, chatId: row.id, items: menuItems(row, { x: e.clientX, y: e.clientY }) })
        }}>
        <button type="button" className={`chat-row${row.id === navigationHighlight ? ' active' : ''}`}
          data-attention-row={row.id}
          tabIndex={i === 0 ? 0 : -1}
          aria-current={row.id === active ? 'page' : undefined}
          aria-keyshortcuts="Shift+F10"
          onKeyDown={(e) => {
            if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
              e.preventDefault()
              e.stopPropagation()
              openChatMenu(row, e.currentTarget)
              return
            }
            if (e.altKey || e.ctrlKey || e.metaKey) return
            const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: needs.count - 1 }[e.key]
            if (to === undefined) return
            e.preventDefault()
            e.currentTarget.closest('.sb-needs').querySelectorAll('[data-attention-row]')[to]?.focus()
          }}
          onClick={() => openChat(row)}>
          <AttentionRowContent
            row={row}
            pinned={pins.includes(row.id)}
            synced={mode === 'local' && row.synced}
            onRename={renameOnDoubleClick(row.id)}
          />
        </button>
        <button
          type="button"
          aria-haspopup="menu"
          aria-expanded={menu?.chatId === row.id}
          aria-label={`Actions for ${row.title}`}
          className="chat-more"
          title={phone ? 'Chat actions' : 'Chat actions (Shift+F10)'}
          tabIndex={-1}
          onClick={(e) => openChatMenu(row, e.currentTarget)}
        >
          <DotsThree size={20} weight="bold" />
        </button>
      </div>
    </ComponentBoundary>
  )

  // Under its computer's heading a chat does not name the computer again.
  const namesMachine = (row, group) => machineMark && row.device &&
    !(machineHeads && row.leadMachine === undefined && group !== PINNED && folders.has(projectWorkspace(row)))
  const renderChatItem = (row, workerCount, open, group) => (
    <div
      key={row.id}
      className={`chat-item${workerCount > 0 ? ' chat-item--lead' : ''}`}
      data-menu-open={menu?.chatId === row.id ? 'true' : undefined}
      data-insertion={!workerCount && rowDrop?.id === row.id ? rowDrop.side : undefined}
      data-dragging={dragging?.id === row.id ? 'true' : undefined}
      {...(group ? placementTarget(group, row.id) : {})}
      // A chat is a thing you can drag into a pane: the middle opens it
      // there, an edge band splits. Right-click and the palette still do
      // the same job for anyone who never drags.
      draggable={!phone && !row.native}
      onDragStart={(e) => {
        // Both types: the private one is what the panes look for (a text
        // selection carries text/plain too), the prefixed one is what a
        // reader from an older build understands.
        e.dataTransfer.setData(CHAT_DRAG_TYPE, row.id)
        e.dataTransfer.setData('text/plain', chatDragPayload(row.id))
        e.dataTransfer.effectAllowed = 'move'
        setSidebarDraggedChat(row.id)
        setMenu(null)
        setDragging(row)
      }}
      onDragEnd={finishChatDrag}
      onContextMenu={(e) => {
        e.preventDefault()
        // The rows are built here, once, and kept with the menu. A menu must
        // not change under the person: the copy row is gated on the chat's
        // transcript being in this window, and a transcript arriving while the
        // menu is open would otherwise insert a row and shift every later one
        // (the menu highlights by index), moving the target under the keyboard.
        setMenu({
          x: e.clientX,
          y: e.clientY,
          chatId: row.id,
          items: menuItems(row, { x: e.clientX, y: e.clientY }),
        })
      }}
    >
      <button
        className={`chat-row${row.id === navigationHighlight ? ' active' : ''}`}
        // A lead's status speaks for its team too, folded or not.
        data-status={workerCount > 0 ? rolled(row) : row.status}
        // The quiet mark: a brighter name, and a dot in the status slot while
        // nothing more pressing is in it.
        data-unread={unread.has(row.id) ? 'true' : undefined}
        // Still listed, though the filter no longer asks for it.
        data-held={matches && !matches.has(row.id) && row.id !== active ? '' : undefined}
        // The row's tooltip while its stream is between attempts: the same
        // word the pane header shows, so a transcript that stopped is not read
        // as an agent still thinking. No dot, no status change.
        title={reconnecting?.[row.id] ? `${row.title} - ${RECONNECTING}` : rowTitle(row, group)}
        // The list's single Tab stop lives on one row (see rovingRow); the
        // arrows walk the whole list from wherever focus is, Home and End go
        // to the ends, and Enter is the button's own.
        data-chat-row={row.id}
        tabIndex={rovingRow === row.id ? 0 : -1}
        aria-current={row.id === active ? 'page' : undefined}
        aria-keyshortcuts="Shift+F10"
        onFocus={() => {
          setRovingId(row.id)
          // Remember whose row held the keyboard: the effect above uses this to
          // tell "the row went under the keyboard" from "the person moved on".
          focusedRow.current = row.id
          focusedRowNode.current = document.activeElement
        }}
        onKeyDown={(e) => {
          if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
            e.preventDefault()
            e.stopPropagation()
            openChatMenu(row, e.currentTarget)
            return
          }
          // Alt+Down opens the next chat (shortcuts.js); the plain arrows walk.
          if (e.altKey || e.ctrlKey || e.metaKey) return
          const to = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : e.key === 'Home' ? 'first' : e.key === 'End' ? 'last' : null
          if (to == null) return
          e.preventDefault()
          moveRoving(row.id, to)
        }}
        onClick={() => openChat(row)}
      >
        <span className="chat-app">{row.harness && <HarnessMark harness={row.harness} size={phone ? 20 : 16} />}</span>
        <div className="chat-titles">
          <div className="chat-title-line">
            {/* A name reads in its own direction from beside the App mark. */}
            <span className="chat-title pv" dir="auto" data-titling={titling?.has(row.id) || undefined} onDoubleClick={renameOnDoubleClick(row.id)}><RowTitle row={row} /></span>
            {mode === 'local' && row.synced && (
              // The mark describes the sync setting, not a confirmed delivery.
              <Cloud size={11} className="chat-synced" aria-label="Syncs to your devices" />
            )}
            {/* A worker under its lead is where its lead is. */}
            {byApp && group && !(phone && mode === 'cloud') && homeName(row) && <span className="chat-place pv">{homeName(row)}</span>}
            {popoutSet.has(row.id) && (
              <span className="chat-popout" title="Open in separate window" aria-label="Open in separate window">
                <ArrowSquareOut size={11} />
              </span>
            )}
          </div>
          {phone && mode === 'cloud' && (namesMachine(row, group) || (byApp && homeName(row))) && (
            <span className="chat-device pv">{[byApp && homeName(row), namesMachine(row, group) && row.device].filter(Boolean).join(' · ')}</span>
          )}
        </div>
        {/* The title has the row. Its computer is two letters after it, and its
            name is in the row's tooltip. */}
        {!phone && namesMachine(row, group) && (
          <span className="chat-machine pv" role="img" aria-label={`On ${row.device}`}>{machineMark.get(row.executor)}</span>
        )}
        <StatusMark mark={chatMark(workerCount > 0 ? teamOf(row) : [row], unread.has(row.id), holdsMessage(row))} />
      </button>
      {/* A lead folds its workers away; its status keeps saying what is
          under it. */}
      {workerCount > 0 && (
        <button
          type="button"
          className="chat-fold"
          tabIndex={-1}
          title={open ? 'Fold its workers' : `Show its ${workerCount} worker${workerCount === 1 ? '' : 's'}`}
          aria-label={open ? 'Fold its workers' : 'Show its workers'}
          aria-expanded={open}
          onClick={() => {
            if (revealedBranch.has(row.id)) setRevealedChat(null)
            setFoldedTeams((f) => ({ ...f, [row.id]: open }))
          }}
        >
          <CaretDown size={12} aria-hidden="true" className={`chat-fold-caret${open ? '' : ' closed'}`} />
        </button>
      )}
      {!phone && (
        <button
          type="button"
          className="chat-quick-pin"
          tabIndex={-1}
          title={pins.includes(row.id) ? 'Unpin chat' : 'Pin chat'}
          aria-label={pins.includes(row.id) ? `Unpin ${row.title}` : `Pin ${row.title}`}
          onClick={() => pinChat(row)}
        >
          {pins.includes(row.id) ? <PushPinSlash size={14} /> : <PushPin size={14} />}
        </button>
      )}
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={menu?.chatId === row.id}
        aria-label={`Actions for ${row.title}`}
        className="chat-more"
        title={phone ? 'Chat actions' : 'Chat actions (Shift+F10)'}
        tabIndex={-1}
        onClick={(e) => openChatMenu(row, e.currentTarget)}
      >
        <DotsThree size={20} weight="bold" />
      </button>
    </div>
  )

  // Teams is a place, not a connection: choosing it opens the one Teams page,
  // and the switch shows it chosen for as long as that page is in front. It is
  // there from the first paint (not when the team list arrives), so the switch
  // never grows a column under the pointer. A dot says a team is waiting for
  // you: an invitation, or a team open to your company's domain.
  const modes = [
    ...(!isMobile && !web ? [['local', 'Local', House]] : []),
    ['cloud', 'Cloud', Cloud],
    ...(!paired ? [['teams', 'Teams', UsersThree]] : []),
  ]
  const selectedMode = active === 'teams' ? 'teams' : mode
  const waiting = teamOffers > 0
    ? `${teamOffers} ${teamOffers === 1 ? 'team is' : 'teams are'} waiting for you`
    : teamNews ? 'a chat was shared with you' : null
  const modeSwitch = modes.length > 1 && (
    <div
      className="mode-switch"
      role="group"
      aria-label="Sidebar mode"
      style={{
        gridTemplateColumns: `repeat(${modes.length}, minmax(0, 1fr))`,
        '--selected-column': modes.findIndex(([id]) => id === selectedMode),
      }}
    >
      {modes.map(([id, label, Icon], column) => {
        const dot = id === 'teams' && waiting
        return (
          <button type="button" key={id} className={selectedMode === id ? 'on' : ''} aria-pressed={selectedMode === id}
            title={dot ? `Teams: ${waiting}` : undefined} aria-description={dot || undefined}
            style={{ gridColumn: column + 1 }} onClick={() => onMode(id)}>
            <Icon size={17} aria-hidden="true" />{label}
            {dot && <span className="mode-dot" aria-hidden="true" />}
          </button>
        )
      })}
    </div>
  )
  // Bots stays above the list; the other tools scroll away with it.
  const usable = visibleToolsForMode(tools, capabilities)
  // A phone keeps every tool together, so its chats start higher up.
  const { fixed, scrolling } = phone ? { fixed: [], scrolling: usable } : splitShortcuts(usable)
  const offered = (id) => (id !== 'browser' || onBrowser) && (id !== 'machines' || machineShortcut || mode === 'cloud')
    && shortcutShown(id, { web }) && visibleToolsForMode([id], capabilities).length > 0
  const more = moreTools({ shown: usable, offered })
  const toggleTool = (id) => {
    const next = toggleShortcut(tools ?? [], id)
    if (savePrefs({ sidebar_tools: next })) onToolsChange(next)
    else setCopyNote('Could not save the sidebar on this device.')
  }
  const unpinMenu = onToolsChange && ((event, id) => {
    event.preventDefault()
    setMenu({ x: event.clientX, y: event.clientY, label: 'Sidebar shortcut', items: [
      { label: 'Unpin from sidebar', icon: <PushPinSlash size={14} />, onSelect: () => toggleTool(id) },
    ] })
  })
  const machineMenu = unpinMenu && (event => unpinMenu(event, 'machines'))
  const openTool = (id) => {
    if (id === 'machines' && machineShortcut) return setMenu({ scopePicker: true, anchor: menu.anchor })
    if (id === 'browser') return onBrowser()
    return onSelect(id)
  }
  const openMore = (e) => {
    if (menu?.more) return setMenu(null)
    setMenu({ more: true, anchor: e.currentTarget, label: 'More tools' })
  }
  // The submenu is addressed by index, including on the phone's Back page.
  // Keep it first as groups appear and disappear, and read checks live.
  const moreItems = () => [
    ...(onToolsChange ? [{
      label: 'Customize sidebar',
      icon: <PushPin size={14} />,
      submenu: moreTools({ offered }).flatMap(({ items }) => items.map(({ id, label }) => ({
        label, icon: <ToolIcon id={id} />, checked: usable.includes(id), many: true, keepOpen: true,
        onSelect: () => toggleTool(id),
      }))),
    }] : []),
    ...more.flatMap(({ label, items }) => [
      { header: label },
      ...items.map((item) => ({ label: item.label, icon: <ToolIcon id={item.id} />, onSelect: () => openTool(item.id) })),
    ]),
  ]
  if (botSlot) {
    return <aside className={`sidebar${open ? '' : ' collapsed'}`} aria-label="Bots" inert={!open} ref={botSlot} />
  }
  return (
    <aside className={`sidebar${open ? '' : ' collapsed'}`} inert={phone && !open} {...cutTitle.events}>
      <div className="sb-actions">
        {!phone && modeSwitch}
        <div className="sb-start">
          {/* A phone's New chat is in the footer, where the thumb is. */}
          {!phone && <button className="side-tile" onClick={() => onSelect('new')} title={hintNew('New chat')}>
            <Plus size={20} weight="bold" />
            New chat
          </button>}
          {!inlineSearch && (
            <button type="button" className="sb-search-launch" onClick={e => onOpenSearch(projects, e.detail > 0)}
              aria-label="Search everything" aria-haspopup="dialog"
              title={paletteKey ? `Search everything (${paletteKey})` : 'Search everything'}>
              <MagnifyingGlass size={18} weight="bold" aria-hidden="true" />
              {phone && <span>Search</span>}
            </button>
          )}
        </div>
        {inlineSearch && <label
          className="side-tile search"
          onFocusCapture={() => setSearchFocused(true)}
          onBlurCapture={({ currentTarget, relatedTarget }) => {
            if (!currentTarget.contains(relatedTarget)) setSearchFocused(false)
          }}
        >
          <MagnifyingGlass className="search-icon" size={16} weight="bold" />
          <input
            ref={searchRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              // Esc in the search clears it, then leaves it.
              if (e.key === 'Escape') {
                e.preventDefault()
                if (query) setQuery('')
                else e.currentTarget.blur()
              }
            }}
            placeholder="Search"
            aria-label="Search projects and chats"
            title={hintSearch('Search chats')}
            spellCheck={false}
          />
          {query && (
            <SearchResetButton variant="rail" onClear={() => setQuery('')} inputRef={searchRef} />
          )}
        </label>}
        {filterProject && (
          <div className="sb-project-filter">
            <FolderSimple size={13} />
            <span className="pv">{projectName(filterProject)}</span>
            <button type="button" aria-label="Clear project filter" title="Clear project filter" onClick={() => setProjectFilter(null)}><X size={14} aria-hidden="true" /></button>
          </div>
        )}
        {phone && modeSwitch}
        <SidebarTools active={navigationHighlight} onSelect={onSelect} tools={fixed} onUnpin={unpinMenu} label="Bots" paired={paired} web={web} />
      </div>

      {/* Not inside the list: the row that went is gone from whichever group
          held it, so there is no stable place there to put its way back, and a
          line that scrolls out of view is a line nobody reads. The notes lie
          over the end of the list, so coming and going they move no row. */}
      <div className="sb-notes">
      {undo && (
        <div className="chat-undo" role="status">
          <span className="chat-undo-text pv">Archived “{undo.title}”</span>
          <button
            type="button"
            className="chat-undo-act"
            aria-label={`Undo archiving ${undo.title}`}
            onClick={undoArchive}
          >
            Undo
          </button>
        </div>
      )}

      {/* The copy's answer, in the same slot and the same voice as the archive
          line above: one sentence, announced rather than shown as a toast. It
          is the sidebar's own line, so it stays where the row that asked is. */}
      {copyNote && (
        <div className="chat-undo" role="status">
          <span className="chat-undo-text pv">{copyNote}</span>
        </div>
      )}
      </div>

      <div className="attention-a11y" role="status">
        {needs.count > 0 ? `${needs.count} ${needs.count === 1 ? 'chat needs' : 'chats need'} your attention` : ''}
      </div>
      <nav className="sb-list" aria-label="Workspace, projects and chats" ref={listRef} onClickCapture={followSelection}
        onPointerEnter={() => setInList((now) => ({ ...now, pointer: true }))}
        onPointerLeave={() => setInList((now) => ({ ...now, pointer: false }))}
        onFocus={({ target }) => setInList((now) => ({ ...now, keyboard: target.matches(':focus-visible') && target.closest('.sb-rows, .project') != null }))}
        onBlur={() => setInList((now) => ({ ...now, keyboard: false }))}
        // The edge under the rows above is drawn only while something is beneath it.
        onScroll={({ currentTarget }) => currentTarget.parentElement.toggleAttribute('data-scrolled', currentTarget.scrollTop > 0)}>
        <SidebarTools active={navigationHighlight} onSelect={onSelect}
          tools={scrolling} more={more} moreOpen={menu?.more === true} onMore={onToolsChange || more.length ? openMore : null} onUnpin={unpinMenu}
          onBrowser={onBrowser} browserOpen={browserOpen} paired={paired} web={web}>
          {machineShortcut ? cloneElement(machineShortcut, { onContextMenu: machineMenu }) : <div className={`machines-reveal${mode === 'cloud' ? '' : ' closed'}`}>
            <div className="machines-clip">
              <button type="button"
                className={`side-tile sb-tool-tile${navigationHighlight === 'machines' ? ' on' : ''}`}
                aria-current={navigationHighlight === 'machines' ? 'page' : undefined}
                onContextMenu={machineMenu}
                onClick={() => onSelect('machines')}
              >
                <Desktop size={18} />
                {machinesLabel}
                <MachinesBadge />
              </button>
            </div>
          </div>}
        </SidebarTools>
        <div key={mode} className="sb-mode-fade">
        {/* The views plugins add, each a tile that opens in a pane. A plugin
            runs in this console, so the group shows in Local and Cloud alike;
            with no such plugin there is no group. */}
        {pluginViews.length > 0 && (
          <div className="sb-plugins" role="group" aria-label="Plugins">
            <div className="section-title sb-plugins-title">Plugins</div>
            {pluginViews.map((item) => (
              <button
                key={item.key}
                type="button"
                className={`sb-plugin-row${item.key === active ? ' active' : ''}`}
                aria-current={item.key === active ? 'page' : undefined}
                title={`${item.title} (${item.pluginName} plugin)`}
                onClick={() => {
                  pluginHost.noteOpened(item.key, contextProject)
                  onSelect(item.key)
                }}
                onContextMenu={(e) => {
                  e.preventDefault()
                  setMenu({ x: e.clientX, y: e.clientY, items: viewMenuItems(item) })
                }}
              >
                <PluginGlyph name={item.icon} size={15} />
                <span className="sb-plugin-name">{item.title}</span>
              </button>
            ))}
          </div>
        )}
        {(pinned.length > 0 || canDropOnPins) && (
          <section className="sb-pinned" data-over={pinned.length ? undefined : 'true'} aria-label="Pinned chats">
            <div
              className="section-title sb-pinned-head"
              title={isMobile ? 'Choose Pin from a chat’s actions.' : 'Drag a chat here or choose Pin from its actions.'}
              data-pin-drop={rowDrop?.group === PINNED && rowDrop.id == null ? 'true' : undefined}
              {...placementTarget(PINNED)}
            >
              Pinned
              {canDropOnPins && (
                <span className="sb-pin-drop-label">{groupsByChat.get(draggedRow.id) === PINNED ? 'Move to top' : 'Drop to pin'}</span>
              )}
            </div>
            <div className="sb-rows">{pinned.map((row) => chatRow(row, PINNED))}</div>
          </section>
        )}

        <div className="section-title sb-projects-head">
          {byApp ? 'Apps' : 'Projects'}
          <button type="button" className="sb-project-organize" aria-label="Sort and filter" title={filterWords ? `Sort and filter. Showing ${filterWords}` : 'Sort and filter'}
            data-filtering={filterWords ? '' : undefined} aria-haspopup="menu" aria-expanded={menu?.organizing != null} onClick={e => {
              setMenu(menu?.organizing ? null : { anchor: e.currentTarget, organizing: filterChoices(), label: 'Sort and filter' })
            }}><SlidersHorizontal size={16} weight="bold" /></button>
          {/* The one way a folder becomes a project - the same flow the
              home screen's Add project button opens. */}
          {byApp ? (
            <button type="button" className="sb-section-add" onClick={() => onSelect('new')} title={hintNew('New chat')} aria-label="New chat">
              <Plus size={20} weight="bold" />
            </button>
          ) : !paired && (
            <button
              type="button"
              className="sb-section-add"
              aria-label="Add a project"
              title="Add a project"
              onClick={onAddProject}
            >
              <Plus size={20} weight="bold" />
            </button>
          )}
        </div>
        {filterWords && (
          <div className="sb-filter-line">
            <span className={filter.machines.length > 0 ? 'pv' : undefined} role="status" title={filterWords}>
              {pinned.length + grouped.projects.length + grouped.apps.length + grouped.flat.length > 0 || !sessionsAnswered ? filterWords : `No chats match ${filterWords}`}
            </span>
            <button type="button" aria-label="Clear the filter" onClick={() => changeFilter(normalizeFilter(null))}>Clear</button>
          </div>
        )}
        {!byApp && phoneProjectNotice && <p className="sb-empty" role="status">{phoneProjectNotice}</p>}
        {!byApp && !phoneProjectNotice && grouped.projects.length === 0 && !machineHeads && !searching && !filtering && (
          web && !projectsAnswered ? (
            <SidebarSkeleton area="projects">Loading your projects...</SidebarSkeleton>
          ) : <p className="sb-empty">{projectsAnswered ? 'No projects yet.' : 'Loading your projects…'}</p>
        )}
        {machineHeads ? machineHeads.map(({ machine, items }) => {
          const isFolded = machineFolded(machine)
          return (
            <Fragment key={machine ?? HERE}>
              {machineHead(machine, items, isFolded)}
              <MotionFold open={!isFolded}>{!isFolded && (items.length ? items.map(projectSection)
                : <p className="sb-empty sb-machine-empty">{machine && !catalogById.get(machine)?.projects ? 'Could not load its projects. Retrying…' : 'No projects yet.'}</p>)}</MotionFold>
            </Fragment>
          )
        }) : grouped.projects.map(projectSection)}

        {grouped.apps.map(({ app, name, items }) => {
          const isFolded = appFolded(app)
          const plan = appPlans.get(app)
          const team = items.flatMap(withTeam)
          const held = projectLine({ chats: team.length, waiting: team.filter(isAttentionRow).length, ...heldStates(team) }, { collapsed: isFolded })
          const heldWords = held?.map((part) => part.text).join(', ')
          return (
            <section key={app} className="project sb-app" data-app={app}>
              <button type="button" className="project-head" aria-expanded={!isFolded} title={heldWords}
                data-unread={listHasUnread(team, unread) ? 'true' : undefined}
                onClick={() => foldApps({ ...collapsedApps, [app]: !isFolded })}>
                <span className={`project-caret${isFolded ? ' closed' : ''}`}><CaretDown size={14} /></span>
                <span className="chat-app" aria-hidden="true">{app && <HarnessMark harness={app} size={16} />}</span>
                <span className="project-name">{name}</span>
                {isFolded && <StatusMark mark={held?.find((part) => part.kind !== 'chats')?.kind ?? (listHasUnread(team, unread) ? 'unread' : null)} />}
                {held && <span className="project-count" aria-hidden="true">{team.length}</span>}
                {held && <span className="attention-a11y">{heldWords}</span>}
              </button>
              <MotionFold open={!isFolded}>{!isFolded && (
                <div className="project-chat-list">
                  {plan.shown.map((row) => chatRow(row, appGroup(app)))}
                  {plan.next > 0 && moreLine(appGroup(app), plan)}
                </div>
              )}</MotionFold>
            </section>
          )
        })}

        {!byApp && <div
          className={`section-title sb-chats-title${dropOn === 'flat' ? ' mv-drop' : ''}`}
          data-unread={listHasUnread(grouped.flat, unread) ? 'true' : undefined}
          {...dropTarget(null, 'flat')}
        >
          <button
            type="button"
            className="sb-chats-toggle"
            aria-controls={chatsListId}
            aria-expanded={chatsExpanded}
            aria-disabled={searching || undefined}
            onClick={() => { if (!searching) setChatsFolded(chatsExpanded) }}
          >
            <span className={`project-caret${chatsExpanded ? '' : ' closed'}`} aria-hidden="true">
              <CaretDown size={12} />
            </span>
            Chats
          </button>
          <button
            type="button"
            className="sb-section-add"
            onClick={() => onSelect('new')}
            title={hintNew('New chat')}
            aria-label="New chat"
          >
            <Plus size={20} weight="bold" />
          </button>
        </div>}
        <MotionFold id={chatsListId} open={chatsExpanded || byApp}>
          {(chatsExpanded || byApp) && <>
            {/* Only while there are chats to be outside a project: with every
                project at zero, the projects say it and this line would be a
                second sentence about nothing. */}
            {!searching && !filtering && grouped.projects.length > 0 && grouped.flat.length === 0 && listRows.length > 0 && (
              <p className="sb-empty">
                {relocatedChatsLine(pinned.some((row) => !folders.has(projectWorkspace(row)))) ?? (sessionsAnswered ? 'No chats outside projects.' : chatLoadText)}
              </p>
            )}
            {!searching && !paired && !web && !isMobile && mode === 'local'
              && nativeHistory?.sources.some((source) => !source.label && source.available && source.supported !== false)
              && !nativeHistory.sources.some((source) => source.enabled) && (
              <div className="sb-existing-history">
                <button className="native-button" type="button" disabled={nativeHistory.pending}
                  onClick={() => nativeHistory.configure(nativeHistory.sources.filter((s) => !s.label && s.supported !== false).map((s) => s.id), true)}>
                  Show past chats
                </button>
                <p role="status">{nativeHistory.error ? 'Couldn’t show past chats. Try again.'
                  : 'See your Codex and Claude Code history here. It stays on this device.'}</p>
              </div>
            )}
            <div className="sb-rows">
              {flatPlan.shown.map((row) => chatRow(row, 'flat'))}
              {flatPlan.next > 0 && moreLine('flat', flatPlan)}
            </div>

            {/* With a project registered and nothing running, the project's own row
                says it has no chats yet; the generic line would say it twice. An
                unanswered first poll is not "no chats yet": until the list has
                answered, the line says it is still reading. */}
            {!searching && !filtering && listRows.length === 0 && grouped.projects.length === 0 && (
              canShowChatSkeleton ? (
                <SidebarSkeleton area="chats">Loading your chats...</SidebarSkeleton>
              ) : (
                <p className="sb-empty">
                  {!sessionsAnswered
                    ? chatLoadText
                    : query.trim()
                      ? `No chats match “${query.trim()}”.`
                      : mode === 'cloud'
                        ? 'No synced chats yet.'
                        : nativeHistory?.sources.some((source) => source.status === 'indexing') ? 'Finding your chats…' : 'No chats yet.'}
                </p>
              )
            )}
          </>}
        </MotionFold>
        {lateChats && !searching && !filtering && (lateChats.loading > 0 || lateCount > 0) && (lateChats.loading > 0
          ? <p className="sb-empty sb-late" role="status">Loading {lateChats.loading} more {lateChats.loading === 1 ? 'chat' : 'chats'}…</p>
          : <button type="button" className="sb-more sb-late" onClick={() => { rememberRows('chat'); lateChats.show() }}>Show {lateCount} more {lateCount === 1 ? 'chat' : 'chats'}</button>)}
        {searching && grouped.projects.length === 0 && listed.length === 0 && sessionsAnswered && (
          <p className="sb-empty">{query.trim() ? `No projects or chats match “${query.trim()}”.` : 'No chats in this project yet.'}</p>
        )}
        </div>
      </nav>

      {needs.count > 0 && <NeedsYouDock count={needs.count}>{needs.chats.map(attentionItem)}</NeedsYouDock>}

      <SidebarFooter
        active={active}
        chat={usageChat}
        web={web}
        paired={paired}
        devices={devices}
        onSelect={onSelect}
        onNewChat={phone ? () => onSelect('new') : null}
      />
      {cutTitle.tip}
      {menu?.scopePicker && machineShortcut ? cloneElement(machineShortcut, {
        moreAnchor: menu.anchor, onDismiss: () => setMenu(null),
      }) : menu && (
        // The menu's own rows, held from the moment it opened: see the
        // onContextMenu above for why they are not rebuilt here.
        // A button's menu starts at the button and opens over the page beside
        // the list, so it does not cover what it acts on.
        <ContextMenu x={menu.x} y={menu.y} anchor={menu.anchor} anchorAlign="left" items={menu.more ? moreItems() : menu.organizing ? organizationItems(menu.organizing) : menu.items} compact={Boolean(menu.projectId || menu.chatId)} label={menu.label ?? (menu.projectId ? 'Project actions' : menu.chatId ? 'Conversation actions' : undefined)} onClose={() => setMenu(null)} />
      )}
      {moving && (
        // The project picker the app already has, opened where the row's menu
        // was: "No project" first, then this machine's projects, the chat's
        // own marked. The daemon decides, and its words are what a failure
        // shows.
        <PickerMenu
          label="Move to project"
          portal={phone}
          items={moveTargets(movingPlace)}
          note={movingPlace.note}
          selectedId={currentProject(moving.row, movingPlace)}
          anchor={moving.at ?? undefined}
          onChoose={moveTo}
          onClose={() => setMoving(null)}
        />
      )}
      {move.modal}
      {deletion.modal}
      {sharing.modal}
      {syncing.modal}
    </aside>
  )
}
