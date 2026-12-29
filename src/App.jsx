import ComponentBoundary from './ComponentBoundary.jsx'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import Sidebar from './Sidebar.jsx'
import TitleBar from './TitleBar.jsx'
import NewChat from './NewChat.jsx'
import ChatView from './ChatView.jsx'
import CloudMode from './CloudMode.jsx'
import Onboarding from './Onboarding.jsx'
import DaemonStatus from './DaemonStatus.jsx'
import LoadingIndicator from './LoadingIndicator.jsx'
import SettingsView from './SettingsView.jsx'
import OutsideChat from './OutsideChat.jsx'
import { useNativeCatalog } from './state/use-native-catalog.js'
import { isNativeChatId, nativeChatIndex } from './state/native-chats.js'
import PluginsView from './PluginsView.jsx'
import PluginSettings from './PluginSettings.jsx'
import { usePluginUpdateChecks } from './PluginUpdates.jsx'
import { useWaitingMessages } from './use-waiting-messages.js'
import AutomationsView from './AutomationsView.jsx'
import { jobWaiting } from './chat-to-job.js'
import { ruleRequest } from './rule-run.js'
import BoardView from './BoardView.jsx'
import { boardStartSeed } from './board.js'
import { boardDrafts } from './board-draft.js'
import BotsView from './BotsView.jsx'
import { BOTS_VIEW, botRoute, botsView, isBotsView, parseBotsView, routeHistory, sessionsById } from './bot-chats.js'
import { useBotNames } from './use-bot-desk.js'
import MemoryView from './MemoryView.jsx'
import ArtifactPanel from './ArtifactPanel.jsx'
import SkillsView from './SkillsView.jsx'
import SkillsPluginsPage from './SkillsPluginsPage.jsx'
import { PageMachine, PageMachineContent, PageMachinePicker } from './PageMachine.jsx'
import IssuesView from './IssuesView.jsx'
import MachinesView from './MachinesView.jsx'
import HarnessManagerModal, { AppsManager } from './HarnessManagerModal.jsx'
import { voiceWindow } from './models/voice.js'
import TeamsView, { useTeams } from './TeamsView.jsx'
import { TeamsContext, useTeamsForChats } from './use-team.js'
import MobileView from './MobileView.jsx'
import MetricsView from './MetricsView.jsx'
import BrowserPane, { BrowserPhoneView } from './BrowserPane.jsx'
import { onBrowserRequest, openedKey, shouldAutoOpen } from './browser-placement.js'
import { DEFAULT_PANE_WIDTH, MIN_PANE_WIDTH, clampPaneWidth, loadPaneWidth, savePaneWidth } from './pane-width.js'
import { ConsoleProvider, useConsole } from './state/console.jsx'
import StaleNotice from './StaleNotice.jsx'
import { defaultMachine, machinePickerItems, resolveScopeMachine, needsSignIn, sessionsForMode, signedIn } from './cloud.js'
import CloudNotices from './CloudNotices.jsx'
import { hasTauri, isIOS, isMobile } from './platform.js'
import { PHONE_WEB_QUERY, PhoneLayoutContext } from './phone-layout.js'
import MobileMachineScope, { MobileMachineBar, MobilePluginSettings } from './MobileMachineScope.jsx'
import { connectionNotice } from './connection-notice.js'
import { openStep, reconcileNav } from './nav.js'
import { paneChatId } from './pane-header.js'
import { hashWriteReady, loadPrefs, reopenedView } from './settings.js'
import { archivedSessions } from './archive.js'
import { searchSettingRows, searchViewRows, searchWorkspaceRows } from './app-search.js'
import { useSearchWorkspace } from './use-search-workspace.js'
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, X } from '@phosphor-icons/react'
import { pushBack, replaceViewHash, useBack, usePhoneHistory } from './use-back.js'
import { usePhoneDrawer } from './phone/use-phone-drawer.js'
import PhoneHeader, { PhoneHeaderProvider } from './phone/PhoneHeader.jsx'
import SplitArea from './SplitArea.jsx'
import WorkspacePane from './WorkspacePane.jsx'
import ContextMenu from './ContextMenu.jsx'
import { cursorTo, viewOpened } from './composer-cursor.js'
import { openChatMenu } from './chat-menu-host.js'
import { aroundMenu } from './chat-menu.js'
import { textFieldOf, textMenuItems } from './text-menu.js'
import { keepsNativeTextMenu } from './touch.js'
import CommandPalette from './CommandPalette.jsx'
import ShortcutSheet from './ShortcutSheet.jsx'
import RaceModal from './RaceModal.jsx'
import SaveLayoutModal from './SaveLayoutModal.jsx'
import RestoreLayoutConfirm from './RestoreLayoutConfirm.jsx'
import { restoreConfirm } from './layouts.js'
import RenameChatModal from './RenameChatModal.jsx'
import { overlayCarried, overlayStale } from './rename-chat.js'
import { canSeedChat, chatSetup } from './chat-setup.js'
import { pickable } from './harness-manager.js'
import { carryAppDraft } from './app-selection.js'
import { currentView } from './moved-views.js'
import { composerDrafts } from './composer-drafts.js'
import { addAttachment } from './attachments.js'
import { scopedComposerKey } from './composer-scope.js'
import { chatTitle } from './shape.js'
import ViewPopup from './ViewPopup.jsx'
import { shares } from './phone/shared.js'
import { POPUP_VIEWS, onPopup, opensPopup, popupFor } from './popups.js'
import { onAppRequest } from './app-requests.js'
import { KeyboardProvider, useKeyboard, useShortcut } from './keyboard.jsx'
import { PluginProvider, usePlugins } from './plugins-host.jsx'
import PluginView from './PluginView.jsx'
import { frontProject, isPluginView, settingsKey } from './plugin-runtime.js'
import { freePanes, raceLayout } from './race.js'
import {
  MAX_PANES,
  focusLeaf,
  leafById,
  leaves,
  newLayout,
  paneCount,
  reconcilePanes,
  restoreLayout,
  secondaryChatIds,
  setLeafView,
  splitLeaf,
} from './split.js'
import { onBesideRequest } from './team-placement.js'
import { closeWorkspacePane, dockPane, layoutFits, paneCompletion, paneForView, promotionMode } from './workspace-layout.js'
import LeadWorkersModal from './LeadWorkersModal.jsx'
import { FEATURES, FeatureShortcuts, FeatureView, featureById, isFeatureView } from './features/index.jsx'
import { featureOn } from './features/built-in.js'
import ChatWindowShell from './ChatWindowShell.jsx'
import NotifyWatcher from './features/notify/NotifyWatcher.jsx'
import ConnectedAppsWatcher from './features/connected-apps/Watcher.jsx'
import MoveWatcher from './MoveWatcher.jsx'
import IslandBridge from './features/island/Bridge.jsx'
import {
  canPopOutChat,
  getChatWindowState,
  listenChatWindowList,
  listenFocusInMain,
  listenForwardedAction,
  openChatWindow,
  popoutChatTarget,
} from './chat-windows.js'


const OB_KEY = 'openremote-onboarded'
const STORE_KEY = 'openremote-view-state'
const MODE_KEY = 'openremote-mode'
const SPLIT_KEY = 'openremote-split-layout'
// Where a chat carried on from Teams runs, unless this is a phone.
const HERE = Object.freeze({ id: null })
const BOT_SURFACE_VIEWS = ['memory', 'artifacts']
// Feature views (src/features/<id>/) are routes too, listed by the registry.
const STATIC_VIEWS = ['new', 'board', 'bots', 'skills', 'issues', 'plugins', 'automations', 'machines', 'settings', 'account', 'mobile', 'metrics', 'teams', ...BOT_SURFACE_VIEWS, ...FEATURES.ids]
// These say in their own heading which machine they are of.
const NAMES_ITS_MACHINE = new Set(['files', 'terminal'])
// What a view named `account` shows.
const ACCOUNT_PAGE = { section: 'cloud' }

// The mode the user left the app in. Local unless they chose Cloud, so a
// first launch never asks anyone to sign in. A phone runs no chats of its
// own, so it is always in Cloud.
function loadMode() {
  if (isMobile) return 'cloud'
  try {
    return localStorage.getItem(MODE_KEY) === 'cloud' ? 'cloud' : 'local'
  } catch {
    return 'local'
  }
}

