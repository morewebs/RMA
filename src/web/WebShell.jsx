// The web console's shell: the desktop console's Cloud workspace in a browser.
// Signed-in account sessions get full desktop parity (plugins, automations,
// bots, skills, issues, board, split panes, settings, metrics, rename,
// changes, command palette, shortcuts) backed by the encrypted peer link to the
// selected machine. QR-paired guest sessions stay scoped to guest-safe controls.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, X } from '@phosphor-icons/react'
import ComponentBoundary from '../ComponentBoundary.jsx'
import Sidebar from '../Sidebar.jsx'
import NewChat from '../NewChat.jsx'
import ChatView from '../ChatView.jsx'
import PluginsView from '../PluginsView.jsx'
import { usePluginUpdateChecks } from '../PluginUpdates.jsx'
import { useWaitingMessages } from '../use-waiting-messages.js'
import AutomationsView from '../AutomationsView.jsx'
import BoardView from '../BoardView.jsx'
import { boardStartSeed } from '../board.js'
import { boardDrafts } from '../board-draft.js'
import BotsView from '../BotsView.jsx'
import SkillsView from '../SkillsView.jsx'
import SkillsPluginsPage from '../SkillsPluginsPage.jsx'
import IssuesView from '../IssuesView.jsx'
import MachinesView from '../MachinesView.jsx'
import MetricsView from '../MetricsView.jsx'
import HarnessManagerModal, { AppsManager } from '../HarnessManagerModal.jsx'
import { voiceWindow } from '../models/voice.js'
import CloudNotices from '../CloudNotices.jsx'
import SplitArea from '../SplitArea.jsx'
import ContextMenu from '../ContextMenu.jsx'
import { cursorTo, viewOpened } from '../composer-cursor.js'
import { openChatMenu } from '../chat-menu-host.js'
import { aroundMenu } from '../chat-menu.js'
import { textFieldOf, textMenuItems } from '../text-menu.js'
import { keepsNativeTextMenu } from '../touch.js'
import CommandPalette from '../CommandPalette.jsx'
import ShortcutSheet from '../ShortcutSheet.jsx'
import RaceModal from '../RaceModal.jsx'
import AddMachineModal from '../AddMachineModal.jsx'
import MachinePaths from '../MachinePaths.jsx'
import SaveLayoutModal from '../SaveLayoutModal.jsx'
import RestoreLayoutConfirm from '../RestoreLayoutConfirm.jsx'
import { restoreConfirm } from '../layouts.js'
import RenameChatModal from '../RenameChatModal.jsx'
import { overlayCarried, overlayStale } from '../rename-chat.js'
import { canSeedChat, chatSetup } from '../chat-setup.js'
import { pickable } from '../harness-manager.js'
import { carryAppDraft } from '../app-selection.js'
import { composerDrafts } from '../composer-drafts.js'
import { addAttachment } from '../attachments.js'
import { scopedComposerKey } from '../composer-scope.js'
import { chatTitle } from '../shape.js'
import ViewPopup from '../ViewPopup.jsx'
import { POPUP_VIEWS, onPopup, popupFor } from '../popups.js'
import { onAppRequest } from '../app-requests.js'
import { KeyboardProvider, useKeyboard, useShortcut } from '../keyboard.jsx'
import { PluginProvider, usePlugins } from '../plugins-host.jsx'
import PluginView from '../PluginView.jsx'
import { frontProject, isPluginView, settingsKey } from '../plugin-runtime.js'
import { freePanes, raceLayout } from '../race.js'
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
} from '../split.js'
import { onBesideRequest } from '../team-placement.js'
import { closeWorkspacePane, dockPane, layoutFits, paneCompletion, paneForView } from '../workspace-layout.js'
import { paneChatId } from '../pane-header.js'
import { archivedSessions } from '../archive.js'
import { searchSettingRows, searchViewRows, searchWorkspaceRows } from '../app-search.js'
import { useSearchWorkspace } from '../use-search-workspace.js'
import { loadPrefs } from '../settings.js'
import { PhoneLayoutContext, useNarrowWeb } from '../phone-layout.js'
import { replaceViewHash, useBack, usePhoneHistory } from '../use-back.js'
import { usePhoneDrawer } from '../phone/use-phone-drawer.js'
import PhoneHeader, { PhoneHeaderProvider } from '../phone/PhoneHeader.jsx'
import { useConsole } from '../state/console.jsx'
import { WebConsoleProvider } from './console.jsx'
import LoadingStatus from './LoadingStatus.jsx'
import StaleNotice from '../StaleNotice.jsx'
import { BOTS_VIEW, botRoute, botsView, isBotsView, parseBotsView, routeHistory, sessionsById } from '../bot-chats.js'
import { useBotNames } from '../use-bot-desk.js'
import { ChatSkeleton, NewChatSkeleton } from './ConsoleSkeleton.jsx'
import { readStartupDraft } from './startup-draft.js'
import WebLoadingScreen from './WebLoadingScreen.jsx'
import { resolveWebBootState, SLOW_BOOT_MS } from './boot-state.js'
import WorkspacePane from '../WorkspacePane.jsx'
import WebTitleBar from './WebTitleBar.jsx'
import WebMachinesView from './WebMachinesView.jsx'
import { workspaceMachine } from './workspace-route.js'
import DeviceScopePicker from './DeviceScopePicker.jsx'
import { defaultMachine, machinePickerItems } from '../cloud.js'
import { PageMachine, PageMachineContent } from '../PageMachine.jsx'
import WebAccountView from './WebAccountView.jsx'
import TeamsView, { useTeams } from '../TeamsView.jsx'
import { webTeamsRequest } from './teams-api.js'
import { webAskShare } from './shared-chats.js'
import { TeamsContext, useTeamsForChats } from '../use-team.js'
import WebSettingsView from './WebSettingsView.jsx'
import LeadWorkersModal from '../LeadWorkersModal.jsx'
import MoveWatcher from '../MoveWatcher.jsx'
import NotifyWatcher from '../features/notify/NotifyWatcher.jsx'
import ConnectedAppsWatcher from '../features/connected-apps/Watcher.jsx'
import { installVisualViewportKeyboardPin } from './pwa.js'
import 'katex/dist/katex.min.css'
import { FEATURES, FeatureShortcuts, FeatureView, featureById, isFeatureView } from '../features/index.jsx'
import './web-shell.css'

const NO_MACHINES = []
const STATIC_VIEWS = [
  'new',
  'board',
  'bots',
  'skills',
  'issues',
  'plugins',
  'automations',
  'machines',
  'settings',
  'account',
  'metrics',
  'teams',
  // Feature views (src/features/<id>/) whose manifest says `web`.
  ...FEATURES.webIds,
]
const STATIC = new Set(STATIC_VIEWS)
// What a view named `account` shows.
const ACCOUNT_PAGE = { section: 'cloud' }
const PAIRED_STATIC = new Set(['new', 'machines', 'account', 'settings', 'teams', ...FEATURES.pairedIds])
// What the web console opens over the app rather than in a pane. A paired
// console has no popups: Settings becomes its page there.
const WEB_POPUPS = new Set(['settings', 'metrics', ...FEATURES.popupIds.filter((id) => STATIC.has(id))])
const SPLIT_KEY = 'openremote-web-split-layout'

const isChatView = (v) => Boolean(v) && !STATIC.has(v) && !isPluginView(v) && !isBotsView(v)

function FirstMachine({ onSetupLinux }) {
  return (
    <div className="rma-workspace-state rma-first-machine">
      <h2>Connect your first machine</h2>
      <p>RMA needs a computer to run your coding Apps. This browser is where you start chats and follow their progress.</p>
      <MachinePaths onSetupLinux={onSetupLinux} />
    </div>
  )
}

function loadWebLayout(singlePane, storageKey) {
  if (singlePane) return newLayout()
  try {
    return reconcilePanes(
      restoreLayout(JSON.parse(sessionStorage.getItem(storageKey) ?? 'null')),
      STATIC,
    )
  } catch {
    return newLayout()
  }
}

function Shell({
  onSignOut,
  target,
  bootDraftEnabled,
  pairedMachine,
  pinnedMachine = false,
  initialMachineName = null,
  composerScope,
  deviceScope,
  initialView,
  initialTeam,
  onWorkspaceChange,
}) {
  const paired = Boolean(pairedMachine)
  const layoutKey = composerScope ? SPLIT_KEY + ':' + composerScope : SPLIT_KEY
  const newComposerKey = scopedComposerKey('new', composerScope)
  const shellConsole = useConsole()
  const {
    api,
    connection,
    devices,
    devicesAnswered,
    missingSources,
    sessions,
    chats,
    archived,
    automations,
    capabilities,
    capabilitiesFor,
    lastCapabilities,
    projects,
    thisDevice,
    ensureChat,
    watchChats,
    setChatArchived,
    renameChat,
    firstNameFor,
    machineId,
    setMachineId,
    machineLoading,
    machineError,
    retryMachine,
    refreshCloud,
    chatLoads,
    reconnecting,
    refreshChat,
    cloud,
    refreshConnections,
    apiFor,
    sessionsAnswered,
  } = shellConsole
  useBotNames({ sessions, apiFor, thisDevice, ready: !paired && sessionsAnswered })

  usePluginUpdateChecks()
  useWaitingMessages()
  const scopedDevice = workspaceMachine(devices, deviceScope)
  const unavailable = devicesAnswered && deviceScope && !scopedDevice?.online
  const activeMachineName =
    (devices ?? []).find((device) => device.id === machineId)?.name ??
    pairedMachine?.name ??
    initialMachineName ??
    null
  const [everReady, setEverReady] = useState(false)
  const [slowBoot, setSlowBoot] = useState(false)
  const boot = resolveWebBootState({
    phase: 'shell',
    everReady,
    machineName: activeMachineName,
    machineId: paired || pinnedMachine ? machineId : null,
    paired,
    pinnedMachine,
    devicesAnswered,
    capabilities,
    machineLoading,
    machineError,
    connection,
    slow: slowBoot,
  })
  const shellReady = !boot.screen
  const startupDraft = useRef(null)
  const startupChecked = useRef(false)
  useLayoutEffect(() => {
    if (!shellReady || !bootDraftEnabled || startupChecked.current) return
    startupChecked.current = true
    startupDraft.current = readStartupDraft()
    setDraftReady(true)
  }, [shellReady, bootDraftEnabled])
  const [draftReady, setDraftReady] = useState(!bootDraftEnabled)

  useEffect(() => {
    if (boot.ready && !everReady) setEverReady(true)
  }, [boot.ready, everReady])

  useEffect(() => {
    if (everReady || boot.tone !== 'loading') {
      setSlowBoot(false)
      return undefined
    }
    const timer = setTimeout(() => setSlowBoot(true), SLOW_BOOT_MS)
    return () => clearTimeout(timer)
  }, [everReady, boot.tone])

  const requestTeams = useCallback(
    (method, path, body, signal) => webTeamsRequest(target, method, path, body, signal),
    [target?.api, target?.issuer],
  )
  const directory = useTeams(requestTeams, paired ? null : cloud?.account?.id)
  const teamsForChats = useTeamsForChats(directory, paired ? null : cloud?.account?.id, () => go('teams'))
  // The page seals the question and opens the answer.
  const askShared = useCallback(
    (team, row, question, signal) => webAskShare(target, team, row, question, signal),
    [target?.api, target?.issuer],
  )
  const actShared = useCallback(
    (team, row, what) => webAskShare(target, team, row, what, null, { way: 'act' }),
    [target?.api, target?.issuer],
  )
  // A chat carried on from Teams runs on one of the account's computers: the
  // one in use, unless the person picks another.
  const [pickedComputer, setPickedComputer] = useState(null)
  const computers = machinePickerItems(devices, thisDevice, { phone: true })
  const continueComputer = computers.find(({ id }) => id === pickedComputer) ?? computers.find(({ id }) => id === machineId) ?? defaultMachine(computers)
  const continueOn = { id: continueComputer?.id, name: continueComputer?.name, items: computers, choose: setPickedComputer }
  const teamEntry = useRef(initialTeam)
  useEffect(() => {
    if (!teamEntry.current || !directory.teams.some((team) => team.id === teamEntry.current)) return
    directory.selectTeam(teamEntry.current)
    teamEntry.current = null
  }, [directory])
  const renderTeamApps = useCallback(
    ({ appId, nonce }) => <AppsManager embedded web initialHarnessId={appId} selectionNonce={nonce} />,
    [],
  )

  const phone = useNarrowWeb()
  usePhoneHistory(phone)
  const singlePane = phone || paired
  const [sidebarToggle, setSidebarToggle] = useState(null)
  const sidebarOpen = sidebarToggle?.phone === phone ? sidebarToggle.open : !phone
  const setSidebarOpen = useCallback(
    (value) =>
      setSidebarToggle((current) => ({
        phone,
        open: typeof value === 'function' ? value(current?.phone === phone ? current.open : !phone) : value,
      })),
    [phone],
  )
  const [botSidebar, setBotSidebar] = useState(null)

  // The address names what is open in Bots (`#bots/<bot>/<chat>`), so a reload
  // and a link come back to it, and a chat (`#<chat>`). A hash is kept until
  // the list can say whether it is one.
  const [linked, setLinked] = useState(() => (paired ? '' : location.hash.slice(1)))
  const startView = initialView === 'teams' ? 'teams' : isBotsView(linked) ? linked : 'new'
  const [{ history, hIndex: index }, setNav] = useState({ history: [startView], hIndex: 0 })
  const sessionIndex = useMemo(() => sessionsById(sessions), [sessions])
  // A bot's chat is never a page of its own: a step that names one is that
  // chat's place in Bots.
  const view = botRoute(history[index], sessionIndex) ?? history[index]
  useEffect(() => setNav((nav) => routeHistory(nav, sessionIndex)), [sessionIndex, history])
  const [shownBotChat, setShownBotChat] = useState(null)
  const [layout, setLayout] = useState(() => loadWebLayout(singlePane, layoutKey))
  const [layoutControl, setLayoutControl] = useState(null)
  const [draftUsage, setDraftUsage] = useState(null)
  const [workspaceRoom, setWorkspaceRoom] = useState({ width: 0, height: 0 })
  const [workspaceNotice, setWorkspaceNotice] = useState(null)

  const [setupSeed, setSetupSeed] = useState(null)
  const [presetProject, setPresetProject] = useState(null)
  const [addProjectOpen, setAddProjectOpen] = useState(false)
  const [openDevice, setOpenDevice] = useState(null)
  const [accountManager, setAccountManager] = useState(false)

  const [palette, setPalette] = useState(false)
  const [sidebarSearchMode, setSidebarSearchMode] = useState(() => loadPrefs().sidebar_search)
  const [sidebarTools, setSidebarTools] = useState(() => loadPrefs().sidebar_tools)
  const [searchTarget, setSearchTarget] = useState(null)
  const [searchMessage, setSearchMessage] = useState(null)
  const clearSearchMessage = useCallback(() => setSearchMessage(null), [])

  const [popup, setPopup] = useState(null)
  const [settingsTarget, setSettingsTarget] = useState(null)
  const [sheet, setSheet] = useState(false)
  const [racing, setRacing] = useState(false)
  const [addingLinuxMachine, setAddingLinuxMachine] = useState(false)
  const [savingLayout, setSavingLayout] = useState(false)
  const [pendingRestore, setPendingRestore] = useState(null)
  const [renaming, setRenaming] = useState(null)
  const [renamed, setRenamed] = useState({})
  const [paneMenu, setPaneMenu] = useState(null)
  const [textMenu, setTextMenu] = useState(null)

  const chat = isChatView(view) ? chats[view] ?? null : null
  const focused = leafById(layout, layout.focus)
  const focusedChatId = paneChatId(focused?.view, isChatView(view) ? view : null)
  const primaryLeafId = leaves(layout.root).find((leaf) => leaf.view === null)?.id ?? layout.focus

  const workspaceRef = useRef(null)
  workspaceRef.current = { layout, view, chats, sessions }

  const frameRef = useRef(null)
  const drawerSwipe = usePhoneDrawer(frameRef, { enabled: phone, swipe: !popup, open: sidebarOpen, setOpen: setSidebarOpen })
  const closeDrawer = useCallback(() => {
    setSidebarOpen(false)
    frameRef.current?.querySelector('.ph button')?.focus({ preventScroll: true })
  }, [setSidebarOpen])
  useBack(phone && sidebarOpen, closeDrawer)

  useEffect(() => {
    if (!phone || !sidebarOpen) return undefined
    const handle = (event) => {
      if (
        event.key !== 'Escape' ||
        event.defaultPrevented ||
        document.querySelector('[aria-modal="true"], .nc-menu')
      ) {
        return
      }
      event.preventDefault()
      closeDrawer()
    }
    window.addEventListener('keydown', handle)
    return () => window.removeEventListener('keydown', handle)
  }, [phone, sidebarOpen, closeDrawer])

  useEffect(() => installVisualViewportKeyboardPin(), [])

  useEffect(() => {
    if (singlePane && paneCount(layout) > 1) {
      setLayout(newLayout())
      return
    }
    if (!singlePane) {
      try {
        sessionStorage.setItem(layoutKey, JSON.stringify(layout))
      } catch {
        /* storage unavailable */
      }
    }
  }, [layout, singlePane, layoutKey])

  useEffect(() => {
    if (searchTarget && searchTarget.view !== (isBotsView(view) ? BOTS_VIEW : view)) setSearchTarget(null)
  }, [searchTarget, view])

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

  // Watch the primary chat and every open split pane's chat.
  const watchKey = [...(isChatView(view) ? [view] : []), ...(shownBotChat ? [shownBotChat] : []), ...secondaryChatIds(layout, isChatView)].join(',')
  useEffect(() => {
    watchChats(watchKey ? watchKey.split(',') : [])
  }, [watchKey, watchChats])

  // Clear rename overlay once the polled record catches up.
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

  const kb = useKeyboard()
  const searchWorkspace = useSearchWorkspace(Boolean(palette) && !paired, api)

  const closeLayoutControl = useCallback(() => setLayoutControl(null), [])
  const openWorkspaceLayout = useCallback((e) => {
    const footerButton = document.querySelector('.sb-foot [data-picker="workspace-layout"]')
    const button =
      e?.currentTarget ??
      (footerButton?.getClientRects().length
        ? footerButton
        : document.querySelector('.web-titlebar [data-picker="workspace-layout"]'))
    const above = Boolean(button?.closest('.sb-foot'))
    setLayoutControl((current) => (current ? null : { button, above }))
  }, [])
  const canRestoreWorkspace = useCallback(
    (plan) => layoutFits(plan.layout, workspaceRoom.width, workspaceRoom.height),
    [workspaceRoom],
  )

  const showPopup = useCallback(
    (asked, said) => {
      const { name, options } = popupFor(asked, said)
      if (paired) {
        if (name === 'settings') {
          setSettingsTarget(options?.section || options?.key ? { ...options } : null)
          setNav((nav) => ({ ...nav, history: nav.history.map((step, at) => (at === nav.hIndex ? 'settings' : step)) }))
        }
        return
      }
      if (phone && sidebarOpen) closeDrawer()
      if (name === 'settings') setSettingsTarget(options?.section || options?.key ? { ...options } : null)
      if (WEB_POPUPS.has(name)) setPopup(name)
    },
    [paired, phone, sidebarOpen, closeDrawer],
  )
  useEffect(() => onPopup(showPopup), [showPopup])
  const initialManagement = useRef(initialView)
  useEffect(() => {
    if (!shellReady || paired || !initialManagement.current) return
    const entry = initialManagement.current
    initialManagement.current = null
    if (entry !== 'teams') showPopup('settings', { section: entry === 'settings' ? 'workspace-general' : 'workspace-' + entry })
  }, [shellReady, paired, showPopup])

  const go = useCallback(
    (target, { replace = false } = {}) => {
      if (!target) return
      const next = botRoute(target, sessionIndex) ?? target
      if (paired && !PAIRED_STATIC.has(next) && !isChatView(next)) return
      // Going anywhere answers the address the page was opened with: the list
      // that still has to find its chat must not go there afterwards.
      setLinked('')
      if (phone && sidebarOpen) closeDrawer()
      if (next === view) return
      setNav((nav) => replace
        ? { ...nav, history: nav.history.map((step, at) => (at === nav.hIndex ? next : step)) }
        : { history: [...nav.history.slice(0, nav.hIndex + 1), next], hIndex: nav.hIndex + 1 })
    },
    [paired, phone, sidebarOpen, closeDrawer, view, sessionIndex],
  )
  useEffect(() => {
    // Not before the address the page was opened with is answered.
    if (paired || linked) return
    if (isBotsView(view) || isChatView(view)) replaceViewHash(`#${view}`)
    else if (isBotsView(location.hash.slice(1)) || isChatView(location.hash.slice(1))) replaceViewHash(location.pathname + location.search)
  }, [view, linked, paired])
  const openingChat = isChatView(view) ? view : parseBotsView(view)?.chat ?? null
  useEffect(
    () => viewOpened(openingChat, openingChat && scopedComposerKey(openingChat, isBotsView(view) ? null : composerScope)),
    [openingChat, view, composerScope],
  )

  // Bots, at one bot or one of its chats, in the primary pane.
  const openBots = useCallback((target, message = null) => {
    const chatId = parseBotsView(target)?.chat
    const session = chatId ? sessionIndex.get(chatId) : null
    if (session) {
      ensureChat(session)
      if (session.executor) setMachineId(session.executor)
    }
    setSearchMessage(message ? { chat: chatId, message } : null)
    setLayout((l) => focusLeaf(l, leaves(l.root).find((p) => p.view === null).id))
    go(target)
  }, [sessionIndex, ensureChat, setMachineId, go])
  const openBotChat = (bot, chatId = null, message = null) => openBots(botsView(bot, chatId), message)
  const leaveBots = () => {
    let at = index
    while (at > 0 && isBotsView(botRoute(history[at], sessionIndex) ?? history[at])) at -= 1
    if (isBotsView(botRoute(history[at], sessionIndex) ?? history[at])) go('new')
    else setNav((nav) => ({ ...nav, hIndex: at }))
  }

  const openSession = useCallback(
    // `opened` is a chat just made here, before any list carries it (a fork).
    (id, opened = null) => {
      setSetupSeed(null)
      setPresetProject(null)
      const address = botRoute(id, sessionIndex)
      if (address) return openBots(address)
      const session = sessions.find((row) => row.id === id) ?? opened
      if (deviceScope && !session && chats[id]?.executor !== deviceScope) return
      if (session) {
        ensureChat(session)
        if (session.executor && !paired) {
          setMachineId(session.executor)
        }
      }
      go(id)
    },
    [sessions, chats, deviceScope, ensureChat, paired, setMachineId, go, sessionIndex, openBots],
  )
  useEffect(() => {
    if (!linked || !shellReady) return
    if (WEB_POPUPS.has(linked) || linked === 'account') {
      setLinked('')
      replaceViewHash(location.pathname + location.search)
      showPopup(linked)
      return
    }
    if (!sessionsAnswered) return
    if (sessionIndex.has(linked)) openSession(linked)
    setLinked('')
  }, [linked, shellReady, sessionsAnswered, sessionIndex, openSession, showPopup])

  const focusPrimary = () =>
    setLayout((l) => focusLeaf(l, leaves(l.root).find((p) => p.view === null).id))

  const openInFocus = (id, opened = null) => {
    const address = isBotsView(id) ? id : botRoute(id, sessionIndex)
    if (address) return openBots(address)
    if (deviceScope && isChatView(id) && !sessions.some((row) => row.id === id) && (opened ?? chats[id])?.executor !== deviceScope) return
    if (isChatView(id)) cursorTo(id)
    const holder = isChatView(id) ? paneForView(layout, view, id) : null
    if (holder) {
      setLayout((l) => focusLeaf(l, holder.id))
      if (phone && sidebarOpen) closeDrawer()
      return
    }
    if (id === 'new') setSetupSeed(null)
    if (!singlePane && focused?.view !== null && (id === 'new' || isChatView(id) || isPluginView(id))) {
      const session = (sessions ?? []).find((s) => s.id === id) ?? opened
      if (session) ensureChat(session)
      setLayout((l) => setLeafView(l, focused.id, id))
      return
    }
    if (!singlePane) focusPrimary()
    if (STATIC.has(id) || isPluginView(id)) go(id)
    else openSession(id, opened)
  }

  const goView = (id) => {
    if (!paired && (WEB_POPUPS.has(id) || id === 'account')) {
      showPopup(id)
      return
    }
    if (id === 'machines' && !paired) {
      showPopup('settings', { section: 'workspace-devices' })
      return
    }
    if (id === 'new') {
      setSetupSeed(null)
      setPresetProject(null)
    }
    openInFocus(id)
  }

  const select = (next) => {
    if (next === 'machines' && !paired) {
      showPopup('settings', { section: 'workspace-devices' })
      return
    }
    if (!paired && (POPUP_VIEWS.includes(next) || next === 'account')) {
      if (WEB_POPUPS.has(next) || next === 'account') showPopup(next)
      return
    }
    if (next === 'new') {
      setSetupSeed(null)
      setPresetProject(null)
    }
    openInFocus(next)
  }

  const back = () => {
    setNav((nav) => ({ ...nav, hIndex: Math.max(0, nav.hIndex - 1) }))
  }
  const forward = () => {
    setNav((nav) => ({ ...nav, hIndex: Math.min(nav.history.length - 1, nav.hIndex + 1) }))
  }

  const openProject = (id, targetId = null) => {
    setSetupSeed(null)
    setPresetProject({
      id,
      target: targetId ?? machineId,
      nonce: Date.now(),
      leafId: primaryLeafId,
    })
    if (!singlePane) focusPrimary()
    go('new')
  }

  const newChatOn = (id) => {
    setPopup(null)
    setPresetProject(null)
    setSetupSeed(null)
    if (id) setMachineId(id)
    go('new')
  }
  // The same from a computer's heading in the sidebar: the page stays on the
  // computer it is looking at.
  const newChatOnMachine = (id, { addProject = false } = {}) => {
    if (addProject) setAddProjectOpen({ target: id })
    openSeed({ target: id })
  }
  const openMachine = (id) => {
    setOpenDevice({ id, nonce: Date.now() })
    goView('machines')
  }
  const chooseMachine = (id) => {
    if (!paired) { onWorkspaceChange(id); return }
    setPresetProject(null)
    setSetupSeed(null)
    setMachineId(id)
    if (view === 'machines') go('new')
  }

  const addProject = () => {
    if (paired) return
    setAddProjectOpen(true)
    if (!singlePane) focusPrimary()
    go('new')
  }

  const paneScopeOf = (leaf) => {
    const primary = leaf.view === null
    const own = Object.hasOwn(leaf, 'scope') ? leaf.scope : primary ? null : leaf.id
    return own ? (composerScope ? `${composerScope}:${own}` : own) : composerScope
  }

  const openRename = (id = focusedChatId) => {
    if (!id || paired) return
    const record = chats[id]
    const session = (sessions ?? []).find((s) => s.id === id)
    setRenaming({
      id,
      title: chatTitle({ title: record?.title ?? session?.title }),
      synced: Boolean(record?.executor ?? session?.executor),
      original: null,
    })
    firstNameFor?.(id).then((original) => {
      if (original) setRenaming((current) => (current?.id === id ? { ...current, original } : current))
    })
  }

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

  const fitsWorkspace = (candidate) => {
    const box = document.querySelector('.split-area')?.getBoundingClientRect()
    return Boolean(box && layoutFits(candidate, box.width, box.height))
  }
  const panesCanSplit = !singlePane && paneCount(layout) < MAX_PANES
  const canSplitChat = (id, dir, before) =>
    !singlePane &&
    !botRoute(id, sessionIndex) &&
    (Boolean(paneForView(layout, view, id)) ||
      (fitsWorkspace(splitLeaf(layout, layout.focus, dir, id, before)) && paneCount(layout) < MAX_PANES))
  const splitWorkspace = (id, dir, before = false) =>
    setLayout((current) => {
      if (singlePane) return current
      const candidate = splitLeaf(current, id, dir, 'new', before)
      return fitsWorkspace(candidate) ? candidate : current
    })
  const openBeside = (id, dir = 'row', before = false) => {
    if (singlePane || botRoute(id, sessionIndex)) {
      openInFocus(id)
      return
    }
    const holder = isChatView(id) || isPluginView(id) ? paneForView(layout, view, id) : null
    if (holder) {
      setLayout((l) => focusLeaf(l, holder.id))
      return
    }
    const session = (sessions ?? []).find((s) => s.id === id)
    if (session) ensureChat(session)
    const next = splitLeaf(layout, layout.focus, dir, id, before)
    if (next !== layout && fitsWorkspace(next)) setLayout(next)
  }

  const startRace = (ids) => {
    const { primary, layout: next } = raceLayout(layout, ids)
    if (primary) openSession(primary)
    if (next !== layout && !singlePane) setLayout(next)
  }

  const dropInPane = (leafId, id, place) => {
    const leaf = leafById(layout, leafId)
    if (!leaf) return
    if (botRoute(id, sessionIndex)) return openInFocus(id)
    const session = (sessions ?? []).find((s) => s.id === id)
    if (session) ensureChat(session)
    const source = paneForView(layout, view, id)
    const bounds = document.querySelector('.split-area')?.getBoundingClientRect()
    if (source) {
      if (place.zone === 'center' || source.id === leafId) setLayout((l) => focusLeaf(l, source.id))
      else {
        const candidate = dockPane(layout, source.id, leafId, place.zone)
        if (bounds && layoutFits(candidate, bounds.width, bounds.height)) setLayout(candidate)
      }
      return
    }
    if (place.zone === 'center' || !panesCanSplit) {
      if (leaf.view === null) {
        setLayout((l) => focusLeaf(l, leaf.id))
        openSession(id)
      } else {
        setLayout((l) => focusLeaf(setLeafView(l, leaf.id, id), leaf.id))
      }
      return
    }
    const candidate = splitLeaf(layout, leafId, place.dir, id, place.before)
    if (bounds && layoutFits(candidate, bounds.width, bounds.height)) setLayout(candidate)
  }

  const besideRequest = useRef(null)
  besideRequest.current = ({ from, chat: targetChat, decision }) => {
    const session = (sessions ?? []).find((s) => s.id === targetChat)
    if (!session) return
    const address = botRoute(targetChat, sessionIndex)
    if (address) return openBots(address, decision)
    ensureChat(session)
    if (decision) setSearchMessage({ chat: targetChat, message: decision })
    const holder = leaves(layout.root).find((l) => (l.view ?? view) === targetChat)
    if (holder) {
      setLayout((l) => focusLeaf(l, holder.id))
      return
    }
    if (singlePane) {
      openInFocus(targetChat)
      return
    }
    const origin = leaves(layout.root).find((l) => (l.view ?? view) === from) ?? focused
    const next = splitLeaf(layout, origin.id, 'row', targetChat)
    if (next === layout || !fitsWorkspace(next)) openInFocus(targetChat)
    else setLayout(next)
  }
  // A pane that ends up holding a bot's chat gives it to Bots.
  useEffect(() => {
    const strays = leaves(layout.root).filter((leaf) => leaf.view && botRoute(leaf.view, sessionIndex))
    if (!strays.length) return
    setLayout((l) => strays.reduce((next, leaf) => setLeafView(next, leaf.id, 'new'), l))
    const front = strays.find((leaf) => leaf.id === layout.focus)
    if (front) openInFocus(front.view)
  })
  useEffect(() => onBesideRequest((request) => besideRequest.current?.(request)), [])

  const closePane = (id) => {
    const next = closeWorkspacePane(layout, id, view)
    if (next.layout === layout) return
    setLayout(next.layout)
    if (next.primaryView !== view) go(next.primaryView)
  }

  // An archived or deleted chat leaves every pane that shows it.
  const leaveChat = (id) => {
    for (const leaf of leaves(layout.root)) {
      if ((leaf.view ?? view) !== id) continue
      if (leaf.view === null) go('new')
      else setLayout((l) => setLeafView(l, leaf.id, 'new'))
    }
  }

  // A lead with workers asks first, and "never mind" leaves it where it is.
  const archiveChat = (id) => {
    Promise.resolve(setChatArchived(id, true)).then((done) => {
      if (done !== false) leaveChat(id)
    })
  }

  const onMainContextMenu = (e) => {
    if (singlePane) return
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

  // What the pane itself offers, before and after the menu of what it shows.
  const paneRows = (leafId) => {
    if (!leafById(layout, leafId)) return { before: [], after: [] }
    const full = paneCount(layout) >= MAX_PANES
    const split = (dir, before) => () => splitWorkspace(leafId, dir, before)
    const blocked = (dir, before) => full || !fitsWorkspace(splitLeaf(layout, leafId, dir, 'new', before))
    const before = [
      ...(full ? [{ header: `${MAX_PANES} panes is the most` }] : []),
      { label: 'Split right', inline: true, icon: <ArrowRight size={14} />, hint: kb?.label('split-right'), disabled: blocked('row', false), onSelect: split('row', false) },
      { label: 'Split down', inline: true, icon: <ArrowDown size={14} />, hint: kb?.label('split-down'), disabled: blocked('col', false), onSelect: split('col', false) },
      { label: 'Split left', inline: true, icon: <ArrowLeft size={14} />, disabled: blocked('row', true), onSelect: split('row', true) },
      { label: 'Split up', inline: true, icon: <ArrowUp size={14} />, disabled: blocked('col', true), onSelect: split('col', true) },
    ]
    const after = paneCount(layout) > 1
      ? [{ label: 'Close pane', icon: <X size={14} />, hint: kb?.label('close-pane'), onSelect: () => closePane(leafId) }]
      : []
    return { before, after }
  }
  const paneMenuItems = (leafId) => {
    const { before, after } = paneRows(leafId)
    return aroundMenu(before, [], after)
  }

  const startBoardTask = (card) => {
    const primaryLeaf = leaves(layout.root).find((p) => p.view === null)
    const leafId = primaryLeaf?.id ?? layout.focus
    const scope = primaryLeaf ? paneScopeOf(primaryLeaf) : composerScope
    const seed = boardStartSeed(card, {
      harnesses: (capabilities?.harnesses ?? []).filter(pickable),
      projects: projects ?? [],
    })
    if (seed.prompt) {
      const destination = scopedComposerKey('new', scope)
      boardDrafts.start(destination, card.id, seed.prompt)
    }
    setPresetProject(null)
    setSetupSeed(
      seed.harness || seed.projectId || seed.workspace
        ? {
            nonce: Date.now(),
            leafId,
            target: machineId,
            ...(seed.harness ? { harness: seed.harness } : {}),
            ...(seed.projectId ? { projectId: seed.projectId } : {}),
            ...(seed.workspace ? { workspace: seed.workspace } : {}),
          }
        : null,
    )
    if (!singlePane) focusPrimary()
    go('new')
  }

  const launchPromptInNewChat = (prompt, { harnessId = null, model = null, project = null, place = null } = {}) => {
    const primaryLeaf = leaves(layout.root).find((p) => p.view === null)
    const leafId = primaryLeaf?.id ?? layout.focus
    const scope = primaryLeaf ? paneScopeOf(primaryLeaf) : composerScope
    if (prompt) {
      const destination = scopedComposerKey('new', scope)
      composerDrafts.write(destination, carryAppDraft(composerDrafts.read(destination), prompt))
    }
    const allowedApp = harnessId
      ? (capabilities?.harnesses ?? []).filter(pickable).find((h) => h.id === harnessId)?.id ?? null
      : null
    setPresetProject(project ? { id: project.id, target: project.machine, nonce: Date.now(), leafId } : null)
    setSetupSeed(
      place ? {
        nonce: Date.now(), leafId, target: place.machine ?? machineId, workspace: place.workspace, ...(place.projectId ? { projectId: place.projectId } : {}),
      } : allowedApp
        ? {
            nonce: Date.now(),
            leafId,
            target: machineId,
            ...(allowedApp ? { harness: allowedApp } : {}),
            ...(model ? { model } : {}),
          }
        : null,
    )
    if (!singlePane) focusPrimary()
    go('new')
  }

  const newChatWithSetup = (chatId) => {
    const record = chats?.[chatId] ?? (sessions ?? []).find((s) => s.id === chatId) ?? null
    const open = (caps) => {
      const setup = chatSetup(record, {
        harnesses: (caps?.harnesses ?? []).filter(pickable),
        projects: projects ?? [],
        thisDevice: machineId ?? thisDevice,
      })
      // A machine that did not answer still opens, where the page says so.
      if (canSeedChat(setup) || !caps) openSeed(setup)
    }
    // The Apps are the chat's own machine's.
    const machine = record?.executor && record.executor !== machineId ? record.executor : null
    const known = machine ? lastCapabilities(machine) : capabilities
    if (known || !machine) open(known)
    else void capabilitiesFor(machine).then(open)
  }
  // A New chat that opens with what `setup` names, on this machine unless it names another.
  const openSeed = (setup) => {
    setPresetProject(null)
    setSetupSeed({ nonce: Date.now(), target: machineId, ...setup, leafId: primaryLeafId })
    if (!singlePane) focusPrimary()
    go('new')
  }

  const appRequestRef = useRef(null)
  appRequestRef.current = (kind, payload) => {
    if (kind === 'view' && payload.id) goView(payload.id)
    else if (kind === 'files' || kind === 'terminal') {
      if (payload.machine && payload.machine !== machineId) setMachineId(payload.machine)
      goView(kind)
    } else if (kind === 'machine') openMachine(payload.id ?? machineId)
    else if (kind === 'leave-chat' && payload.chatId) leaveChat(payload.chatId)
    else if (kind === 'new-chat' && payload.chatId) newChatWithSetup(payload.chatId)
    else if (kind === 'open-chat' && payload.chatId) {
      if (payload.session) ensureChat(payload.session)
      if (payload.draft || payload.attachments?.length) {
        const targetLeaf = focused?.view !== null ? focused : leaves(layout.root).find((p) => p.view === null)
        const scope = targetLeaf ? paneScopeOf(targetLeaf) : composerScope
        const destination = scopedComposerKey(payload.chatId, scope)
        composerDrafts.write(destination, carryAppDraft(composerDrafts.read(destination), payload.draft))
        for (const item of payload.attachments ?? []) addAttachment(item, destination)
      }
      openInFocus(payload.chatId, payload.session ?? null)
    }
  }
  useEffect(() => onAppRequest((kind, payload) => appRequestRef.current?.(kind, payload)), [])

  const pluginHost = usePlugins()
  const setPluginNavigation = pluginHost?.setNavigation
  const pluginViewInfo = pluginHost?.viewInfo
  const activePane = focused?.view ?? view
  const sidebarActive = popup ?? (activePane === 'new' ? null : isBotsView(activePane) ? BOTS_VIEW : activePane)
  useEffect(() => {
    setPluginNavigation?.({
      openView: (key) => openInFocus(key),
      frontProject: () => frontProject(sidebarActive, { sessions, projects, viewInfo: pluginViewInfo }),
      // A plugin that ships with RMA names its own page (`section`).
      openSettings: (pluginId, section = null) => {
        showPopup('settings', section ? { section } : { section: 'plugins', key: settingsKey(pluginId) })
      },
      openModels: paired ? null : (need) => setAccountManager(need),
    })
  })

  const restoreNow = (plan) => {
    if (!fitsWorkspace(plan.layout)) {
      setWorkspaceNotice('This layout needs more room. Enlarge the workspace first.')
      return
    }
    setLayout(plan.layout)
    if (!plan.primaryRole) return
    if (plan.primaryRole === 'new') go('new')
    else if (isChatView(plan.primaryRole)) openSession(plan.primaryRole)
    else goView(plan.primaryRole)
  }
  const applySavedLayout = (plan) => {
    if (!plan?.ok) return
    if (!fitsWorkspace(plan.layout)) {
      setWorkspaceNotice('This layout needs more room. Enlarge the workspace first.')
      return
    }
    const ask = restoreConfirm(plan, layout)
    if (ask) return setPendingRestore({ plan, ask })
    restoreNow(plan)
  }

  const openSearch = (_catalog, fromRail = false) => setPalette({ fromRail })
  const full = !paired && shellReady
  useShortcut('palette', openSearch, shellReady)
  useShortcut('new-chat', () => openInFocus('new'), full)
  useShortcut(
    'new-chat-in-project',
    () => {
      const record = focusedChatId ? (chats?.[focusedChatId] ?? (sessions ?? []).find((s) => s.id === focusedChatId)) : null
      const setup = record ? chatSetup(record, { projects: projects ?? [], thisDevice: machineId ?? thisDevice }) : null
      if (setup?.projectId) openProject(setup.projectId, record?.executor ?? machineId)
      else if (setup?.workspace) openSeed(setup)
      else openInFocus('new')
    },
    full,
  )
  useShortcut('cheat-sheet', () => setSheet(true), full)
  useShortcut('view-settings', () => goView('settings'), full)
  useShortcut('view-automations', () => goView('automations'), full)
  useShortcut('view-plugins', () => goView('plugins'), full)
  useShortcut('view-machines', () => goView('machines'), full)
  useShortcut('view-account', () => goView('account'), full)
  useShortcut('view-metrics', () => goView('metrics'), full)
  useShortcut('toggle-sidebar', () => setSidebarOpen((v) => !v), full)
  useShortcut(
    'archive',
    () => {
      const v = focused?.view ?? view
      if (!focused || !isChatView(v) || !chats[v]) return false
      archiveChat(v)
    },
    full,
  )
  useShortcut('split-right', () => splitWorkspace(layout.focus, 'row'), shellReady && !singlePane)
  useShortcut('split-down', () => splitWorkspace(layout.focus, 'col'), shellReady && !singlePane)
  const focusPane = (paneIndex) => {
    const pane = leaves(layout.root)[paneIndex]
    if (!pane) return
    setLayout((l) => focusLeaf(l, pane.id))
    requestAnimationFrame(() => {
      const element = document.querySelector(`[data-leaf-id="${pane.id}"]`)
      const field = element?.querySelector('textarea:not(:disabled)') ?? element?.querySelector('.split-label')
      field?.focus({ preventScroll: true })
    })
  }
  useShortcut('focus-pane-1', () => focusPane(0), shellReady && !singlePane)
  useShortcut('focus-pane-2', () => focusPane(1), shellReady && !singlePane)
  useShortcut('focus-pane-3', () => focusPane(2), shellReady && !singlePane)
  useShortcut('focus-pane-4', () => focusPane(3), shellReady && !singlePane)
  useShortcut(
    'close-pane',
    () => {
      if (!focused || paneCount(layout) < 2) return false
      closePane(focused.id)
    },
    shellReady && !singlePane,
  )

  const renamedTitles = Object.fromEntries(
    Object.entries(renamed).map(([id, entry]) => [id, entry?.name ?? entry]),
  )

  const openPaneResult = (leafId, id) => {
    const current = workspaceRef.current
    const result = paneCompletion(current.layout, leafId, id)
    if (result.target === 'closed') return
    if (result.target === 'primary') openSession(id)
    else setLayout((l) => paneCompletion(l, leafId, id).layout)
  }


  const pluginViews = pluginHost?.views
  const paneLabel = (leaf) => {
    const v = leaf.view ?? view
    if (v === 'new') return 'New chat'
    if (isBotsView(v)) return 'Bots'
    if (STATIC.has(v)) return featureById(v)?.label ?? v[0].toUpperCase() + v.slice(1)
    if (isPluginView(v)) return pluginViews?.find((p) => p.key === v)?.title ?? 'Plugin'
    return chats[v]?.title ?? 'Chat'
  }

  // A feature view gets the same few handles the built-in views are handed.
  const featureContent = (id, inPopup = false) => (
    <FeatureView id={id} web paired={paired} popup={inPopup}
      searchTarget={searchTarget?.view === id ? searchTarget : null}
      onOpenView={goView} onOpenChat={openInFocus} onStartChat={launchPromptInNewChat}
      onClose={inPopup ? () => setPopup(null) : null} />
  )

  // The pages about one machine follow the computer this page is connected to,
  // and choosing another there connects to it, as in Bots.
  const aboutMachine = (page) => (
    <PageMachine machines={paired || deviceScope ? NO_MACHINES : computers} machine={machineId} onMachine={setMachineId} scoped={false}>
      {page}
    </PageMachine>
  )

  const primaryStaticView = () => {
    if (view === 'skills' || view === 'plugins') {
      return aboutMachine(
        <SkillsPluginsPage view={view} onSelect={goView}>
          <PageMachineContent>
            {view === 'plugins' ? <PluginsView key={machineId} /> :
              <SkillsView key={machineId} searchTarget={searchTarget?.view === 'skills' ? searchTarget : null} />}
          </PageMachineContent>
        </SkillsPluginsPage>,
      )
    }
    if (view === 'automations') {
      return aboutMachine(
        <PageMachineContent frame="automations">
          <AutomationsView
            key={machineId}
            onOpenChat={openInFocus}
            searchTarget={searchTarget?.view === 'automations' ? searchTarget : null}
          />
        </PageMachineContent>,
      )
    }
    if (view === 'board') {
      return (
        <BoardView
          mode="cloud"
          searchTarget={searchTarget?.view === 'board' ? searchTarget : null}
          onOpenChat={openInFocus}
          onStartTask={startBoardTask}
          renamedTitles={renamedTitles}
        />
      )
    }
    if (isBotsView(view)) {
      const machines = deviceScope ? [] : (devices ?? []).filter((device) => device.kind === 'machine')
        .map(({ id, name, online }) => ({ id, name, online: Boolean(online) }))
      return (
        <BotsView
          key={machineId ?? 'none'}
          view={view}
          sidebarTarget={phone ? null : botSidebar}
          onNavigate={go}
          onLeave={leaveBots}
          onBackInBots={() => (index > 0 && history[index - 1] === BOTS_VIEW ? back() : go(BOTS_VIEW, { replace: true }))}
          machine={machineId}
          machines={machines}
          onMachine={(id) => { setMachineId(id); go(BOTS_VIEW, { replace: true }) }}
          shell={{ value: null, synced: true }}
          searchTarget={searchTarget?.view === BOTS_VIEW ? searchTarget : null}
          onShown={setShownBotChat}
          onOpenView={goView}
          chatReady={(id) => chatLoads[id] === 'ready'}
          chatProps={(record) => ({
            web: true,
            focused: focused?.view === null,
            onOpenPlugins: () => goView('plugins'),
            searchMessage: searchMessage?.chat === record.id ? searchMessage : null,
            onSearchMessageRevealed: clearSearchMessage,
          })}
        />
      )
    }
    if (view === 'issues') {
      return (
        <IssuesView
          key={machineId}
          machine={machineId}
          onStartChat={launchPromptInNewChat}
          onAddProject={addProject}
        />
      )
    }
    if (view === 'machines') {
      return paired ? (
        <WebMachinesView onPick={chooseMachine} />
      ) : (
        <MachinesView
          openDevice={openDevice}
          web
          activeMachineId={machineId}
          onPickMachine={chooseMachine}
          onOpenChat={openSession}
          onNewChat={newChatOn}
        />
      )
    }
    if (view === 'account') {
      return paired ? (
        <WebAccountView onSignOut={onSignOut} onOpenTeams={() => go('teams')} pairedMachine={pairedMachine} />
      ) : (
        // Account is a page of Settings; an old link or a saved layout may name it.
        <WebSettingsView
          target={ACCOUNT_PAGE}
          gateway={target}
          onOpenTeams={() => go('teams')}
          onPickMachine={chooseMachine}
          activeMachineId={deviceScope}
          openDevice={openDevice}
          onOpenChat={openInFocus}
          onAddProject={addProject}
          onBrowsePlugins={() => go('plugins')}
          onSidebarSearchChange={setSidebarSearchMode}
          onSidebarToolsChange={setSidebarTools}
        />
      )
    }
    if (view === 'metrics') return <MetricsView web />
    if (view === 'teams') {
      return (
        <TeamsView
          key={cloud?.account?.id}
          directory={directory}
          email={cloud?.account?.email}
          signedIn
          onAccount={() => goView('account')}
          harnesses={paired ? null : (capabilities?.harnesses ?? null)}
          renderApps={paired ? undefined : renderTeamApps}
          askShared={askShared}
          actShared={actShared}
          onOpenChat={openInFocus}
          synced
          computer={continueOn}
        />
      )
    }
    if (view === 'settings') {
      return (
        <WebSettingsView
          paired={paired}
          onOpenChat={openInFocus}
          onAddProject={addProject}
          onBrowsePlugins={() => go('plugins')}
          onSidebarSearchChange={setSidebarSearchMode}
          onSidebarToolsChange={setSidebarTools}
          target={settingsTarget}
        />
      )
    }
    if (view === 'files' || view === 'terminal') return aboutMachine(featureContent(view))
    if (isFeatureView(view)) return featureContent(view)
    return null
  }

  const paneContent = (leaf) => {
    const primary = leaf.view === null
    const paneView = leaf.view ?? view
    const scope = paneScopeOf(leaf)
    if (unavailable && paneView !== 'teams' && paneView !== 'account' && paneView !== 'settings') {
      return <div className="rma-workspace-state">
        <h2>{scopedDevice ? 'This device is offline' : 'Device not available'}</h2>
        <p>{scopedDevice ? 'Turn on the computer and open RMA there to reconnect.' : 'This device is not linked to your account.'}</p>
        <div><button type="button" onClick={retryBoot}>Try again</button><button type="button" onClick={() => onWorkspaceChange(null)}>All chats</button></div>
      </div>
    }
    if (isPluginView(paneView)) return <PluginView viewKey={paneView} />
    if (primary && (STATIC.has(paneView) || isBotsView(paneView)) && paneView !== 'new') return primaryStaticView()
    if (botRoute(paneView, sessionIndex)) return null
    if (paneView === 'new') {
      if (primary && (machineLoading || !draftReady)) {
        return (
          <NewChatSkeleton phone={phone}>
            {activeMachineName ? (
              <>Loading Apps for <span className="pv">{activeMachineName}</span>...</>
            ) : (
              "Loading your computer's Apps..."
            )}
          </NewChatSkeleton>
        )
      }
      if (primary && !machineLoading && machineError) {
        return (
          <div className="web-loading-error" role="alert">
            <p>{machineError}</p>
            <div className="web-loading-error-actions">
              <button type="button" onClick={retryMachine}>Try again</button>
              {!paired && (
                <button
                  type="button"
                  onClick={() => deviceScope ? onWorkspaceChange(null) : showPopup('settings', { section: 'workspace-devices' })}
                >
                  {deviceScope ? 'All chats' : 'Manage devices'}
                </button>
              )}
            </div>
          </div>
        )
      }
      if (!paired && devicesAnswered && !(devices ?? []).some((device) => device.kind === 'machine')) {
        return <FirstMachine onSetupLinux={() => setAddingLinuxMachine(true)} />
      }
      return (
        <NewChat
          onUsageAccount={setDraftUsage}
          mode="cloud"
          web
          paired={paired}
          bootDraft={primary ? startupDraft.current : null}
          machinesOnly
          composerScope={scope}
          compact={paneCount(layout) > 1}
          focused={leaf.id === layout.focus}
          defaultTarget={machineId}
          lockedTarget={deviceScope}
          addProjectOpen={primary ? addProjectOpen : false}
          onAddProjectDone={primary ? () => setAddProjectOpen(false) : undefined}
          presetProject={!presetProject?.leafId || presetProject.leafId === leaf.id ? presetProject : undefined}
          setupSeed={!setupSeed?.leafId || setupSeed.leafId === leaf.id ? setupSeed : undefined}
          onOpen={(id) => {
            if (isChatView(id)) boardDrafts.opened(scopedComposerKey('new', scope), id)
            if (singlePane) openSession(id)
            else openPaneResult(leaf.id, id)
          }}
          onOpenPlugins={paired ? null : () => goView('plugins')}
        />
      )
    }
    const paneChat = chats[paneView]
    return paneChat && chatLoads[paneView] === 'ready' ? (<>
      <StaleNotice stale={Boolean(reconnecting?.[paneChat.id])} onRetry={() => refreshChat(paneChat.id)} />
      <ChatView
        key={paneChat.id}
        chat={paneChat}
        web
        paired={paired}
        focused={leaf.id === layout.focus}
        composerScope={scope}
        onRename={paired ? null : () => openRename(paneChat.id)}
        onRetitle={paired ? null : (next) => renameTo(paneChat.id, next)}
        onBack={() => (primary ? go('new') : setLayout((l) => setLeafView(l, leaf.id, 'new')))}
        searchMessage={searchMessage?.chat === paneChat.id ? searchMessage : null}
        onSearchMessageRevealed={clearSearchMessage}
      />
    </>) : chatLoads[paneView] === 'error' ? (
      <LoadingStatus pane>The chat could not be reached. Retrying...</LoadingStatus>
    ) : <ChatSkeleton />
  }

  const renderPane = (leaf) => (
    <WorkspacePane
      key={leaf.view ?? (isBotsView(view) ? BOTS_VIEW : view)}
      onNewChat={() => {
        if (leaf.view === null) {
          go('new')
          return
        }
        setLayout((l) => focusLeaf(setLeafView(l, leaf.id, 'new'), leaf.id))
      }}
    >
      {paneContent(leaf)}
    </WorkspacePane>
  )

  const sidebar = (phone || sidebarOpen) && (
    <ComponentBoundary label="Sidebar">
      <Sidebar
        open={sidebarOpen}
        botSlot={isBotsView(view) && !phone ? setBotSidebar : null}
        active={sidebarActive}
        mode="cloud"
        web
        paired={paired}
        teamOffers={directory.offers}
        teamNews={directory.news.length > 0}
        // Cloud is the web console's only connection, so its switch is Cloud
        // or Teams: Teams opens the Teams page, Cloud leaves it.
        onMode={(next) => {
          if (next === 'teams') select('teams')
          else if (sidebarActive === 'teams') select('new')
        }}
        onOpenBotChat={openBotChat}
        onSelect={select}
        machineShortcut={paired ? null : <DeviceScopePicker scope={deviceScope} onSelect={onWorkspaceChange}
          missingSources={missingSources} onManage={() => showPopup('settings', { section: 'workspace-devices' })} />}
        onSplit={singlePane ? null : openBeside}
        canSplitChat={singlePane ? null : canSplitChat}
        onAddProject={paired ? null : addProject}
        onNewChatIn={openProject}
        onNewChatOn={paired ? null : newChatOnMachine}
        onOpenMachine={paired ? null : openMachine}
        onReveal={() => setSidebarOpen(true)}
        searchMode={sidebarSearchMode}
        tools={sidebarTools}
        onToolsChange={setSidebarTools}
        onOpenSearch={openSearch}
        onBrowser={null}
        draftUsage={draftUsage}
        onRenameChat={paired ? null : openRename}
        renamedTitles={renamedTitles}
      />
    </ComponentBoundary>
  )

  const retryBoot = async () => {
    setSlowBoot(false)
    retryMachine()
    await Promise.resolve(refreshCloud?.()).catch(() => {})
  }

  if (boot.screen) {
    return (
      <PhoneLayoutContext.Provider value={phone}>
        <WebLoadingScreen
          state={boot}
          paired={paired}
          onRetry={retryBoot}
          onOpenDevices={deviceScope ? () => onWorkspaceChange(null) : null}
          onContinue={boot.canContinue ? () => setEverReady(true) : null}
          onSignOut={onSignOut}
        />
      </PhoneLayoutContext.Provider>
    )
  }

  const recentChatIds = [...new Set(history.slice().reverse().filter(isChatView))]

  return (
    <PhoneLayoutContext.Provider value={phone}><TeamsContext.Provider value={teamsForChats}><PhoneHeaderProvider>
      <div className="web-shell web-shell--ready">
        <div
          ref={frameRef}
          className={`app-frame${phone ? ' is-mobile' : ''}`}
          {...drawerSwipe}
        >
          {phone && sidebar}
          <div className="app-sheet">
            {phone && (
              <button
                className="sb-backdrop web-drawer-close"
                type="button"
                aria-label="Close chat sidebar"
                inert={!sidebarOpen}
                onClick={closeDrawer}
              />
            )}
            {phone && !isBotsView(view) && (
              <PhoneHeader
                title={paneLabel({ view: null })}
                menuOpen={sidebarOpen}
                onMenu={() => setSidebarOpen((current) => !current)}
                onNewChat={isChatView(view) ? () => select('new') : undefined}
                chatsInView={popup ? '' : watchKey}
              />
            )}
            {!phone && <WebTitleBar
              sidebarOpen={sidebarOpen}
              onToggleSidebar={() => setSidebarOpen((current) => !current)}
              onBack={back}
              onForward={forward}
              canBack={index > 0}
              canForward={index < history.length - 1}
              onSplit={!singlePane ? openWorkspaceLayout : null}
              workspaceLayoutOpen={Boolean(layoutControl)}
              chatsInView={popup ? '' : watchKey}
            />}
            <FeatureShortcuts onOpen={goView} enabled={full} web />
            <NotifyWatcher visible={popup ? '' : watchKey} marked={!(phone && isBotsView(view))} onOpenChat={(id) => { setPopup(null); openSession(id) }} />
            {!paired && <ConnectedAppsWatcher />}
            <div className="app-body" inert={phone && sidebarOpen}>
              {!phone && sidebar}
              <main className="main" onContextMenu={onMainContextMenu}>
                {!paired && (
                  <CloudNotices onReview={() => goView('machines')} />
                )}
                <div className="main-row">
                  {workspaceNotice && (
                    <div className="workspace-notice" role="status">
                      {workspaceNotice}
                      <button
                        type="button"
                        aria-label="Dismiss layout notice"
                        onClick={() => setWorkspaceNotice(null)}
                      >
                        <X size={16} />
                      </button>
                    </div>
                  )}
                  <SplitArea
                    layout={layout}
                    setLayout={setLayout}
                    labelFor={paneLabel}
                    renderPane={renderPane}
                    onDropInPane={dropInPane}
                    canSplit={panesCanSplit}
                    onClosePane={closePane}
                    onRetitle={paired ? null : renameTo}
                    layoutControl={layoutControl}
                    onCloseLayoutControl={closeLayoutControl}
                    onRoomChange={setWorkspaceRoom}
                    onSaveLayout={() => setSavingLayout(true)}
                    onRestoreLayout={applySavedLayout}
                    currentChat={isChatView(view) ? view : null}
                  />
                </div>
              </main>
            </div>
          </div>

          {paneMenu && (
            <ContextMenu
              x={paneMenu.x}
              y={paneMenu.y}
              items={paneMenuItems(paneMenu.leafId)}
              onClose={() => setPaneMenu(null)}
            />
          )}
          {textMenu && (
            <ContextMenu
              x={textMenu.x}
              y={textMenu.y}
              items={textMenuItems(textMenu.el)}
              onClose={() => setTextMenu(null)}
            />
          )}
          {racing && !paired && (
            <RaceModal
              free={freePanes(layout)}
              onClose={() => setRacing(false)}
              onStarted={startRace}
            />
          )}
          {addingLinuxMachine && !paired && <AddMachineModal web onNewChat={newChatOn} onClose={() => setAddingLinuxMachine(false)} />}
          {savingLayout && !singlePane && (
            <SaveLayoutModal
              layout={layout}
              currentView={view}
              onClose={() => setSavingLayout(false)}
            />
          )}
          {sheet && !paired && <ShortcutSheet onClose={() => setSheet(false)} />}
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
          {renaming && !paired && (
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
          {accountManager && !paired && (
            <HarnessManagerModal
              web
              {...voiceWindow(accountManager, { api, refreshConnections })}
              onClose={() => setAccountManager(false)}
            />
          )}
          {popup && !paired && (
            <ViewPopup
              label={{ settings: 'Settings', metrics: 'Metrics' }[popup] ?? featureById(popup)?.label ?? 'Settings'}
              bare={popup === 'settings'}
              full={popup === 'settings'}
              onClose={() => setPopup(null)}
            >
              {popup === 'settings' ? (
                <WebSettingsView
                  paired={false}
                  onClose={() => setPopup(null)}
                  target={settingsTarget}
                  onSidebarSearchChange={setSidebarSearchMode}
                  onSidebarToolsChange={setSidebarTools}
                  gateway={target}
                  onPickMachine={chooseMachine}
                  activeMachineId={deviceScope}
                  openDevice={openDevice}
                  onNewChat={newChatOn}
                  onOpenTeams={() => {
                    setPopup(null)
                    go('teams')
                  }}
                  onAddProject={() => {
                    setPopup(null)
                    addProject()
                  }}
                  onBrowsePlugins={() => {
                    setPopup(null)
                    goView('plugins')
                  }}
                  onOpenChat={(id) => {
                    setPopup(null)
                    openInFocus(id)
                  }}
                />
              ) : isFeatureView(popup) ? (
                <ComponentBoundary label={featureById(popup).label}>{featureContent(popup, true)}</ComponentBoundary>
              ) : (
                <MetricsView web />
              )}
            </ViewPopup>
          )}
          {palette && (
            <CommandPalette
              fromRail={palette.fromRail}
              recentChatIds={recentChatIds}
              onClose={() => setPalette(false)}
              onOpenBotChat={openBotChat}
              onOpenChat={(id, message) => {
                setSearchMessage(message ? { chat: id, message } : null)
                openInFocus(id)
              }}
              workspaceActions={!paired}
              messagesFrom={paired ? 'open' : 'machines'}
              stopsEverywhere
              everyProject={!paired}
              web
              onOpenProject={openProject}
              onOpenMachine={
                paired ? null : openMachine
              }
              onRace={paired ? null : () => setRacing(true)}
              raceFree={freePanes(layout)}
              panes={paneCount(layout)}
              paneCapacity={singlePane ? 1 : MAX_PANES}
              onWorkspaceLayout={singlePane ? null : openWorkspaceLayout}
              canRestoreLayout={canRestoreWorkspace}
              onSaveLayout={singlePane ? null : () => setSavingLayout(true)}
              onRestoreLayout={singlePane ? null : applySavedLayout}
              onRenameChat={paired ? null : openRename}
              onNewWithSetup={paired ? null : newChatWithSetup}
              focusedChatId={focusedChatId}
              destinations={[
                ...searchViewRows(
                  paired ? ['new', 'machines', 'account', 'settings', ...FEATURES.pairedIds] : STATIC_VIEWS,
                  paired
                    ? []
                    : pluginHost?.viewsFor(frontProject(sidebarActive, { sessions, projects, viewInfo: pluginViewInfo })),
                ),
                ...searchSettingRows({
                  web: true,
                  paired,
                  archived: paired ? [] : archivedSessions(sessions, archived),
                  chats,
                  plugins: paired
                    ? []
                    : pluginHost?.settingsPlugins?.map(({ plugin, name, ui }) => ({
                        id: plugin.id,
                        name,
                        settings: ui.settings,
                      })),
                }),
                ...(!paired ? searchWorkspaceRows({ ...searchWorkspace, rules: automations }) : []),
              ]}
              onOpenDestination={({ view: next, setting, record }) => {
                if (setting) showPopup('settings', setting)
                else if (next) {
                  setSearchTarget(record ? { view: next, record } : null)
                  goView(next)
                }
              }}
            />
          )}
        </div>
      </div>
    </PhoneHeaderProvider></TeamsContext.Provider></PhoneLayoutContext.Provider>
  )
}

export default function WebShell({
  machine,
  bootDraftEnabled = false,
  pinnedMachine = false,
  peer,
  tokens,
  target,
  onSignOut,
  paired = false,
  composerScope = null,
  deviceScope = null,
  initialView = null,
  initialTeam = null,
  onWorkspaceChange = null,
}) {
  const [embeddedScope, setEmbeddedScope] = useState(deviceScope)
  const activeScope = paired ? null : onWorkspaceChange ? deviceScope : embeddedScope
  const switchScope = (device) => {
    if (onWorkspaceChange) onWorkspaceChange({ device, view: null })
    else setEmbeddedScope(device)
  }
  const scopedComposer = activeScope ? [composerScope, 'device', activeScope].filter(Boolean).join(':') : composerScope
  return (
    <WebConsoleProvider
      key={(activeScope ?? 'all') + ':' + (initialView ?? '') + ':' + (initialTeam ?? '')}
      peer={peer}
      tokens={tokens}
      target={target}
      initialMachineId={machine?.id ?? null}
      deviceScope={activeScope}
      pairedMachine={paired ? machine : null}
      onSignOut={onSignOut}
    >
      <KeyboardProvider>
        <PluginProvider>
          <Shell
            onSignOut={onSignOut}
            target={target}
            pinnedMachine={pinnedMachine}
            bootDraftEnabled={bootDraftEnabled}
            initialMachineName={machine?.name ?? null}
            composerScope={scopedComposer}
            pairedMachine={paired ? machine : null}
            deviceScope={activeScope}
            initialView={initialView}
            initialTeam={initialTeam}
            onWorkspaceChange={switchScope}
          />
          <LeadWorkersModal />
          {!paired && <MoveWatcher />}
        </PluginProvider>
      </KeyboardProvider>
    </WebConsoleProvider>
  )
}