// Where this window was, read once when it opens. From then on the shell's own
// state is the only owner of the view: storage and the address only follow it.
function loadViewState() {
  let saved = null
  try {
    saved = JSON.parse(sessionStorage.getItem(STORE_KEY) ?? 'null')
  } catch {
    saved = null
  }
  const stored = Array.isArray(saved?.history)
    ? saved.history.filter((view) => typeof view === 'string' && view.length > 0).map(currentView)
    : []
  const nav = stored.length
    ? { history: stored, hIndex: Math.max(0, Math.min(saved.hIndex ?? 0, stored.length - 1)) }
    : { history: ['new'], hIndex: 0 }
  // A plugin's view is known by its shape: the plugin list may not have
  // answered yet, and its pane says so if the view is gone. A chat waits for
  // the session list (bootSeed).
  const hashView = currentView(location.hash.replace(/^#/, ''))
  // Settings and the other windows over the app are opened by the shell.
  const known = (STATIC_VIEWS.includes(hashView) && !opensPopup(hashView)) || isPluginView(hashView) || isNativeChatId(hashView) || isBotsView(hashView)
  return known ? openStep(nav, hashView) : nav
}

function loadLayout() {
  // A phone has no panes: what a wide window stored is not a layout a phone
  // can use, so the stored one is not restored there at all.
  if (isMobile) return newLayout()
  try {
    // A pane can hold a chat or a New chat composer, never a static page, so
    // one restored from an older build is repaired before it is drawn.
    return reconcilePanes(
      restoreLayout(JSON.parse(sessionStorage.getItem(SPLIT_KEY) ?? 'null')),
      new Set(STATIC_VIEWS),
    )
  } catch {
    return newLayout()
  }
}

const isChatView = (v) => !STATIC_VIEWS.includes(v) && !isPluginView(v) && !isBotsView(v)

function Shell() {
  const shellConsole = useConsole()
  const {
    api,
    apiFor,
    sessions,
    chats,
    archived,
    automations,
    connection,
    daemon,
    devices,
    ensureChat,
    cloud,
    watchChats,
    setChatArchived,
    retryDaemon,
    renameChat,
    firstNameFor,
    capabilities,
    capabilitiesFor,
    lastCapabilities,
    projects,
    thisDevice,
    refreshConnections,
    reconnecting,
    refreshChat,
  } = shellConsole
  useBotNames({ sessions, apiFor, thisDevice, ready: Boolean(api?.ready) })
  const nativeCatalog = useNativeCatalog(isMobile ? null : api)
  const nativeIndex = useMemo(() => nativeChatIndex(nativeCatalog.rows, sessions ?? []), [nativeCatalog.rows, sessions])
  const nativeArchived = nativeIndex.sessions.filter((row) => row.nativeArchived || archived?.has(row.id))
  // On Android, workspace views (Plugins, Automations, Bots, Skills, Issues,
  // Settings) target the user's selected online computer.
  const [mobileMachinePref, setMobileMachinePref] = useState(() => {
    if (!isMobile) return null
    try {
      return localStorage.getItem('openremote-mobile-machine') || null
    } catch {
      return null
    }
  })
  const [mobilePluginTarget, setMobilePluginTarget] = useState(null)
  const mobileMachines = isMobile
    ? machinePickerItems(devices, thisDevice, { phone: true }).filter((m) => m.id)
    : []
  const activeMobileMachine = isMobile
    ? (mobileMachines.some((m) => m.id === mobileMachinePref)
        ? mobileMachinePref
        : (defaultMachine(mobileMachines)?.id ?? mobileMachines[0]?.id ?? null))
    : null
  // The badges count for whichever computer the Plugins page shows.
  const pluginMachineId = resolveScopeMachine(mobileMachines, mobilePluginTarget ?? activeMobileMachine ?? 'local', true)
  const phonePluginMachine = mobileMachines.find((m) => m.id === pluginMachineId) ?? null
  usePluginUpdateChecks(phonePluginMachine)
  useWaitingMessages()
  const chooseMobileMachine = useCallback((id) => {
    setMobileMachinePref(id)
    try {
      if (id) localStorage.setItem('openremote-mobile-machine', id)
      else localStorage.removeItem('openremote-mobile-machine')
    } catch {
      /* storage unavailable */
    }
  }, [])
  const teamsAccount = signedIn(cloud) ? cloud.account?.id : null
  useLayoutEffect(() => {
    // A daemon restarting has not answered yet. It is not a sign-out.
    if (isIOS && cloud?.state) composerDrafts.setAccount(teamsAccount)
  }, [cloud?.state, teamsAccount])
  const teamsRequest = useCallback((method, path, body, signal) =>
    api.call(method, '/cloud/teams' + path, body, { signal }), [api])
  const directory = useTeams(api?.ready ? teamsRequest : null, teamsAccount, cloud?.sign_in_revision)
  const teamsForChats = useTeamsForChats(directory, teamsAccount, () => openInFocus('teams'))
  // This computer seals the question and opens the answer.
  const askShared = useCallback((team, row, question, signal) =>
    api.call('POST', '/cloud/shared-chats/ask', { team, share: row.id, key: row.key, question }, { signal, timeoutMs: 45_000 }), [api])
  const actShared = useCallback((team, row, what) =>
    api.call('POST', '/cloud/shared-chats/act', { team, share: row.id, key: row.key, question: what }, { timeoutMs: 45_000 }), [api])
  // Teams shows this machine's App manager under the team's own guidance,
  // so every sign-in is one press from the team that asks for it.
  const renderTeamApps = useCallback(({ appId, nonce }) => (
    <AppsManager embedded initialHarnessId={appId} selectionNonce={nonce} />
  ), [])
  const [botSidebar, setBotSidebar] = useState(null)
  const [{ narrow, sidebarOpen }, setSidebar] = useState(() => {
    const narrow = typeof window !== 'undefined' && window.matchMedia(PHONE_WEB_QUERY).matches
    return { narrow, sidebarOpen: !(isMobile || narrow) }
  })
  const setSidebarOpen = useCallback((value) => {
    setSidebar((current) => {
      const next = typeof value === 'function' ? value(current.sidebarOpen) : value
      return next === current.sidebarOpen ? current : { ...current, sidebarOpen: next }
    })
  }, [])
  const closeSidebarOverlay = () => {
    setSidebar((current) =>
      (isMobile || current.narrow) && current.sidebarOpen ? { ...current, sidebarOpen: false } : current,
    )
  }
  useEffect(() => {
    if (typeof window === 'undefined') return
    const mq = window.matchMedia(PHONE_WEB_QUERY)
    const syncViewport = () => {
      // A minimized webview can briefly report an empty client area. Keep
      // both the layout and the user's sidebar choice until it has a viewport.
      if (document.hidden || window.innerWidth <= 1 || window.innerHeight <= 1) return
      const next = mq.matches
      setSidebar((current) =>
        next === current.narrow ? current : { narrow: next, sidebarOpen: isMobile ? false : !next },
      )
    }
    window.addEventListener('resize', syncViewport)
    document.addEventListener('visibilitychange', syncViewport)
    syncViewport()
    return () => {
      window.removeEventListener('resize', syncViewport)
      document.removeEventListener('visibilitychange', syncViewport)
    }
  }, [])
  // The view the person left is planted in the hash before first
  // paint (restoreBootPrefs in settings.js). A static seed validates
  // right here, but a chat id cannot - the session list is empty until
  // the first poll beat - so the seed is held as state until a beat
  // answers or the user navigates. The [sessions] reconcile below
  // consumes the seeded hash once a beat lands, and the hash-write
  // effect holds off until then (hashWriteReady). Null when the boot
  // hash is empty or static: nothing needs holding.
  const [bootSeed, setBootSeed] = useState(() => {
    const bootHash = currentView(location.hash.replace(/^#/, ''))
    return bootHash && !STATIC_VIEWS.includes(bootHash) && !isPluginView(bootHash) && !isBotsView(bootHash) ? bootHash : null
  })
  // The sessions list the shell mounted with (the console's initial
  // empty one): any later identity is a beat's answer, and that answer
  // is the hold's release.
  const mountSessionsRef = useRef(sessions)
  // Chat ids a beat has carried at least once, for the navigation prune: an
  // id that was never listed is not a deleted chat, it is a chat this beat
  // has not reached yet.
  const seenIdsRef = useRef(new Set())
  const [sessionsAnswered, setSessionsAnswered] = useState(false)
  // Set from the waiting screen's "connect by address" link, for someone
  // who runs the daemon themselves: the first-run wizard opens straight on
  // its manual form.
  const [manualConnect, setManualConnect] = useState(false)
  const [{ history, hIndex }, setNav] = useState(loadViewState)
  // Split panes: more chats beside the primary view, Local and Cloud alike.
  // The primary pane follows the history above; the others hold their own.
  const [layout, setLayout] = useState(loadLayout)
  const [layoutControl, setLayoutControl] = useState(null)
  const [draftUsage, setDraftUsage] = useState(null)
  const [workspaceRoom, setWorkspaceRoom] = useState({ width: 0, height: 0 })
  const [workspaceNotice, setWorkspaceNotice] = useState(null)
  const closeLayoutControl = useCallback(() => setLayoutControl(null), [])
  const openWorkspaceLayout = useCallback(e => {
    const footerButton = document.querySelector('.sb-foot [data-picker="workspace-layout"]')
    const button = e?.currentTarget ?? (footerButton?.getClientRects().length ? footerButton : document.querySelector('.titlebar [data-picker="workspace-layout"]'))
    const above = Boolean(button?.closest('.sb-foot'))
    setLayoutControl(current => current ? null : { button, above })
  }, [])
  const canRestoreWorkspace = useCallback(plan => layoutFits(plan.layout, workspaceRoom.width, workspaceRoom.height), [workspaceRoom])
  useEffect(() => {
    try {
      sessionStorage.setItem(SPLIT_KEY, JSON.stringify(layout))
    } catch {
      /* storage unavailable */
    }
  }, [layout])
  // The tour sets up this computer's harnesses; a phone has none, and
  // Cloud's sign-in screen is its welcome.
  const [onboarded, setOnboarded] = useState(() => {
    if (isMobile) return true
    try {
      return localStorage.getItem(OB_KEY) === '1'
    } catch {
      return true
    }
  })
  // Local vs Cloud: Local is this computer's chats; Cloud is the synced
  // chats of every device, behind a moreweb sign-in the first time.
  const [mode, setMode] = useState(loadMode)
  const [accountManager, setAccountManager] = useState(false)
  // The sidebar's + : opens New chat with the Add project flow engaged -
  // the same picker the home screen's own button opens.
  const [addProjectOpen, setAddProjectOpen] = useState(false)
  // The browser as a right side-pane: beside the chat instead of a whole
  // window. The tabs live in the browser store, so the pane opens and
  // closes without losing them.
  const [browserOpen, setBrowserOpen] = useState(false)
  // The browser pane is the shell's: its pages are native views the shell
  // owns and every control calls it, so a browser tab has nothing to open.
  // The affordances below are hidden rather than shown dead. The iPhone
  // app's shell has no built-in browser yet, so there too.
  const canBrowse = hasTauri && !isIOS
  const toggleBrowser = () => {
    if (!canBrowse) return
    if (isMobile) setSidebarOpen(false)
    setBrowserOpen((v) => !v)
  }
  // A chat asking for the browser, and this shell answering: the panes are the shell's,
  // so a chat (or its agent's tab) never needs to know the layout. The last request is
  // kept so the pane can be told which tab or address to show.
  const browserRequest = useRef(null)
  const [browserAsk, setBrowserAsk] = useState(null)
  // The pane's width: remembered, clamped to this window, and dragged by the grip the
  // row draws beside it.
  const [browserWidth, setBrowserWidth] = useState(loadPaneWidth)
  const startBrowserDrag = (e) => {
    e.preventDefault()
    const startX = e.clientX
    const startWidth = browserWidth
    const target = e.currentTarget
    target.setPointerCapture(e.pointerId)
    let latest = startWidth
    const move = (ev) => {
      latest = clampPaneWidth(startWidth + (startX - ev.clientX), window.innerWidth)
      setBrowserWidth(latest)
    }
    const done = () => {
      target.removeEventListener('pointermove', move)
      target.removeEventListener('pointerup', done)
      target.removeEventListener('pointercancel', done)
      savePaneWidth(latest)
    }
    target.addEventListener('pointermove', move)
    target.addEventListener('pointerup', done)
    target.addEventListener('pointercancel', done)
  }
  useEffect(
    () =>
      onBrowserRequest((request) => {
        // A chat asking for the browser is asking for the shell's pane, and a
        // browser tab has none: the request is dropped there instead of
        // opening an empty pane whose every control is dead.
        if (!canBrowse) return
        browserRequest.current = request
        setBrowserAsk(request)
        setBrowserOpen(true)
      }),
    [],
  )
  // The chat whose name is being changed. Renaming lives here, not in a view,
  // because two surfaces open the same dialog: the sidebar's row menu and the
  // command palette's row. `renaming` is the record the dialog opened on;
  // `renamed` is the one-beat overlay of names just saved (the provider
  // returns the daemon's answer but does not fold it, so without it a renamed
  // row would keep its old name until the next poll).
  const [renaming, setRenaming] = useState(null)
  const [renamed, setRenamed] = useState({})

  // A bot's chat is never a page of its own: a step that names one, from an
  // old link or a stored history, is that chat's place in Bots.
  const sessionIndex = useMemo(() => sessionsById(sessions), [sessions])
  const stored = botRoute(history[hIndex], sessionIndex) ?? history[hIndex]
  useEffect(() => setNav((nav) => routeHistory(nav, sessionIndex)), [sessionIndex, history])
  // Settings, Metrics and Mobile open over the app (popups.js), never in
  // a pane; one left in the history from before opens New chat. The
  // browser used to be a whole-window view; one left in the history opens
  // New chat, and its tabs are still there when the side pane opens.
  //
  // A chat belongs to a mode: a private chat is this computer's, a synced one is
  // the account's. Switching mode with panes open used to keep the other mode's
  // chat in the primary pane, so a private chat went on streaming under a window
  // that said Cloud. The mode's own list rule decides (cloud.js), and a chat it
  // does not hold opens New chat.
  // Navigation can reach the chat before its row arrives from the daemon.
  // Only redirect once an authoritative session record says it belongs elsewhere.
  const storedSession = isChatView(stored) && chats[stored]
    ? sessions?.find(({ id }) => id === stored)
    : null
  const outsideMode = storedSession != null && sessionsForMode([storedSession], mode, thisDevice).length === 0
  const view =
    POPUP_VIEWS.includes(stored) ||
    stored === 'browser' ||
    (mode !== 'local' && isNativeChatId(stored)) ||
    outsideMode
      ? 'new'
      : stored
  const chat = isChatView(view) ? chats[view] ?? null : null
  const workspaceRef = useRef(null)
  workspaceRef.current = { layout, view, mode, chats, sessions }

  // Whether this window has had a working connection at any point, which is
  // the one fact that tells a daemon that stopped apart from one that never
  // answered. Set once and never cleared: the row's words are about this
  // session, not about the last beat.
  const [everConnected, setEverConnected] = useState(false)
  useEffect(() => {
    if (connection.state === 'connected') setEverConnected(true)
  }, [connection.state])

  // The daemon row above the main area, or nothing. A view that prints the
  // same news in its own error line (a chat, the New chat home) keeps the
  // row away; the words themselves live in connection-notice.js.
  const daemonRow = connectionNotice({
    state: connection.state,
    daemonFailure: daemon?.error,
    everConnected,
    restartable: hasTauri && !isMobile,
    showsOwnError: view === 'new' || isChatView(view),
    error: connection.error,
  })

  // Every chat on screen streams live - the primary's and each pane's -
  // but only one that still exists. A chat deleted on another device
  // loses its record on the poll beat that drops it, so it leaves the
  // watched set here (its pane shows the fallback) and no stream keeps
  // asking the daemon for a session it no longer has.
  const [shownBotChat, setShownBotChat] = useState(null)
  const watchKey = [
    ...(isChatView(view) && chats[view] ? [view] : []),
    ...(shownBotChat && chats[shownBotChat] ? [shownBotChat] : []),
    ...secondaryChatIds(layout, isChatView).filter((id) => chats[id]),
  ].join(',')
  useEffect(() => {
    watchChats(watchKey ? watchKey.split(',') : [])
  }, [watchKey, watchChats])

  // Reconcile navigation with the live session list (a chat in the history
  // that no longer exists falls back to New chat).
  useEffect(() => {
    // The first beat's answer (a new sessions identity - the mount-time
    // list is the console's initial empty one, not an answer) marks the
    // session list as loaded. This run reads the still-seeded hash
    // against the real list, which is the seed's consumption; from here
    // the hash-write effect may run again (hashWriteReady).
    const answered = sessions !== mountSessionsRef.current
    if (answered) setSessionsAnswered(true)
    // The chats a beat has listed at least once, and the ones whose record
    // the console dropped: a history step goes only when its chat was
    // listed before, is listed no longer, and has no record left - the same
    // rule `vanishedChatIds` uses in the state layer. A step whose chat was
    // never in a beat (a reconnect's empty first beat, a chat created
    // between beats) is not gone, and the back stack keeps it.
    const seen = seenIdsRef.current
    const live = new Set((sessions ?? []).map((s) => s.id))
    for (const id of live) seen.add(id)
    const gone = new Set()
    for (const id of seen) {
      if (!live.has(id) && !chats[id]) gone.add(id)
    }
    // The list only corrects the view the shell holds now. It never brings
    // one back from storage or the address: those are written after this
    // effect, so a chat opened together with a new list was undone here.
    const seed = answered && !sessionsAnswered && live.has(bootSeed) ? bootSeed : null
    setNav((nav) => reconcileNav(nav, { gone, seed }))
    // The same gone set repairs the panes: a pane whose chat was deleted in
    // this window or another one becomes a New chat instead of pointing at
    // nothing for the rest of the session. reconcilePanes keeps the object
    // when there is nothing to repair, so an ordinary beat does not re-render.
    setLayout((current) => reconcilePanes(current, gone))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessions])

  // A step back or forward, the address or panes of the last visit, or a
  // daemon that came back on another port, can put a chat on screen whose
  // record is not there. It is only not loaded.
  useEffect(() => {
    for (const id of [view, ...secondaryChatIds(layout, isChatView)]) {
      if (!isChatView(id) || chats[id]) continue
      const session = (sessions ?? []).find((s) => s.id === id)
      if (session) ensureChat(session)
    }
  }, [view, layout, chats, sessions, ensureChat])

  useEffect(() => {
    try {
      sessionStorage.setItem(STORE_KEY, JSON.stringify({ history, hIndex }))
    } catch {
      /* storage unavailable */
    }
  }, [history, hIndex])

  useEffect(() => {
    // This effect runs on mount, and its replaceState would clobber a
    // boot-seeded chat id to #new before any session beat arrived to
    // validate it (the [sessions] reconcile above is the hash's only
    // reader), stamping 'new' over the last-view record too. So it
    // holds until the seed is resolved: a beat answered, or no seed is
    // pending (never planted, or the user navigated). The rule lives in
    // hashWriteReady so it is tested.
    if (!hashWriteReady({ sessionsLoaded: sessionsAnswered, seedConsumed: bootSeed === null }))
      return
    // Keep the entry's state: on a phone it is a back step.
    replaceViewHash(`#${view}`)
    // The last view the user was on, where the next start
    // reopens. Written only once onboarding is done - the tour's
    // own views are not the user's last view.
    if (onboarded) {
      try {
        localStorage.setItem('openremote-last-view', view)
      } catch {
        /* storage unavailable */
      }
    }
  }, [view, onboarded, sessionsAnswered, bootSeed])

  const openingChat = isChatView(view) ? view : parseBotsView(view)?.chat ?? null
  useEffect(() => viewOpened(openingChat, openingChat), [openingChat, view])

  const navigate = (target, { replace = false } = {}) => {
    const id = botRoute(target, sessionIndex) ?? target
    // The user's click supersedes the boot seed - release the hash hold
    // so the write effect reflects where they chose to go. Even a click
    // landing on the current view is their intent.
    setBootSeed(null)
    if (id === view) return
    if (replace) {
      setNav((nav) => ({ ...nav, history: nav.history.map((step, index) => (index === nav.hIndex ? id : step)) }))
      return
    }
    setNav((nav) => ({
      history: [...nav.history.slice(0, nav.hIndex + 1), id],
      hIndex: nav.hIndex + 1,
    }))
    // Android's back button returns to the view before.
    if (isMobile) pushBack(goBack)
  }

  const keepMode = (next) => {
    setMode(next)
    try {
      localStorage.setItem(MODE_KEY, next)
    } catch {
      /* storage unavailable */
    }
  }

  const switchMode = (next) => {
    // Teams is a page, not a connection mode: it is never kept as one.
    if (next === 'teams') {
      setBrowserOpen(false)
      openInFocus('teams')
      if (isMobile) setSidebarOpen(false)
      return
    }
    const fromTeams = (focused?.view ?? view) === 'teams'
    keepMode(next)
    if (next === 'local') setPageMachine(null)
    // With panes open the layout is the user's own; the primary view only
    // falls back when it belongs to the other mode (see `view` above), or
    // when it is the Teams page the switch is leaving.
    if (paneCount(layout) === 1 || fromTeams) {
      navigate('new')
      if (isMobile) setSidebarOpen(false)
    }
  }

  function goBack() {
    // Back and forward are the user's navigation too - the seed gives way.
    setBootSeed(null)
    setNav((nav) => ({ ...nav, hIndex: Math.max(0, nav.hIndex - 1) }))
  }
  const goForward = () => {
    setBootSeed(null)
    setNav((nav) => ({ ...nav, hIndex: Math.min(nav.history.length - 1, nav.hIndex + 1) }))
  }

  // Opening a chat from the sidebar: make sure its record exists even
  // before the next session poll.
  const openSession = (id) => {
    const address = botRoute(id, sessionIndex)
    if (address) return openBots(address)
    // Opening a chat leaves New chat, so a setup seed from an earlier press is
    // spent: a later New chat must open on its own pickers, not on that seed.
    setSetupSeed(null)
    const session = (sessions ?? []).find((s) => s.id === id)
    if (session) ensureChat(session)
    navigate(id)
    closeSidebarOverlay()
  }

  // The sidebar's click goes where the user is looking: the focused pane
  // when that is a split pane and the target is a chat, a plugin's view or
  // New chat; every other view (plugins, settings, ...) belongs to the
  // primary pane.
  const focused = leafById(layout, layout.focus)
  // The chat the focused pane is showing, when it is showing one. The palette's
  // rename row is about "this chat", and the address cannot answer that alone: a
  // split can have its focus elsewhere, and the primary pane's view is null by
  // design, so the rule for "which chat is this pane about" lives in one place.
  const focusedChatId = paneChatId(focused?.view, isChatView(view) ? view : null)
  // Bots, at one bot or one of its chats. It is the primary pane's view, like
  // every other page, whichever pane was in front.
  // The other machine the pages about one machine (Bots, Skills, Plugins, Memory,
  // Automations) are on: one choice for all of them, and this computer again
  // when RMA starts.
  const [pageMachine, setPageMachine] = useState(null)
  const pageMachines = useMemo(() => (isMobile || mode !== 'cloud' ? [] : machinePickerItems(devices, thisDevice)), [mode, devices, thisDevice])
  const openPlugins = () => {
    setPageMachine(null)
    goView('plugins')
  }
  const chooseBotMachine = (id) => {
    if (isMobile) chooseMobileMachine(id)
    else setPageMachine(id && id !== thisDevice ? id : null)
  }
  const openBots = (target, message = null) => {
    const chatId = parseBotsView(target)?.chat
    const session = chatId ? sessionIndex.get(chatId) : null
    if (session) {
      ensureChat(session)
      const machine = session.executor && session.executor !== thisDevice ? session.executor : null
      if (machine || !isMobile) chooseBotMachine(machine)
      if (machine && mode === 'local') keepMode('cloud')
    }
    setSearchMessage(message ? { chat: chatId, message } : null)
    setLayout((l) => focusLeaf(l, leaves(l.root).find((p) => p.view === null).id))
    navigate(target)
    closeSidebarOverlay()
  }
  const openBotChat = (bot, chatId = null, message = null) => openBots(botsView(bot, chatId), message)
  const leaveBots = () => {
    let at = hIndex
    while (at > 0 && isBotsView(botRoute(history[at], sessionIndex) ?? history[at])) at -= 1
    if (isBotsView(botRoute(history[at], sessionIndex) ?? history[at])) navigate('new')
    else if (isMobile) navigate(history[at])
    else {
      setBootSeed(null)
      setNav((nav) => ({ ...nav, hIndex: at }))
    }
  }
  const openInFocus = (id) => {
    const address = isBotsView(id) ? id : botRoute(id, sessionIndex)
    if (address) return openBots(address)
    if (isChatView(id)) cursorTo(id)
    const holder = isChatView(id) ? paneForView(layout, view, id) : null
    if (holder) {
      setLayout(l => focusLeaf(l, holder.id))
      closeSidebarOverlay()
      return
    }
    // The same rule for the focused pane's own route: an ordinary New chat
    // (the tile, the shortcut) is not a press of the setup row.
    if (id === 'new') setSetupSeed(null)
    if (focused?.view !== null && (id === 'new' || isChatView(id) || isPluginView(id))) {
      const session = (sessions ?? []).find((s) => s.id === id)
      if (session) ensureChat(session)
      setLayout((l) => setLeafView(l, focused.id, id))
      return
    }
    setLayout((l) => focusLeaf(l, leaves(l.root).find((p) => p.view === null).id))
    openSession(id)
  }
  const [searchMessage, setSearchMessage] = useState(null)
  const clearSearchMessage = useCallback(() => setSearchMessage(null), [])
  const openSearchChat = (id, message) => {
    if (!isMobile && isNativeChatId(id) && nativeIndex.byId.has(id)) {
      setSearchMessage(message ? { chat: id, message } : null)
      if (mode === 'local') return openInFocus(id)
      keepMode('local')
      setLayout((l) => focusLeaf(l, leaves(l.root).find((p) => p.view === null).id))
      return openSession(id)
    }
    const session = sessions.find((row) => row.id === id)
    if (!session) return
    const address = botRoute(id, sessionIndex)
    if (address) return openBots(address, message)
    setSearchMessage(message ? { chat: id, message } : null)
    if (sessionsForMode([session], mode, thisDevice).length) return openInFocus(id)
    if (isMobile) return
    // The palette can find chats in either mode. The ordinary view checks
    // that boundary, so cross it explicitly before showing the result.
    keepMode(session.executor ? 'cloud' : 'local')
    setLayout((l) => focusLeaf(l, leaves(l.root).find((p) => p.view === null).id))
    openSession(id)
  }

  // Open the rename dialog on one chat: the sidebar passes its row's id, and a
  // palette row passes the focused pane's, which is the default here so the
  // palette can call it with no argument. The title comes from the console's
  // record so the field starts where the user expects.
  const openRename = (id = focusedChatId) => {
    if (isNativeChatId(id)) return
    if (!id) return
    const record = chats[id]
    const session = (sessions ?? []).find((s) => s.id === id)
    setRenaming({
      id,
      title: chatTitle({ title: record?.title ?? session?.title }),
      synced: Boolean(record?.executor ?? session?.executor),
      original: null,
    })
    // The name an empty field puts back, from the chat's first message: read
    // from the transcript this console holds, or the start of its stream.
    // The dialog says "A chat needs a name." until it is known.
    firstNameFor?.(id).then((original) => {
      if (original) setRenaming((current) => (current?.id === id ? { ...current, original } : current))
    })
  }

  // The console call the slash command makes, with one beat of optimism: the
  // list shows the new name at once, and a failure takes it back before the
  // dialog hears about it, so the dialog stays open with the reason. The
  // overlay carries the stamp the daemon answered with, because a name alone
  // cannot tell an echo from a later rename made on another device.
  const renameTo = async (id, next) => {
    setRenamed((map) => ({ ...map, [id]: { name: next, stamp: null } }))
    try {
      const saved = await renameChat(id, next)
      setRenamed((map) => ({ ...map, [id]: { name: next, stamp: saved?.updated_at ?? null } }))
    } catch (err) {
      setRenamed((map) => {
        const left = { ...map }
        delete left[id]
        return left
      })
      throw err
    }
  }

  // The overlay has done its job once the console's own record carries the
  // name, and it has to go then: kept longer, it would hide a later rename
  // made on another device. "Carries it" is a stamp comparison, not a string
  // comparison, because two devices can hand the same name to two different
  // records and the newer one wins.
  useEffect(() => {
    if (Object.keys(renamed).length === 0) return
    setRenamed((map) => {
      const left = {}
      let stale = false
      for (const [id, entry] of Object.entries(map)) {
        const session = (sessions ?? []).find((s) => s.id === id)
        const known = chats[id]?.updated_at ?? session?.updated_at
        const title = chats[id]?.title ?? session?.title
        if (overlayStale(entry?.stamp ?? null, known) || overlayCarried(entry, title)) stale = true
        else left[id] = entry
      }
      return stale ? left : map
    })
  }, [chats, sessions, renamed])

  // Open a chat in a new pane beside the focused one.
  const fitsWorkspace = candidate => {
    const box = document.querySelector('.split-area')?.getBoundingClientRect()
    return Boolean(box && layoutFits(candidate, box.width, box.height))
  }
  const canSplitChat = (id, dir, before) => !botRoute(id, sessionIndex) && (Boolean(paneForView(layout, view, id)) || fitsWorkspace(splitLeaf(layout, layout.focus, dir, id, before)) && paneCount(layout) < MAX_PANES)
  const splitWorkspace = (id, dir, before = false) => setLayout(current => {
    const candidate = splitLeaf(current, id, dir, 'new', before)
    return fitsWorkspace(candidate) ? candidate : current
  })
  const openBeside = (id, dir = 'row', before = false) => {
    if (botRoute(id, sessionIndex)) return openInFocus(id)
    const holder = isChatView(id) || isPluginView(id) ? paneForView(layout, view, id) : null
    if (holder) { setLayout(l => focusLeaf(l, holder.id)); return }
    const session = (sessions ?? []).find((s) => s.id === id)
    if (session) ensureChat(session)
    const next = splitLeaf(layout, layout.focus, dir, id, before)
    if (next !== layout && fitsWorkspace(next)) setLayout(next)
  }

  // The race's chats arrived: one pane each, in the order they were picked.
  // The plan lives in race.js, and it hands back the chat the primary pane must
  // navigate to (an empty primary's view is the navigation, not a leaf field)
  // plus the panes to open beside it, so the shell keeps owning the layout.
  const startRace = (ids) => {
    const { primary, layout: next } = raceLayout(layout, ids)
    if (primary) openSession(primary)
    if (next !== layout) setLayout(next)
  }

  // Whether a drop on a pane edge may open a new pane at all, read by the
  // drop and by the pane that draws the tint. The cap and the phone rule live
  // here once: splitting is refused at four panes, and a phone has no panes.
  const panesCanSplit = !isMobile && paneCount(layout) < MAX_PANES

  // A chat dropped on a pane: the middle opens it in that pane, an outer band
  // moves it into a new pane on that side. Where no split can happen the drop
  // opens in the pane it landed on, and a chat dropped back on the pane it
  // already lives in is not a move.
  const dropInPane = (leafId, id, place) => {
    const leaf = leafById(layout, leafId)
    if (!leaf) return
    if (botRoute(id, sessionIndex)) return openInFocus(id)
    const session = (sessions ?? []).find((s) => s.id === id)
    if (session) ensureChat(session)
    const source = paneForView(layout, view, id)
    const bounds = document.querySelector('.split-area')?.getBoundingClientRect()
    if (source) {
      if (place.zone === 'center' || source.id === leafId) setLayout(l => focusLeaf(l, source.id))
      else {
        const candidate = dockPane(layout, source.id, leafId, place.zone)
        if (bounds && layoutFits(candidate, bounds.width, bounds.height)) setLayout(candidate)
      }
      return
    }
    if (place.zone === 'center' || !panesCanSplit) {
      if (leaf.view === null) {
        setLayout(l => focusLeaf(l, leaf.id))
        openSession(id)
      } else {
        setLayout((l) => focusLeaf(setLeafView(l, leaf.id, id), leaf.id))
      }
      return
    }
    const candidate = splitLeaf(layout, leafId, place.dir, id, place.before)
    if (bounds && layoutFits(candidate, bounds.width, bounds.height)) setLayout(candidate)
  }
  // A chat asks to show another beside it - a lead's team bar opening a
  // worker, a worker's "Started by" chip going back to its lead: in the
  // pane that already shows it, else in a new one beside the asking chat's
  // pane (the main view where there are no panes, as on the phone).
  const besideRequest = useRef(null)
  besideRequest.current = ({ from, chat, decision }) => {
    const session = (sessions ?? []).find((s) => s.id === chat)
    if (!session) return
    const address = botRoute(chat, sessionIndex)
    if (address) return openBots(address, decision)
    ensureChat(session)
    // A worker waiting for the user opens at the decision it waits on: the
    // same jump a search result makes to the message it found.
    if (decision) setSearchMessage({ chat, message: decision })
    const holder = leaves(layout.root).find((l) => (l.view ?? view) === chat)
    if (holder) {
      setLayout((l) => focusLeaf(l, holder.id))
      return
    }
    if (isMobile) {
      openInFocus(chat)
      return
    }
    const origin = leaves(layout.root).find((l) => (l.view ?? view) === from) ?? focused
    const next = splitLeaf(layout, origin.id, 'row', chat)
    if (next === layout || !fitsWorkspace(next)) openInFocus(chat)
    else setLayout(next)
  }
  // A pane can end up holding a bot's chat: one restored from before, or New
  // chat's own pane after a message to `@bot`. The pane goes back to New chat,
  // and the one that was in front leads into Bots.
  useEffect(() => {
    const strays = leaves(layout.root).filter((leaf) => leaf.view && botRoute(leaf.view, sessionIndex))
    if (!strays.length) return
    setLayout((l) => strays.reduce((next, leaf) => setLeafView(next, leaf.id, 'new'), l))
    const front = strays.find((leaf) => leaf.id === layout.focus)
    if (front) openInFocus(front.view)
  })
  useEffect(() => onBesideRequest((request) => besideRequest.current?.(request)), [])

  // Right-click in the main area: split from the pane under the cursor,
  // and act on the chat it shows. Text fields are handled by the one listener
  // below, before this sees them.
  const [paneMenu, setPaneMenu] = useState(null)
  // Moving a pane's chat to another project, from its right-click menu.
  // Text fields: the engine's own context menu is off in the console, so a
  // right click in an input, a textarea or a contenteditable had nothing at
  // all. One capture listener at the document serves every field in every
  // view and popup, and it only acts on fields: the pane menu and the
  // sidebar's row menu are left exactly as they were.
  const [textMenu, setTextMenu] = useState(null)
  useEffect(() => {
    const onMenu = (e) => {
      const el = textFieldOf(e.target)
      if (!el || keepsNativeTextMenu(e)) return
      e.preventDefault()
      e.stopPropagation()
      setTextMenu({ x: e.clientX, y: e.clientY, el })
    }
    document.addEventListener('contextmenu', onMenu, true)
    return () => document.removeEventListener('contextmenu', onMenu, true)
  }, [])
  const onMainContextMenu = (e) => {
    if (isMobile) return
    const t = e.target
    if (t.closest?.('input, textarea, select, a, [contenteditable="true"], .ctx-menu, .nc-menu')) return
    if (window.getSelection()?.toString()) return
    const leafId = t.closest?.('[data-leaf-id]')?.dataset.leafId ?? layout.focus
    e.preventDefault()
    setLayout((l) => focusLeaf(l, leafId))
    // An open chat draws its own menu, the same one its "..." opens, with the
    // pane's rows around it. Any other view has the pane's rows alone.
    // A bot's conversation names its menu, since the pane shows Bots.
    const shown = t.closest?.('[data-chat-menu]')?.dataset.chatMenu ?? leafById(layout, leafId)?.view ?? view
    const at = { x: e.clientX, y: e.clientY }
    if (openChatMenu(shown, { ...at, ...paneRows(leafId) })) setPaneMenu(null)
    else setPaneMenu({ ...at, leafId })
  }

  // An archived or deleted chat leaves every pane that shows it.
  const leaveChat = (id) => {
    for (const leaf of leaves(layout.root)) {
      if ((leaf.view ?? view) !== id) continue
      if (leaf.view === null) navigate('new')
      else setLayout((l) => setLeafView(l, leaf.id, 'new'))
    }
  }

  // A lead with workers asks first, and "never mind" leaves it where it is.
  const archiveChat = (id) => {
    Promise.resolve(setChatArchived(id, true)).then((done) => {
      if (done !== false) leaveChat(id)
    })
  }

  // What the pane itself offers, before and after the menu of what it shows.
  const paneRows = (leafId) => {
    if (!leafById(layout, leafId)) return { before: [], after: [] }
    const full = paneCount(layout) >= MAX_PANES
    const split = (dir, before) => () => splitWorkspace(leafId, dir, before)
    const blocked = (dir, before) => full || !fitsWorkspace(splitLeaf(layout, leafId, dir, 'new', before))
    // The same four words as the pane header's menu, so a split is called
    // one thing everywhere it can be started.
    const before = [
      // The arrows alone do not say what they do: the label names their row.
      { header: full ? `Split (${MAX_PANES} panes is the most)` : 'Split' },
      { label: 'Split right', inline: true, icon: <ArrowRight size={14} />, hint: kb.label('split-right'), disabled: blocked('row', false), onSelect: split('row', false) },
      { label: 'Split down', inline: true, icon: <ArrowDown size={14} />, hint: kb.label('split-down'), disabled: blocked('col', false), onSelect: split('col', false) },
      { label: 'Split left', inline: true, icon: <ArrowLeft size={14} />, disabled: blocked('row', true), onSelect: split('row', true) },
      { label: 'Split up', inline: true, icon: <ArrowUp size={14} />, disabled: blocked('col', true), onSelect: split('col', true) },
    ]
    const after = paneCount(layout) > 1
      ? [{ label: 'Close pane', icon: <X size={14} />, hint: kb.label('close-pane'), onSelect: () => closePane(leafId) }]
      : []
    return { before, after }
  }
  const paneMenuItems = (leafId) => {
    const { before, after } = paneRows(leafId)
    return aroundMenu(before, [], after)
  }

  // The sidebar's + : New chat, with the Add project flow engaged.
  const addProject = () => {
    setAddProjectOpen(true)
    navigate('new')
    closeSidebarOverlay()
  }

  const finishOnboarding = () => {
    try {
      localStorage.setItem(OB_KEY, '1')
    } catch {
      /* storage unavailable */
    }
    setOnboarded(true)
  }

  const replayOnboarding = () => {
    try {
      localStorage.removeItem(OB_KEY)
    } catch {
      /* storage unavailable */
    }
    setOnboarded(false)
  }

  // On a phone (portrait or landscape) the sidebar is a drawer over the page; back closes it.
  usePhoneHistory(isMobile || narrow)
  useBack((isMobile || narrow) && sidebarOpen, () => setSidebarOpen(false))

  // Keyboard actions the shell owns (keyboard.jsx): navigation, views,
  // the focused chat's archive, and the layout.
  const kb = useKeyboard()
  const activeKeys = onboarded
  const desk = onboarded && !isMobile
  const [palette, setPalette] = useState(null)
  const [sidebarSearchMode, setSidebarSearchMode] = useState(() => loadPrefs().sidebar_search)
  const [sidebarTools, setSidebarTools] = useState(() => loadPrefs().sidebar_tools)
  const [searchTarget, setSearchTarget] = useState(null)
  useEffect(() => {
    if (searchTarget && searchTarget.view !== (isBotsView(view) ? BOTS_VIEW : view)) setSearchTarget(null)
  }, [searchTarget, view])
  const openSearch = (catalog = null, fromRail = false) => setPalette({ catalog, fromRail })
  const mobileSearchApi = useMemo(
    () => (isMobile && activeMobileMachine ? apiFor(activeMobileMachine) : api),
    [api, apiFor, activeMobileMachine],
  )
  const searchWorkspace = useSearchWorkspace(
    Boolean(palette) && (!isMobile || Boolean(activeMobileMachine)),
    mobileSearchApi,
  )
  // The race modal: the palette's row opens it, and it hands back the chats it
  // created so the shell can lay them out in the panes it already owns.
  const [racing, setRacing] = useState(false)
  // Saving the window's shape: the palette's row opens the dialog, and the
  // dialog writes it through layouts.js into this console's own storage.
  const [savingLayout, setSavingLayout] = useState(false)
  // A saved shape that would replace panes already open: asked once, then applied.
  const [pendingRestore, setPendingRestore] = useState(null)
  // The view open over the app, if any: settings, metrics or mobile.
  const [popup, setPopup] = useState(null)
  const [settingsTarget, setSettingsTarget] = useState(null)
  const [metricsTarget, setMetricsTarget] = useState(null)
  const showPopup = useCallback((asked, said) => {
    const { name, options } = popupFor(asked, said)
    setSidebar((current) => (isMobile || current.narrow) && current.sidebarOpen ? { ...current, sidebarOpen: false } : current)
    if (name === 'settings') setSettingsTarget(options?.section ? { ...options } : null)
    if (name === 'metrics') setMetricsTarget(options?.key ? { ...options } : null)
    setPopup(name)
  }, [])
  useEffect(() => onPopup(showPopup), [showPopup])
  // An address from when Settings was a page: `#settings` opens it still.
  const [askedPopup] = useState(() => location.hash.slice(1))
  useEffect(() => { if (opensPopup(askedPopup)) showPopup(askedPopup) }, [askedPopup, showPopup])
  const [sheet, setSheet] = useState(false)
  const [presetProject, setPresetProject] = useState(null)
  // A New chat opened from "New chat with this setup": the fields chat-setup.js
  // read off the chat, plus a nonce so a second press of the same row applies
  // again (the view settles it once per nonce).
  const [setupSeed, setSetupSeed] = useState(null)
  const [openDevice, setOpenDevice] = useState(null)
  const goView = (id) => {
    if (opensPopup(id)) {
      showPopup(id)
      return
    }
    // A view opens in the mode the person is in: Machines manages the
    // account's computers from Local too, and Back finds the chats they left.
    openInFocus(currentView(id))
  }

  // A plugin opens its own view (ui.openView) where the sidebar would, and
  // its block of Settings > Plugins (ui.openSettings, the Installed tab's
  // Settings button). Set on every render: the handlers read this render's
  // layout.
  const pluginHost = usePlugins()
  const setPluginNavigation = pluginHost?.setNavigation
  const pluginViewInfo = pluginHost?.viewInfo
  // The place RMA reopened at gives way to New chat once it is known to be
  // gone. A chat of RMA's own needs nothing here: bootSeed only opens one the
  // session list holds.
  const [reopened, setReopened] = useState(reopenedView)
  const reopenedPlugin = isPluginView(reopened) ? pluginViewInfo?.(reopened) : null
  const reopenedGone = isNativeChatId(reopened)
    ? nativeCatalog.revision != null && !nativeIndex.byId.has(reopened)
    : isPluginView(reopened)
      ? shellConsole.plugins != null && (!reopenedPlugin?.plugin?.enabled || (reopenedPlugin.record != null && !reopenedPlugin.view))
      : isFeatureView(reopened) && !featureOn(reopened)
  useEffect(() => {
    if (!reopenedGone) return
    setReopened(null)
    if (view === reopened) navigate('new', { replace: true })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reopenedGone])
  // What the sidebar shows as current: a popup over the focused pane's view.
  const activePane = focused?.view ?? view
  const linkedActive = nativeIndex.byId.get(activePane)?.rma_session_id
  const sidebarActive = popup ?? (activePane === 'new' ? null : isBotsView(activePane) ? BOTS_VIEW : nativeIndex.links.has(linkedActive) ? linkedActive : activePane)
  useEffect(() => {
    setPluginNavigation?.({
      openView: (key) => openInFocus(key),
      frontProject: () => frontProject(sidebarActive, { sessions, projects, viewInfo: pluginViewInfo }),
      // A plugin that ships with RMA names its own page (`section`).
      openSettings: (pluginId, section = null) => {
        showPopup('settings', section ? { section } : { section: 'plugins', key: settingsKey(pluginId) })
      },
      openModels: (need) => setAccountManager(need),
    })
  })

  // A saved shape arrived from the palette's Layouts page or the pane header,
  // already checked against this window's room and already resolved (a chat role
  // is the chat current now). A restore replaces whatever panes are open, so it
  // asks once when something would be lost, then applies the shape with every
  // pane held above the readable floor. Setting the tree is the restore; the
  // primary pane's view is navigation, so that is the one thing the shell still
  // has to do.
  const restoreNow = (plan) => {
    if (!fitsWorkspace(plan.layout)) { setWorkspaceNotice('This layout needs more room. Enlarge the workspace first.'); return }
    setLayout(plan.layout)
    if (!plan.primaryRole) return
    if (plan.primaryRole === 'new') navigate('new')
    else if (isChatView(plan.primaryRole)) openSession(plan.primaryRole)
    else goView(plan.primaryRole)
  }
  const applySavedLayout = (plan) => {
    if (!plan?.ok) return
    if (!fitsWorkspace(plan.layout)) { setWorkspaceNotice('This layout needs more room. Enlarge the workspace first.'); return }
    const ask = restoreConfirm(plan, layout)
    if (ask) return setPendingRestore({ plan, ask })
    restoreNow(plan)
  }
  // A new chat already in a project (the sidebar's + on a project, the
  // palette's project rows): the home screen with that project chosen and
  // its message box focused.
  const newChatIn = (id, target = null) => {
    // A project row opens a New chat of its own chosen project, so any setup
    // left from the last press of "New chat with this setup" is spent.
    setSetupSeed(null)
    setPresetProject({ id, target, nonce: Date.now(), leafId: leaves(layout.root).find(p => p.view === null).id })
    focusPrimary()
    navigate('new')
    closeSidebarOverlay()
  }
  // Something shared from another app goes to New chat's message box, which
  // takes it as it opens (phone/shared.js).
  const openForShare = useRef(null)
  openForShare.current = () => {
    setPopup(null)
    focusPrimary()
    navigate('new')
    closeSidebarOverlay()
  }
  useEffect(() => {
    if (!isMobile) return undefined
    if (shares.waiting) openForShare.current()
    return shares.onArrival(() => openForShare.current())
  }, [])
  // A chat on a connected model, from the Models page: New chat opens with that
  // App and model already picked.
  const chatOnModel = (seed) => {
    setPopup(null)
    setAccountManager(false)
    setPresetProject(null)
    // The Models page lists this computer's, so the chat runs here.
    setSetupSeed({ nonce: Date.now(), target: null, ...seed, leafId: leaves(layout.root).find((p) => p.view === null).id })
    focusPrimary()
    navigate('new')
    closeSidebarOverlay()
  }
  // Launch a Pending backlog card from BoardView into New chat with its saved
  // prompt merged non-destructively and its project/App seeded when available.
  const startBoardTask = (card) => {
    const primaryLeaf = leaves(layout.root).find((p) => p.view === null)
    const leafId = primaryLeaf?.id ?? layout.focus
    const scope = primaryLeaf && Object.hasOwn(primaryLeaf, 'scope') ? primaryLeaf.scope : null
    const seed = boardStartSeed(card, {
      harnesses: (capabilities?.harnesses ?? []).filter(pickable),
      projects: projects ?? [],
    })
    if (seed.prompt) {
      const destination = scopedComposerKey('new', scope)
      boardDrafts.start(destination, card.id, seed.prompt)
    }
    if (seed.harness || seed.projectId || seed.workspace || (isMobile && activeMobileMachine)) {
      setPresetProject(null)
      setSetupSeed({
        nonce: Date.now(),
        leafId,
        ...(isMobile && activeMobileMachine ? { target: activeMobileMachine } : {}),
        ...(seed.harness ? { harness: seed.harness } : {}),
        ...(seed.projectId ? { projectId: seed.projectId } : {}),
        ...(seed.workspace ? { workspace: seed.workspace } : {}),
      })
    } else {
      setSetupSeed(null)
      setPresetProject(null)
    }
    focusPrimary()
    navigate('new')
    closeSidebarOverlay()
  }
  // New chat opened something. A chat started from a board card is that card's.
  const openStarted = (scope, id, open) => {
    if (isChatView(id)) boardDrafts.opened(scopedComposerKey('new', scope), id)
    open(id)
  }
  // Seed a new chat draft from IssuesView or a feature without losing unsaved text.
  const launchPromptInNewChat = (
    prompt,
    { harnessId = null, model = null, project = null, place = null } = {},
  ) => {
    // A folder of a machine: Files knows which, and Local mode has only this computer's.
    if (place?.machine && !isMobile) keepMode('cloud')
    const primaryLeaf = leaves(layout.root).find((p) => p.view === null)
    const leafId = primaryLeaf?.id ?? layout.focus
    const scope = primaryLeaf && Object.hasOwn(primaryLeaf, 'scope') ? primaryLeaf.scope : null
    if (prompt) {
      const destination = scopedComposerKey('new', scope)
      composerDrafts.write(destination, carryAppDraft(composerDrafts.read(destination), prompt))
    }
    const allowedApp = harnessId
      ? isMobile
        ? harnessId
        : (capabilities?.harnesses ?? []).filter(pickable).find((h) => h.id === harnessId)?.id ?? null
      : null
    if (project) {
      // An issue's chat runs in its project's folder, on the machine that has it.
      setSetupSeed(null)
      setPresetProject({ id: project.id, target: project.machine, nonce: Date.now(), leafId })
    } else if (place) {
      setPresetProject(null)
      setSetupSeed({ nonce: Date.now(), leafId, target: place.machine, workspace: place.workspace, ...(place.projectId ? { projectId: place.projectId } : {}) })
    } else if (allowedApp || (isMobile && activeMobileMachine)) {
      setPresetProject(null)
      setSetupSeed({
        nonce: Date.now(),
        leafId,
        ...(isMobile && activeMobileMachine ? { target: activeMobileMachine } : {}),
        ...(allowedApp ? { harness: allowedApp } : {}),
        ...(model ? { model } : {}),
      })
    } else {
      setSetupSeed(null)
      setPresetProject(null)
    }
    focusPrimary()
    navigate('new')
    closeSidebarOverlay()
  }
  // "New chat with this setup": the focused chat's own fields, read by the same
  // rule the palette offers the row on, and handed to New chat as a seed it
  // settles against today's lists (the preset path in NewChat.jsx). Without a
  // harness this console can offer there is no setup to copy, so nothing opens:
  // a New chat on a different harness is not the setup that was asked for.
  // A chat's / commands ask the app for a view or a new chat (app-requests.js).
  // Set on every render: the handlers read this render's layout and chats.
  const appRequestRef = useRef(null)
  appRequestRef.current = (kind, payload) => {
    if (kind === 'view' && payload.id) goView(payload.id)
    else if (kind === 'files' || kind === 'terminal') {
      if (isMobile) { if (payload.machine) chooseMobileMachine(payload.machine) } else {
        const other = payload.machine && payload.machine !== thisDevice ? payload.machine : null
        if (other) keepMode('cloud')
        setPageMachine(other)
      }
      goView(kind)
    } else if (kind === 'machine') openMachine(payload.id ?? thisDevice)
    else if (kind === 'leave-chat' && payload.chatId) leaveChat(payload.chatId)
    else if (kind === 'new-chat' && payload.chatId) newChatWithSetup(payload.chatId)
    else if (kind === 'open-chat' && payload.chatId) {
      if (payload.session) ensureChat(payload.session)
      if (payload.draft || payload.attachments?.length) {
        const targetLeaf = focused?.view !== null ? focused : leaves(layout.root).find((p) => p.view === null)
        const scope =
          targetLeaf && Object.hasOwn(targetLeaf, 'scope')
            ? targetLeaf.scope
            : targetLeaf?.view === null
              ? null
              : targetLeaf?.id ?? null
        const destination = scopedComposerKey(payload.chatId, scope)
        composerDrafts.write(destination, carryAppDraft(composerDrafts.read(destination), payload.draft))
        for (const item of payload.attachments ?? []) addAttachment(item, destination)
      }
      // A fork can live in the other mode than the window is in, and there the
      // window would put New chat, with New chat's permission, in its place.
      // A split pane shows a chat of either mode, so only the primary one asks.
      const compatible = focused?.view === null ? promotionMode(mode, payload.session, thisDevice) : mode
      if (compatible !== mode) keepMode(compatible)
      openInFocus(payload.chatId)
    }
  }
  useEffect(() => onAppRequest((kind, payload) => appRequestRef.current?.(kind, payload)), [])

  const openMachine = (id) => {
    setOpenDevice({ id, nonce: Date.now() })
    goView('machines')
  }
  // A new chat on a machine chosen in Machines: `null` is this computer.
  const newChatOn = (id, { addProject = false } = {}) => {
    if (addProject) setAddProjectOpen({ target: id })
    if (isMobile) chooseMobileMachine(id)
    else if (id) keepMode('cloud')
    openSeed({ target: id })
  }
  const newChatWithSetup = (chatId) => {
    const record = chats?.[chatId] ?? (sessions ?? []).find((s) => s.id === chatId) ?? null
    const open = (caps) => {
      const setup = chatSetup(record, {
        harnesses: (caps?.harnesses ?? []).filter(pickable),
        projects: projects ?? [],
        thisDevice,
      })
      // A machine that did not answer still opens, where the page says so.
      // A chat of this computer says so, or a page already open on a server stays there.
      if (canSeedChat(setup) || !caps) openSeed(isMobile ? setup : { target: null, ...setup })
    }
    // The Apps are the chat's own machine's.
    const machine = record?.executor && record.executor !== thisDevice ? record.executor : null
    const known = machine ? lastCapabilities(machine) : capabilities
    if (known || !machine) open(known)
    else void capabilitiesFor(machine).then(open)
  }
  // A New chat that opens with what `setup` names.
  const openSeed = (setup) => {
    setPresetProject(null)
    setSetupSeed({ nonce: Date.now(), ...setup, leafId: leaves(layout.root).find(p => p.view === null).id })
    focusPrimary()
    navigate('new')
    closeSidebarOverlay()
  }
  const focusPrimary = () =>
    setLayout((l) => focusLeaf(l, leaves(l.root).find((p) => p.view === null).id))
  useShortcut('new-chat', () => openInFocus('new'), activeKeys)
  // A new chat in the focused chat's project, by the same path as the
  // sidebar's + on that project. A chat outside any registered project (or
  // no chat in focus) gets the ordinary New chat.
  useShortcut(
    'new-chat-in-project',
    () => {
      const record = focusedChatId ? (chats?.[focusedChatId] ?? (sessions ?? []).find((s) => s.id === focusedChatId)) : null
      const setup = record ? chatSetup(record, { projects: projects ?? [], thisDevice }) : null
      if (setup?.projectId) newChatIn(setup.projectId)
      else if (setup?.workspace) openSeed(setup)
      else openInFocus('new')
    },
    activeKeys,
  )
  useShortcut('palette', () => openSearch(), activeKeys)
  useShortcut('cheat-sheet', () => setSheet(true), activeKeys)
  useShortcut('view-settings', () => goView('settings'), activeKeys)
  useShortcut('view-automations', () => {
    if (ruleRequest.waiting() || jobWaiting()) setPageMachine(null)
    goView('automations')
  }, activeKeys)
  useShortcut('view-plugins', () => goView('plugins'), activeKeys)
  useShortcut('view-machines', () => goView('machines'), activeKeys)
  useShortcut('view-account', () => goView('account'), activeKeys)
  useShortcut('view-mobile', () => goView('mobile'), activeKeys)
  useShortcut('view-metrics', () => goView('metrics'), activeKeys)
  useShortcut(
    'archive',
    () => {
      const v = focused?.view ?? view
      if (!focused || !isChatView(v) || !chats[v]) return false
      archiveChat(v)
    },
    activeKeys,
  )
  useShortcut('toggle-sidebar', () => setSidebarOpen((v) => !v), activeKeys)
  useShortcut('toggle-browser', toggleBrowser, activeKeys && canBrowse)
  // The agent of the chat in the primary pane opening a tab opens the browser beside it,
  // showing that tab. Another chat's agent never steals the view: its tab carries its
  // badge in the browser instead. A pane the person closed stays closed until the agent
  // opens another tab, which is what `opened` remembers.
  const primaryChat = useRef(null)
  primaryChat.current = isChatView(view) && !isNativeChatId(view) ? view : null
  useEffect(() => {
    if (!hasTauri || isMobile) return undefined
    const opened = new Set()
    let stop = null
    let gone = false
    import('@tauri-apps/api/event')
      .then(({ listen }) =>
        listen('browser:tab', ({ payload }) => {
          if (!shouldAutoOpen(payload, primaryChat.current, opened)) return
          opened.add(openedKey(payload))
          browserRequest.current?.({ chatId: payload.controller.chat, tab: payload.id, focus: false })
        }),
      )
      .then((unlisten) => {
        if (gone) unlisten()
        else stop = unlisten
      })
      .catch(() => {})
    return () => {
      gone = true
      stop?.()
    }
  }, [])
  useShortcut('toggle-mode', () => switchMode(mode === 'local' ? 'cloud' : 'local'), desk)
  useShortcut('split-right', () => splitWorkspace(layout.focus, 'row'), desk)
  useShortcut('split-down', () => splitWorkspace(layout.focus, 'col'), desk)
  // Ctrl+1..4: the panes in reading order, the way VS Code numbers its
  // editor groups.
  const focusPane = index => {
    const pane = leaves(layout.root)[index]
    if (!pane) return
    setLayout(l => focusLeaf(l, pane.id))
    requestAnimationFrame(() => {
      const element = document.querySelector(`[data-leaf-id="${pane.id}"]`)
      const target = element?.querySelector('textarea:not(:disabled)') ?? element?.querySelector('.split-label')
      target?.focus({ preventScroll: true })
    })
  }
  useShortcut('focus-pane-1', () => focusPane(0), desk)
  useShortcut('focus-pane-2', () => focusPane(1), desk)
  useShortcut('focus-pane-3', () => focusPane(2), desk)
  useShortcut('focus-pane-4', () => focusPane(3), desk)
  // Track conversations currently open in standalone pop-out windows so the
  // sidebar can mark them and avoid duplicate opens.
  const desktopPopout = canPopOutChat()
  const [popoutChatIds, setPopoutChatIds] = useState([])
  useEffect(() => {
    if (!desktopPopout) return undefined
    let active = true
    getChatWindowState()
      .then((state) => {
        if (active && Array.isArray(state?.open_chat_ids)) setPopoutChatIds(state.open_chat_ids)
      })
      .catch(() => {})
    const unlisten = listenChatWindowList((ids) => {
      if (active) setPopoutChatIds(ids)
    })
    return () => {
      active = false
      unlisten()
    }
  }, [desktopPopout])

  const popOutChat = useCallback((id) => {
    if (!desktopPopout || !id) return
    const current = workspaceRef.current
    // A bot is talked to inside Bots, never in a window of its own.
    if (botRoute(id, sessionsById(current.sessions))) return
    const record = current.chats?.[id]
    const session = (current.sessions ?? []).find((s) => s.id === id)
    const renamedEntry = renamed[id]
    const title = renamedEntry?.name ?? renamedEntry ?? record?.title ?? session?.title ?? null
    openChatWindow(id, { title }).catch(() => {})
  }, [desktopPopout, renamed])

  const popoutBridgeRef = useRef(null)
  popoutBridgeRef.current = {
    focusChat: (chatId) => {
      setPopup(null)
      // One that runs outside RMA is only there to read.
      if (isNativeChatId(chatId)) return openSearchChat(chatId)
      const current = workspaceRef.current
      const session = (current.sessions ?? []).find((s) => s.id === chatId)
      if (session) {
        ensureChat(session)
        const compatible = promotionMode(current.mode, session, thisDevice)
        if (compatible !== current.mode) keepMode(compatible)
      }
      openInFocus(chatId)
    },
    forward: (kind, payload) => {
      if (kind === 'view' && payload?.id) {
        goView(payload.id)
      } else if (kind === 'popup' && payload?.name) {
        showPopup(payload.name, payload.options ?? {})
      } else if (kind === 'browser') {
        if (!canBrowse) return
        browserRequest.current = payload
        setBrowserAsk(payload)
        setBrowserOpen(true)
      } else if (kind === 'new-chat') {
        if (payload?.seed) {
          setSetupSeed({ ...payload.seed, leafId: leaves(layout.root).find((p) => p.view === null)?.id ?? layout.focus, nonce: Date.now() })
          focusPrimary()
          navigate('new')
        } else if (payload?.chatId) {
          newChatWithSetup(payload.chatId)
        } else {
          openInFocus('new')
        }
      } else if (kind === 'open-chat' && payload?.chatId) {
        appRequestRef.current?.('open-chat', payload)
      } else if (kind === 'beside' && payload?.chat) {
        openBeside(payload.chat)
      }
    },
  }
  useEffect(() => {
    if (!desktopPopout) return undefined
    const offFocus = listenFocusInMain((chatId) => popoutBridgeRef.current?.focusChat(chatId))
    const offForward = listenForwardedAction((kind, payload) => popoutBridgeRef.current?.forward(kind, payload))
    return () => {
      offFocus()
      offForward()
    }
  }, [desktopPopout])

  useShortcut(
    'pop-out-chat',
    () => {
      if (!desktopPopout || !focusedChatId) return false
      popOutChat(focusedChatId)
    },
    desk && desktopPopout && Boolean(focusedChatId),
  )

  const closePane = id => {
    const next = closeWorkspacePane(layout, id, view)
    if (next.layout === layout) return
    setLayout(next.layout)
    const record = chats[next.primaryView] ?? (sessions ?? []).find(s => s.id === next.primaryView)
    const compatibleMode = promotionMode(mode, record, thisDevice)
    if (compatibleMode !== mode) keepMode(compatibleMode)
    if (next.primaryView !== view) navigate(next.primaryView)
  }
  // Closing the navigation owner promotes an adjacent surviving pane.
  useShortcut(
    'close-pane',
    () => {
      if (!focused || paneCount(layout) < 2) return false
      closePane(focused.id)
    },
    desk,
  )
  // The palette's recent chats: the navigation history, newest first.
  const recentChatIds = [...new Set([...history].reverse().filter(isChatView))]
  const primaryFocused = focused?.view === null

  // What the primary pane shows: the view the app's navigation points at.
  // Until this device is in an account, home is the sign-in door. Every
  // other view still opens - a QR connection does not sign in, and
  // Machines, chats, and the rest carry their own empty state.
  const mobileMachineControl = isMobile ? (
    <MobileMachineBar
      devices={devices}
      thisDevice={thisDevice}
      selectedId={activeMobileMachine}
      onSelect={chooseMobileMachine}
      inline
    />
  ) : null
  const pluginsControl = isMobile ? (
    <MobilePluginSettings
      machineId={mobilePluginTarget ?? activeMobileMachine ?? 'local'}
      onSelectMachine={setMobilePluginTarget}
      onBrowse={() => {
        setPopup(null)
        goView('plugins')
      }}
    />
  ) : pageMachines.length > 1 ? (
    <PageMachine machines={pageMachines} machine={pageMachine} onMachine={setPageMachine}>
      <PageMachinePicker start />
      <PageMachineContent withPlugins>
        <PluginSettings onBrowse={() => {
          setPopup(null)
          goView('plugins')
        }} />
      </PageMachineContent>
    </PageMachine>
  ) : null

  const wrapMobileSettings = (node) =>
    isMobile ? (
      <MobileMachineScope
        machineId={activeMobileMachine}
        onSelectMachine={chooseMobileMachine}
        allowLocal
        hideBar
      >
        {node}
      </MobileMachineScope>
    ) : (
      node
    )

  // A feature view gets the same few handles the built-in views are handed. A
  // phone runs no chats, so a view whose manifest says `mobileScoped` first
  // picks the Machine it talks to, as Bots and Automations do. Files and Terminal
  // name it in the line that says where the folder is.
  const featureContent = (id, inPopup = false) => {
    const node = (
      <FeatureView id={id} web={false} paired={false} popup={inPopup}
        searchTarget={searchTarget?.view === id ? searchTarget : null}
        onOpenView={goView} onOpenChat={openSession} onStartChat={launchPromptInNewChat}
        onClose={inPopup ? () => setPopup(null) : null} />
    )
    const scope = featureById(id)?.mobileScoped
    return isMobile && scope ? (
      <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine} allowLocal={scope === 'allow-local'} hideBar={NAMES_ITS_MACHINE.has(id)}>
        {NAMES_ITS_MACHINE.has(id) ? <PageMachine machines={mobileMachines} machine={activeMobileMachine} onMachine={chooseMobileMachine} scoped={false}>{node}</PageMachine> : node}
      </MobileMachineScope>
    ) : NAMES_ITS_MACHINE.has(id) ? (
      <PageMachine machines={pageMachines} machine={pageMachine} onMachine={setPageMachine}>{node}</PageMachine>
    ) : node
  }

  // The daemon answers, but this chat's stream does not come back.
  const staleNotice = (id) => <StaleNotice stale={Boolean(reconnecting?.[id])} after={4000} onRetry={() => refreshChat(id)} />

  const primaryContent = (
    // Account is a page of Settings; an old link or a saved layout may name it.
    view === 'settings' || view === 'account' ? (
      wrapMobileSettings(
        <SettingsView
          key={view}
          target={view === 'account' ? ACCOUNT_PAGE : null}
          onOpenTeams={() => openInFocus('teams')}
          onOpenMachines={() => goView('machines')}
          nativeHistory={nativeCatalog}
          nativeArchived={nativeArchived}
          onReplay={replayOnboarding}
          onOpenChat={(id) => isNativeChatId(id) ? openSearchChat(id) : openSession(id)}
          onManualConnect={() => setManualConnect(true)}
          onAddProject={addProject}
          onBrowsePlugins={() => goView('plugins')}
          onSidebarSearchChange={setSidebarSearchMode}
          onSidebarToolsChange={setSidebarTools}
          machineControl={mobileMachineControl}
          pluginsControl={pluginsControl}
        />,
      )
    ) : isPluginView(view) ? (
      // A plugin's view runs in this console, in Local and Cloud alike.
      <PluginView viewKey={view} />
    ) : isFeatureView(view) ? (
      featureContent(view)
    ) : view === 'teams' ? (
      <TeamsView key={teamsAccount} directory={directory} email={cloud?.account?.email} signedIn={Boolean(teamsAccount)} signInEnded={directory.state?.signInEnded}
        harnesses={capabilities?.harnesses ?? null} renderApps={renderTeamApps} askShared={askShared} actShared={actShared} onOpenChat={openInFocus} synced={mode === 'cloud'}
        computer={isMobile ? {
          id: activeMobileMachine ?? undefined, name: mobileMachines.find((m) => m.id === activeMobileMachine)?.name, items: mobileMachines, choose: chooseMobileMachine,
        } : HERE} />
    ) : view === 'mobile' ? (
      <MobileView />
    ) : view === 'metrics' ? (
      isMobile ? (
        <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine} allowLocal>
          <MetricsView />
        </MobileMachineScope>
      ) : (
        <MetricsView />
      )
    ) : view === 'plugins' || view === 'skills' ? (
      <PageMachine machines={pageMachines} machine={pageMachine} onMachine={setPageMachine}>
      <SkillsPluginsPage view={view} onSelect={goView}>
        {view === 'plugins' ? (
          isMobile ? (
            <MobileMachineScope
              machineId={mobilePluginTarget ?? activeMobileMachine ?? 'local'}
              onSelectMachine={setMobilePluginTarget}
              allowLocal
              withPlugins
            >
              <PluginsView />
            </MobileMachineScope>
          ) : <PageMachineContent withPlugins><PluginsView /></PageMachineContent>
        ) : isMobile ? (
          <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine}>
            <SkillsView searchTarget={searchTarget?.view === 'skills' ? searchTarget : null} />
          </MobileMachineScope>
        ) : <PageMachineContent><SkillsView searchTarget={searchTarget?.view === 'skills' ? searchTarget : null} /></PageMachineContent>}
      </SkillsPluginsPage>
      </PageMachine>
    ) : view === 'board' ? (
      <BoardView
        mode={mode}
        searchTarget={searchTarget?.view === 'board' ? searchTarget : null}
        onOpenChat={openSession}
        onStartTask={startBoardTask}
        renamedTitles={Object.fromEntries(
          Object.entries(renamed).map(([id, entry]) => [id, entry?.name ?? entry]),
        )}
      />
    ) : isBotsView(view) ? (
      (() => {
        const machine = isMobile ? activeMobileMachine : pageMachine
        const machines = isMobile ? mobileMachines : mode === 'cloud' || pageMachine ? machinePickerItems(devices, thisDevice) : []
        const botsView = (
          <BotsView
            key={machine ?? 'here'}
            view={view}
            sidebarTarget={isMobile || narrow ? null : botSidebar}
            onNavigate={navigate}
            onLeave={leaveBots}
            onBackInBots={() => (hIndex > 0 && history[hIndex - 1] === BOTS_VIEW ? goBack() : navigate(BOTS_VIEW, { replace: true }))}
            machine={machine}
            machines={machines}
            onMachine={(id) => { chooseBotMachine(id); navigate(BOTS_VIEW, { replace: true }) }}
            shell={{ value: shellConsole, synced: mode === 'cloud' }}
            searchTarget={searchTarget?.view === BOTS_VIEW ? searchTarget : null}
            onShown={setShownBotChat}
            onOpenView={goView}
            chatProps={(record) => ({
              focused: primaryFocused,
              onOpenPlugins: openPlugins,
              searchMessage: searchMessage?.chat === record.id ? searchMessage : null,
              onSearchMessageRevealed: clearSearchMessage,
            })}
          />
        )
        return machine ? (
          <MobileMachineScope machineId={machine} onSelectMachine={chooseBotMachine} hideBar>
            {botsView}
          </MobileMachineScope>
        ) : isMobile ? <MobileMachineScope machineId={null} onSelectMachine={chooseMobileMachine} /> : botsView
      })()
    ) : view === 'memory' ? (
      isMobile ? (
        <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine}>
          <MemoryView />
        </MobileMachineScope>
      ) : (
        <PageMachine machines={pageMachines} machine={pageMachine} onMachine={setPageMachine}>
          <PageMachineContent frame="memory"><MemoryView /></PageMachineContent>
        </PageMachine>
      )
    ) : view === 'artifacts' ? (
      isMobile ? (
        <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine}>
          <ArtifactPanel standalone />
        </MobileMachineScope>
      ) : (
        <ArtifactPanel standalone />
      )
    ) : view === 'issues' ? (
      (() => {
        const issuesView = (
          <IssuesView
            key={isMobile ? activeMobileMachine : mode}
            machine={isMobile ? activeMobileMachine : null}
            everyMachine={!isMobile && mode === 'cloud'}
            onStartChat={launchPromptInNewChat}
            onAddProject={addProject}
          />
        )
        return isMobile ? (
          <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine}>
            {issuesView}
          </MobileMachineScope>
        ) : issuesView
      })()
    ) : view === 'automations' ? (
      isMobile ? (
        <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine}>
          <AutomationsView onOpenChat={openSession} searchTarget={searchTarget?.view === 'automations' ? searchTarget : null} />
        </MobileMachineScope>
      ) : (
        <PageMachine machines={pageMachines} machine={pageMachine} onMachine={setPageMachine}>
          <PageMachineContent frame="automations">
            <AutomationsView onOpenChat={openSession} searchTarget={searchTarget?.view === 'automations' ? searchTarget : null} />
          </PageMachineContent>
        </PageMachine>
      )
    ) : mode === 'cloud' && needsSignIn(cloud) && view === 'new' ? (
      <CloudMode onBackToLocal={isMobile ? null : () => switchMode('local')} />
    ) : (
      <>
        {view === 'new' &&
          (bootSeed && !sessionsAnswered && connection.state !== 'error' ? (
            <div className="cv-none"><LoadingIndicator label="Opening your chat" /></div>
          ) : (
            <NewChat
              onUsageAccount={setDraftUsage}
              onOpen={(id) => openStarted(null, id, openSession)}
              mode={mode}
              defaultTarget={isMobile ? activeMobileMachine : null}
              addProjectOpen={addProjectOpen}
              onAddProjectDone={() => setAddProjectOpen(false)}
              presetProject={presetProject}
              setupSeed={setupSeed}
              focused={primaryFocused}
              onOpenPlugins={openPlugins}
            />
          ))}
        {view === 'machines' && (
          <MachinesView
            openDevice={openDevice}
            activeMachineId={isMobile ? activeMobileMachine : null}
            onPickMachine={isMobile ? chooseMobileMachine : null}
            onOpenChat={openSession}
            onNewChat={newChatOn}
          />
        )}
        {!STATIC_VIEWS.includes(view) &&
          (chat ? (<>
            {staleNotice(chat.id)}
            <ChatView key={chat.id} chat={chat} focused={primaryFocused}
              onRename={() => openRename(chat.id)}
              onRetitle={(next) => renameTo(chat.id, next)}
              onPopOut={desktopPopout ? () => popOutChat(chat.id) : null}
              searchMessage={searchMessage?.chat === chat.id ? searchMessage : null}
              onSearchMessageRevealed={clearSearchMessage} />
          </>) : (
            <div className="cv-none">That chat is no longer in this workspace.</div>
          ))}
      </>
    )
  )

  const pluginViews = usePlugins()?.views
  const paneLabel = (leaf) => {
    const v = leaf.view ?? view
    if (v === 'new') return 'New chat'
    if (isBotsView(v)) return 'Bots'
    if (isFeatureView(v)) return featureById(v).label
    if (STATIC_VIEWS.includes(v)) return v[0].toUpperCase() + v.slice(1)
    if (isPluginView(v)) return pluginViews?.find((p) => p.key === v)?.title ?? 'Plugin'
    return chats[v]?.title ?? nativeIndex.byId.get(v)?.title ?? 'Chat'
  }

  // A split pane holds a chat or a New chat composer; the same chats and
  // composers serve Local and Cloud, so one window mixes both.
  const openPaneResult = (leafId, id, originMode) => {
    const current = workspaceRef.current
    const result = paneCompletion(current.layout, leafId, id)
    if (result.target === 'closed') return
    if (result.target === 'primary') {
      const record = current.chats[id] ?? (current.sessions ?? []).find(s => s.id === id)
      const compatibleMode = record ? promotionMode(current.mode, record, thisDevice) : originMode
      if (compatibleMode !== current.mode) keepMode(compatibleMode)
      openSession(id)
    } else setLayout(l => paneCompletion(l, leafId, id).layout)
  }
  const paneContent = (leaf) => {
    const primary = leaf.view === null
    const paneView = leaf.view ?? view
    const scope = Object.hasOwn(leaf, 'scope') ? leaf.scope : primary ? null : leaf.id
    if (isNativeChatId(paneView)) {
      const row = mode === 'local' ? nativeIndex.byId.get(paneView) : null
      if (row) return <OutsideChat key={row.id} row={row} revision={nativeCatalog.revision} focused={leaf.id === layout.focus}
        composerScope={scope}
        searchMessage={searchMessage?.chat === paneView ? searchMessage : null} onSearchMessageRevealed={clearSearchMessage}
        onContinued={(session) => openPaneResult(leaf.id, session.id, mode)} />
      return <div className="cv-none">{mode === 'local' && !nativeCatalog.revision
        ? <LoadingIndicator label="Opening your chat" />
        : 'This chat is not available on this device.'}</div>
    }
    if (isPluginView(paneView)) return <PluginView viewKey={paneView} />
    if (primary && ((STATIC_VIEWS.includes(paneView) || isBotsView(paneView)) && paneView !== 'new'
      || mode === 'cloud' && needsSignIn(cloud) && paneView === 'new'
      || paneView === 'new' && bootSeed && !sessionsAnswered && connection.state !== 'error')) return primaryContent
    if (paneView === 'new') {
      return (
        <NewChat
          onUsageAccount={setDraftUsage}
          onOpen={id => openStarted(scope, id, (chat) => openPaneResult(leaf.id, chat, mode))}
          mode={mode}
          focused={leaf.id === layout.focus}
          composerScope={scope}
          compact={paneCount(layout) > 1}
          addProjectOpen={primary ? addProjectOpen : false}
          onAddProjectDone={primary ? () => setAddProjectOpen(false) : undefined}
          presetProject={presetProject?.leafId === leaf.id ? presetProject : undefined}
          setupSeed={setupSeed?.leafId === leaf.id ? setupSeed : undefined}
          onOpenPlugins={openPlugins}
        />
      )
    }
    if (botRoute(paneView, sessionIndex)) return null
    const paneChat = chats[paneView]
    return paneChat ? (<>
      {staleNotice(paneChat.id)}
      <ChatView key={paneChat.id} chat={paneChat} focused={leaf.id === layout.focus} composerScope={scope}
        onRename={() => openRename(paneChat.id)}
        onRetitle={(next) => renameTo(paneChat.id, next)}
        onPopOut={desktopPopout ? () => popOutChat(paneChat.id) : null}
        searchMessage={searchMessage?.chat === paneChat.id ? searchMessage : null}
        onSearchMessageRevealed={clearSearchMessage} />
    </>) : (
      <div className="cv-none">That chat is no longer in this workspace.</div>
    )
  }

  // Every pane's view is drawn behind a boundary, so a view that throws
  // takes only itself down: the pane answers with a panel that says what
  // happened, while the sidebar, the titlebar and the other panes go on
  // working. The key is the view this pane shows, so navigating away and
  // back hands the next view a boundary with no failure in it; without
  // that, a panel would outlive the view it was about.
  const renderPane = (leaf) => (
    <WorkspacePane
      // Bots stays one view while it moves from bot to bot.
      key={leaf.view ?? (isBotsView(view) ? BOTS_VIEW : view)}
      onNewChat={() => {
        if (leaf.view === null) {
          navigate('new')
          return
        }
        setLayout((l) => focusLeaf(setLeafView(l, leaf.id, 'new'), leaf.id))
      }}
    >
      {paneContent(leaf)}
    </WorkspacePane>
  )

  // First boot cannot render a workspace and then take it away when the
  // grace expires. After a connection has worked, keep its UI on reconnect.
  const showDaemonScreen = !everConnected && (
    connection.state === 'waiting-daemon'
    || (onboarded && (connection.state === 'connecting'
      || connection.state === 'error' || (hasTauri && connection.state === 'new')))
  )
  const workspaceReady = onboarded && !showDaemonScreen && !manualConnect
  const frameRef = useRef(null)
  const drawerSwipe = usePhoneDrawer(frameRef, {
    enabled: isMobile && workspaceReady, swipe: !popup && !browserOpen, open: sidebarOpen, setOpen: setSidebarOpen,
  })
  // On a phone the list of bots is the first screen of Bots, not a drawer.
  const botsOnPhone = isMobile && workspaceReady && isBotsView(view) && Boolean(activeMobileMachine)
  const showBotSidebar = isBotsView(view) && !isMobile && !narrow
  const sidebar = workspaceReady ? (
    <ComponentBoundary label="Sidebar">
    <Sidebar
      open={sidebarOpen}
      botSlot={showBotSidebar ? setBotSidebar : null}
      active={sidebarActive}
      nativeHistory={nativeCatalog}
      nativeSessions={nativeIndex.sessions}
      nativeLinks={mode === 'local' ? nativeIndex.links : null}
      mode={mode}
      teamOffers={directory.offers}
      teamNews={directory.news.length > 0}
      onMode={switchMode}
      onOpenBotChat={openBotChat}
      onSelect={(id) => (opensPopup(id) ? showPopup(id) : openInFocus(id))}
      onSplit={openBeside}
      canSplitChat={canSplitChat}
      onAddProject={addProject}
      onNewChatIn={newChatIn}
      onNewChatOn={newChatOn}
      onOpenMachine={openMachine}
      onReveal={() => setSidebarOpen(true)}
      searchMode={sidebarSearchMode}
      tools={sidebarTools}
      onToolsChange={setSidebarTools}
      onOpenSearch={openSearch}
      onBrowser={canBrowse ? toggleBrowser : null}
      browserOpen={browserOpen}
      draftUsage={draftUsage}
      // The row menu's Rename opens the dialog hosted below; the overlay is
      // the name it shows until the console's own record catches up.
      onRenameChat={openRename}
      onPopOut={desktopPopout ? popOutChat : null}
      popoutChatIds={popoutChatIds}
      renamedTitles={Object.fromEntries(
        Object.entries(renamed).map(([id, entry]) => [id, entry?.name ?? entry]),
      )}
    />
    </ComponentBoundary>
  ) : null

  const searchDialog = palette && workspaceReady && (
    <CommandPalette
      fromRail={palette.fromRail}
      recentChatIds={recentChatIds}
      onClose={() => setPalette(null)}
      onOpenChat={openSearchChat}
      onOpenBotChat={openBotChat}
      nativeSessions={nativeIndex.sessions}
      onOpenProject={newChatIn}
      projectCatalog={isMobile ? palette.catalog ?? [] : null}
      onRace={() => setRacing(true)}
      raceFree={freePanes(layout)}
      panes={paneCount(layout)}
      paneCapacity={isMobile ? 1 : MAX_PANES}
      onWorkspaceLayout={!isMobile ? openWorkspaceLayout : null}
      canRestoreLayout={canRestoreWorkspace}
      onSaveLayout={() => setSavingLayout(true)}
      onRestoreLayout={applySavedLayout}
      onRenameChat={openRename}
      onNewWithSetup={newChatWithSetup}
      focusedChatId={isNativeChatId(focusedChatId) ? null : focusedChatId}
      workspaceActions
      includeChats
      cloudChatsOnly={isMobile}
      stopsEverywhere={isMobile || mode === 'cloud'}
      everyProject={!isMobile && mode === 'cloud'}
      onOpenMachine={openMachine}
      destinations={[
        ...searchViewRows(
          STATIC_VIEWS,
          pluginHost?.viewsFor(frontProject(sidebarActive, { sessions, projects, viewInfo: pluginViewInfo })),
        ),
        ...searchSettingRows({
          mobile: isMobile,
          browser: canBrowse && !isMobile,
          archived: [...archivedSessions(isMobile ? sessionsForMode(sessions, 'cloud', thisDevice) : sessions, archived), ...nativeArchived],
          chats,
          plugins: pluginHost?.settingsPlugins?.map(({ plugin, name, ui }) => ({ id: plugin.id, name, settings: ui.settings })),
        }),
        ...searchWorkspaceRows({ ...searchWorkspace, rules: automations }),
      ]}
      onOpenDestination={({ view: next, setting, record }) => {
        if (setting) showPopup('settings', setting)
        else if (next) {
          setSearchTarget(record ? { view: next, record } : null)
          // What search lists of these pages is this computer's own.
          if (record && !isBotsView(next)) setPageMachine(null)
          goView(next)
        }
      }}
    />
  )

  const body = () => (
    <div
      ref={frameRef}
      className={`app-frame${isMobile ? ' is-mobile' : narrow ? ' is-narrow' : ''}`}
      {...drawerSwipe}
    >
      {/* On a phone the sidebar stays put. The sheet - header and page
          together - slides right to reveal it. */}
      {isMobile && sidebar}
      <div className="app-sheet">
      {isMobile && workspaceReady && <div className="sb-backdrop" onClick={() => setSidebarOpen(false)} />}
      {/* The frameless window has no OS chrome - the titlebar (drag,
          minimize, maximize, close) renders on every screen, onboarding
          included. */}
      {isMobile && workspaceReady && !botsOnPhone && (
        <PhoneHeader
          title={paneLabel({ view: null })}
          menuOpen={sidebarOpen}
          onMenu={() => setSidebarOpen((v) => !v)}
          onBrowser={canBrowse && view === 'new' ? toggleBrowser : undefined}
          browserOn={browserOpen}
          onNewChat={isChatView(view) ? () => navigate('new') : undefined}
          chatsInView={popup ? '' : watchKey}
        />
      )}
      {!isMobile && <TitleBar
        sidebarOpen={sidebarOpen}
        onToggleSidebar={workspaceReady ? () => setSidebarOpen((v) => !v) : undefined}
        onBack={goBack}
        onForward={goForward}
        canBack={workspaceReady && hIndex > 0}
        canForward={workspaceReady && hIndex < history.length - 1}
        onSplit={workspaceReady ? openWorkspaceLayout : undefined}
        workspaceLayoutOpen={Boolean(layoutControl)}
        chatsInView={popup ? '' : watchKey}
        onBrowser={workspaceReady && canBrowse ? toggleBrowser : undefined}
        browserOn={browserOpen}
      />}
      <FeatureShortcuts onOpen={goView} enabled={activeKeys} />
      {/* A view over the app covers the chats, so none counts as looked at. */}
      <NotifyWatcher visible={popup ? '' : watchKey} marked={!botsOnPhone} onOpenChat={(id) => { setPopup(null); openInFocus(id) }} />
      <ConnectedAppsWatcher />
      <IslandBridge onOpenSettings={() => showPopup('settings', { section: 'island' })} />
      {manualConnect ? (
        <div className="app-body">
          <Onboarding
            onDone={() => {
              // Also on the way back from a daemon that stopped: a user who
              // is set up reaches the same form, and it is only a door, not
              // the first run again.
              setManualConnect(false)
              finishOnboarding()
            }}
            // The door has to close both ways: a user who opened the form to
            // look at it can come back to the screen that was healing by
            // itself, which is the only one that offers Try now.
            onDismiss={() => setManualConnect(false)}
            startManual
          />
        </div>
      ) : showDaemonScreen ? (
        // No daemon at all: say so, with the shell's reason when it has
        // one, instead of leaving a setup spinner and no explanation. The
        // console keeps polling, so this leaves by itself when one starts.
        <div className="app-body">
          {/* The form is reachable whether or not this app has been set up
              before: someone whose saved address stopped answering is the
              one who needs to type a new one. */}
          <DaemonStatus onManualConnect={() => setManualConnect(true)} />
        </div>
      ) : !onboarded ? (
        <div className="app-body">
          <Onboarding onDone={finishOnboarding} />
        </div>
      ) : (
        <div className="app-body" inert={isMobile && sidebarOpen}>
          {!isMobile && narrow && sidebarOpen && <div className="sb-backdrop" onClick={() => setSidebarOpen(false)} />}
          {!isMobile && sidebar}
          <main className="main" onContextMenu={onMainContextMenu}>
            {/* The daemon row comes first: while it is up, every list under
                it is the last one the daemon sent, and that is the fact the
                row is there to explain. */}
            {daemonRow && (
              <div className="cn-stack" role="status">
                <div className="cn-row">
                  <span className="cn-title">{daemonRow.title}</span>
                  <span className="cn-text">{daemonRow.note}</span>
                  {daemonRow.action === 'restart' && (
                    <button type="button" className="cn-btn primary" onClick={retryDaemon}>
                      Restart the background service
                    </button>
                  )}
                  <button type="button" className="cn-btn" onClick={() => goView('settings')}>
                    Open Settings
                  </button>
                </div>
              </div>
            )}
            <CloudNotices onReview={() => { setPopup(null); goView('machines') }} />
            <div className="main-row">
              {workspaceNotice && <div className="workspace-notice" role="status">{workspaceNotice}<button type="button" aria-label="Dismiss layout notice" onClick={() => setWorkspaceNotice(null)}><X size={16} /></button></div>}
              {/* One frame for the main area, split or not: with a single
                  pane it is just the app's view (no header), and either way
                  it is where a dragged chat can land and split. */}
              <SplitArea
                layout={layout}
                setLayout={setLayout}
                labelFor={paneLabel}
                renderPane={renderPane}
                onDropInPane={dropInPane}
                canSplit={panesCanSplit}
                onClosePane={closePane}
                onPopOut={desktopPopout ? popOutChat : null}
                onRetitle={renameTo}
                layoutControl={layoutControl}
                onCloseLayoutControl={closeLayoutControl}
                onRoomChange={setWorkspaceRoom}
                onSaveLayout={() => setSavingLayout(true)}
                onRestoreLayout={applySavedLayout}
                // A saved "chat" pane comes back holding the chat on screen, so
                // the header can also say whose pane it is while it is split.
                currentChat={isChatView(view) && !isNativeChatId(view) ? view : null}
              />
              {/* The browser docked right: beside the chat, never instead
                  of it. The floating bar (on the homepage) and the sidebar
                  open and close it. */}
              {/* On the phone it is the whole screen instead, over the app. */}
              {browserOpen && canBrowse && (isMobile ? (
                <BrowserPhoneView onClose={() => setBrowserOpen(false)} askToShow={browserAsk} />
              ) : (
                <>
                  {/* The pane is as wide as the person left it, and this grip is how they
                      leave it: drag to widen or narrow, double-click for the default.
                      A separator, so the keyboard can move it too. */}
                  <div
                    className="bw-grip"
                    role="separator"
                    aria-orientation="vertical"
                    aria-label="Resize the browser pane"
                    aria-valuenow={browserWidth}
                    aria-valuemin={MIN_PANE_WIDTH}
                    tabIndex={0}
                    title="Drag to resize - double-click for the default width."
                    onPointerDown={startBrowserDrag}
                    onDoubleClick={() => {
                      setBrowserWidth(clampPaneWidth(DEFAULT_PANE_WIDTH, window.innerWidth))
                      savePaneWidth(DEFAULT_PANE_WIDTH)
                    }}
                    onKeyDown={(e) => {
                      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
                      e.preventDefault()
                      const step = e.key === 'ArrowLeft' ? -24 : 24
                      const next = clampPaneWidth(browserWidth + step, window.innerWidth)
                      setBrowserWidth(next)
                      savePaneWidth(next)
                    }}
                  />
                  <BrowserPane
                    width={browserWidth}
                    onClose={() => setBrowserOpen(false)}
                    askToShow={browserAsk}
                  />
                </>
              ))}
            </div>
          </main>
          {paneMenu && (
            <ContextMenu
              x={paneMenu.x}
              y={paneMenu.y}
              items={paneMenuItems(paneMenu.leafId)}
              onClose={() => setPaneMenu(null)}
            />
          )}
          {/* The text-field menu: same engine, same keyboard handling, same
              click-away, and it closes when the field goes. */}
          {textMenu && (
            <ContextMenu
              x={textMenu.x}
              y={textMenu.y}
              items={textMenuItems(textMenu.el)}
              onClose={() => setTextMenu(null)}
            />
          )}
          {racing && (
            <RaceModal
              free={freePanes(layout)}
              focusChat={focusedChatId}
              onClose={() => setRacing(false)}
              onStarted={startRace}
            />
          )}
          {savingLayout && (
            <SaveLayoutModal
              layout={layout}
              currentView={view}
              onClose={() => setSavingLayout(false)}
            />
          )}
          {sheet && <ShortcutSheet onClose={() => setSheet(false)} />}
          {pendingRestore && (
            <RestoreLayoutConfirm
              title={pendingRestore.ask.title}
              note={pendingRestore.ask.note}
              confirm={pendingRestore.ask.confirm}
              cancel={pendingRestore.ask.cancel}
              onConfirm={() => {
                restoreNow(pendingRestore.plan)
                setPendingRestore(null)
              }}
              onClose={() => setPendingRestore(null)}
            />
          )}
          {/* Renaming, hosted above every surface that offers it: the sidebar
              passes its row here, and the palette's row will too. */}
          {renaming && (
            <RenameChatModal
            title={
            chats[renaming.id]?.title ??
            (sessions ?? []).find((s) => s.id === renaming.id)?.title ??
            renaming.title
          }
              original={renaming.original}
              chat={chats[renaming.id] ?? (sessions ?? []).find((s) => s.id === renaming.id)}
              synced={renaming.synced}
              onClose={() => setRenaming(null)}
              onRename={(next) => renameTo(renaming.id, next)}
            />
          )}
          {accountManager && (
            <HarnessManagerModal
              {...voiceWindow(accountManager, { api, refreshConnections })}
              onUseModel={isMobile ? null : chatOnModel}
              onClose={() => setAccountManager(false)}
            />
          )}
          {!isMobile && searchDialog}
          {popup && (
            <ViewPopup
              label={{ settings: 'Settings', metrics: 'Metrics', mobile: 'Mobile' }[popup] ?? featureById(popup)?.label}
              onClose={() => setPopup(null)}
              bare={popup === 'settings'}
              full={popup === 'settings'}
            >
              {popup === 'settings' ? (
                wrapMobileSettings(
                  <SettingsView
                    nativeHistory={nativeCatalog}
                    nativeArchived={nativeArchived}
                    onClose={() => setPopup(null)}
                    target={settingsTarget}
                    onSidebarSearchChange={setSidebarSearchMode}
                    onSidebarToolsChange={setSidebarTools}
                    machineControl={mobileMachineControl}
                    onUseModel={isMobile ? null : chatOnModel}
                    pluginsControl={pluginsControl}
                    onManualConnect={() => {
                      setPopup(null)
                      setManualConnect(true)
                    }}
                    onAddProject={() => {
                      setPopup(null)
                      addProject()
                    }}
                    onBrowsePlugins={() => {
                      setPopup(null)
                      goView('plugins')
                    }}
                    onOpenTeams={() => {
                      setPopup(null)
                      openInFocus('teams')
                    }}
                    onOpenMachines={() => {
                      setPopup(null)
                      goView('machines')
                    }}
                    onReplay={() => {
                      setPopup(null)
                      replayOnboarding()
                    }}
                    onOpenChat={(id) => {
                      setPopup(null)
                      if (isNativeChatId(id)) openSearchChat(id)
                      else openSession(id)
                    }}
                  />,
                )
              ) : popup === 'metrics' ? (
                isMobile ? (
                  <MobileMachineScope machineId={activeMobileMachine} onSelectMachine={chooseMobileMachine} allowLocal>
                    <MetricsView />
                  </MobileMachineScope>
                ) : (
                  <MetricsView target={metricsTarget} />
                )
              ) : isFeatureView(popup) ? (
                <ComponentBoundary label={featureById(popup).label}>{featureContent(popup, true)}</ComponentBoundary>
              ) : (
                <MobileView />
              )}
            </ViewPopup>
          )}
        </div>
      )}
      </div>
      {isMobile && searchDialog}
    </div>
  )

  return (
    <PhoneLayoutContext.Provider value={isMobile || narrow}>
      <TeamsContext.Provider value={teamsForChats}>
        <PhoneHeaderProvider>{body()}</PhoneHeaderProvider>
      </TeamsContext.Provider>
    </PhoneLayoutContext.Provider>
  )
}

export default function App() {
  const popout = popoutChatTarget()
  return (
    <ConsoleProvider>
      <KeyboardProvider>
        <PluginProvider>
          <div className="app">
            {popout ? <ChatWindowShell initialChatId={popout.chatId} /> : <Shell />}
            {/* What becomes of a lead's workers when it is archived or deleted. */}
            <LeadWorkersModal />
            <MoveWatcher />
          </div>
        </PluginProvider>
      </KeyboardProvider>
    </ConsoleProvider>
  )
}
