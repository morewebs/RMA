// The web console's shell: the desktop console's Cloud mode in a browser.
// The sidebar, New chat and the chat view are the desktop's own components;
// only the state behind them is different, and it comes from the peer link.

import ComponentBoundary from '../ComponentBoundary.jsx'
import { useCallback, useEffect, useRef, useState } from 'react'
import Sidebar from '../Sidebar.jsx'
import NewChat from '../NewChat.jsx'
import ChatView from '../ChatView.jsx'
import { carryAppDraft } from '../app-selection.js'
import { composerDrafts } from '../composer-drafts.js'
import { scopedComposerKey } from '../composer-scope.js'
import { moveAttachments } from '../attachments.js'
import { KeyboardProvider, useShortcut } from '../keyboard.jsx'
import CommandPalette from '../CommandPalette.jsx'
import { searchSettingRows, searchViewRows } from '../app-search.js'
import { loadPrefs } from '../settings.js'
import { PhoneLayoutContext, useNarrowWeb } from '../phone-layout.js'
import { useMobileDrawer } from '../use-mobile-drawer.js'
import { useConsole } from '../state/console.jsx'
import { WebConsoleProvider } from './console.jsx'
import LoadingStatus from './LoadingStatus.jsx'
import ViewBoundary from '../ViewBoundary.jsx'
import WebTitleBar from './WebTitleBar.jsx'
import WebMachinesView from './WebMachinesView.jsx'
import WebAccountView from './WebAccountView.jsx'
import TeamNewChat from '../TeamNewChat.jsx'
import TeamsView, { useTeams } from '../TeamsView.jsx'
import { webTeamsRequest } from './teams-api.js'
import WebSettingsView from './WebSettingsView.jsx'
import { installVisualViewportKeyboardPin } from './pwa.js'
import './web-shell.css'

const STATIC = new Set(['new', 'machines', 'account', 'settings', 'teams', 'team-new'])

function Shell({ onSignOut, target, pairedMachine, composerScope, openDevices }) {
  const newComposerKey = scopedComposerKey('new', composerScope)
  const {
    sessions,
    chats,
    ensureChat,
    watchChats,
    machineId,
    setMachineId,
    machineLoading,
    machineError,
    retryMachine,
    chatLoads,
    sessionsAnswered,
    cloud,
  } = useConsole()
  const requestTeams = useCallback((method, path, body, signal) =>
    webTeamsRequest(target, method, path, body, signal), [target?.api, target?.issuer])
  const directory = useTeams(requestTeams, pairedMachine ? null : cloud?.account?.id)
  const [view, setView] = useState('new')
  const teamSurface = view === 'team-new' || view === 'teams'
  const teamsActive = view === 'team-new' || view === 'teams' && directory.teams.length > 0
  const [setupSeed, setSetupSeed] = useState(null)
  const [presetProject, setPresetProject] = useState(null)
  const [history, setHistory] = useState(['new'])
  const [index, setIndex] = useState(0)
  const [palette, setPalette] = useState(false)
  const [sidebarSearchMode, setSidebarSearchMode] = useState(() => loadPrefs().sidebar_search)
  const openSearch = () => setPalette(true)
  const [settingsTarget, setSettingsTarget] = useState(null)
  const [searchMessage, setSearchMessage] = useState(null)
  const clearSearchMessage = useCallback(() => setSearchMessage(null), [])
  useShortcut('palette', openSearch)
  const phone = useNarrowWeb()
  const [sidebarToggle, setSidebarToggle] = useState(null)
  const sidebarOpen = sidebarToggle?.phone === phone ? sidebarToggle.open : !phone
  const setSidebarOpen = useCallback((value) => setSidebarToggle((current) => ({
    phone,
    open: typeof value === 'function' ? value(current?.phone === phone ? current.open : !phone) : value,
  })), [phone])
  const frameRef = useRef(null)
  const drawerSwipe = useMobileDrawer(phone, sidebarOpen, setSidebarOpen)
  const closeDrawer = useCallback(() => {
    setSidebarOpen(false)
    frameRef.current?.querySelector('.web-titlebar button')?.focus({ preventScroll: true })
  }, [setSidebarOpen])
  useEffect(() => {
    if (!phone || !sidebarOpen) return
    const handle = (event) => {
      if (event.key !== 'Escape' || event.defaultPrevented ||
        document.querySelector('[aria-modal="true"], .nc-menu')) return
      event.preventDefault()
      closeDrawer()
    }
    window.addEventListener('keydown', handle)
    return () => window.removeEventListener('keydown', handle)
  }, [phone, sidebarOpen, closeDrawer])

  useEffect(() => installVisualViewportKeyboardPin(), [])

  useEffect(() => {
    watchChats(STATIC.has(view) ? [] : [view])
  }, [view, watchChats])

  const go = (next) => {
    if (!next) return
    if (phone && sidebarOpen) closeDrawer()
    if (next === view) return
    setHistory((current) => [...current.slice(0, index + 1), next])
    setIndex((current) => current + 1)
    setView(next)
  }

  const open = (id) => {
    setSetupSeed(null)
    setPresetProject(null)
    const session = sessions.find((row) => row.id === id)
    if (session) {
      ensureChat(session)
      if (session.executor) {
        setMachineId(session.executor)
      }
    }
    go(id)
  }

  // The sidebar names static views and chats with the same callback: a chat
  // must pass through open, which ensures its record, before the view changes.
  const select = (next) => {
    if (next === 'machines' && openDevices) {
      openDevices()
      return
    }
    if (next === 'new' && teamsActive) return go('team-new')
    if (next === 'new') {
      setSetupSeed(null)
      setPresetProject(null)
    }
    if (STATIC.has(next)) go(next)
    else open(next)
  }

  const back = () => {
    if (index <= 0) return
    setIndex(index - 1)
    setView(history[index - 1])
  }
  const openProject = (id) => {
    setSetupSeed(null)
    setPresetProject({ id, target: machineId, nonce: Date.now() })
    go('new')
  }
  const chooseMachine = (id) => {
    setPresetProject(null)
    setSetupSeed(null)
    setMachineId(id)
    go('new')
  }
  const forward = () => {
    if (index >= history.length - 1) return
    setIndex(index + 1)
    setView(history[index + 1])
  }

  const sidebar = (phone || sidebarOpen) && (
      <ComponentBoundary label="Sidebar">
    <Sidebar
        open={sidebarOpen}
        active={view === 'new' ? null : view}
        mode="cloud"
        web
        offersTeams={directory.teams.length > 0}
        teamsActive={teamsActive}
        onMode={(mode) => {
          if (mode !== 'teams') go('new')
          else if (directory.teams.length) go('team-new')
        }}
        onSelect={select}
        machinesLabel={openDevices ? 'Devices' : undefined}
        onSplit={null}
        onAddProject={null}
        onNewChatIn={openProject}
        onReveal={() => setSidebarOpen(true)}
        searchMode={sidebarSearchMode}
        onOpenSearch={openSearch}
        onBrowser={null}
        onRenameChat={null}
        renamedTitles={{}}
      />
    </ComponentBoundary>
  )
  return (
    <PhoneLayoutContext.Provider value={phone}>
      <div className="web-shell">
        <div ref={frameRef} className={`app-frame${phone ? ' is-mobile' : ''}${phone && sidebarOpen ? ' drawer-open' : ''}`} {...drawerSwipe}>
          {phone && sidebar}
          <div className="app-sheet">
            {phone && sidebarOpen && <button className="sb-backdrop web-drawer-close" type="button"
              aria-label="Close chat sidebar" onClick={closeDrawer} />}
            <WebTitleBar
              phone={phone}
              sidebarOpen={sidebarOpen}
              onToggleSidebar={() => setSidebarOpen((current) => !current)}
              onBack={back}
              onForward={forward}
              canBack={index > 0}
              canForward={index < history.length - 1}
              onNewChat={() => select('new')}
            />
            <div className="app-body" inert={phone && sidebarOpen}>
              {!phone && sidebar}
              <main className="main">
                <ViewBoundary key={view} onNewChat={() => select('new')}>
                  {!sessionsAnswered && !teamSurface && <LoadingStatus>Connecting to your chats...</LoadingStatus>}
                  {view === 'new' && machineLoading && <LoadingStatus>Loading your computer's apps...</LoadingStatus>}
                  {view === 'new' && !machineLoading && machineError && (
                    <div className="web-loading-error"><p>{machineError}</p><button type="button" onClick={retryMachine}>Try again</button></div>
                  )}
                  {view === 'new' && !machineLoading && !machineError && (
                    <NewChat
                      mode="cloud"
                      web
                      machinesOnly
                      composerScope={composerScope}
                      defaultTarget={machineId}
                      presetProject={presetProject}
                      setupSeed={setupSeed}
                      onOpen={open}
                      topRight={null}
                    />
                  )}
                  {view === 'machines' && (
                    <WebMachinesView onPick={chooseMachine} />
                  )}
                  {view === 'account' && <WebAccountView onSignOut={onSignOut} onOpenTeams={() => go('teams')} pairedMachine={pairedMachine} />}
                  {view === 'team-new' && <TeamNewChat directory={directory} onManage={() => go('teams')} />}
                  {view === 'teams' && <TeamsView key={cloud?.account?.id} directory={directory} email={cloud?.account?.email} onWorkspace={() => go('team-new')} signedIn />}
                  {view === 'settings' && <WebSettingsView onSidebarSearchChange={setSidebarSearchMode} target={settingsTarget} />}
                  {!STATIC.has(view) &&
                    (chats[view] && chatLoads[view] === 'ready' ? (
                      <ChatView chat={chats[view]} web composerScope={composerScope} onBack={() => go('new')}
                        searchMessage={searchMessage?.chat === view ? searchMessage : null}
                        onSearchMessageRevealed={clearSearchMessage} onChooseApp={({ seed, composerKey }) => {
                        if (seed.target) setMachineId(seed.target)
                        setPresetProject(null)
                        composerDrafts.write(newComposerKey, carryAppDraft(composerDrafts.read(newComposerKey), composerDrafts.read(composerKey)))
                        moveAttachments(composerKey, newComposerKey)
                        setSetupSeed({ ...seed, nonce: Date.now() })
                        go('new')
                      }} />
                    ) : (
                      <LoadingStatus>{chatLoads[view] === 'error' ? 'The chat could not be reached. Retrying...' : 'Loading the chat...'}</LoadingStatus>
                    ))}
                </ViewBoundary>
              </main>
            </div>
          </div>
          {palette && (
            <CommandPalette
              recentChatIds={[...new Set(history.slice().reverse().filter((id) => !STATIC.has(id)))]}
              onClose={() => setPalette(false)}
              onOpenChat={(id, message) => {
                setSearchMessage(message ? { chat: id, message } : null)
                open(id)
              }}
              workspaceActions={false}
              includeChats={!teamSurface}
              onOpenProject={teamSurface ? null : openProject}
              onOpenMachine={teamSurface || pairedMachine ? null : chooseMachine}
              destinations={[
                ...searchViewRows(['new', 'machines', 'account', 'settings',
                  ...(directory.teams.length ? ['team-new', 'teams'] : [])]),
                ...searchSettingRows({ web: true }),
              ]}
              onOpenDestination={({ view: next, setting }) => {
                setSettingsTarget(setting ? { ...setting } : null)
                select(setting ? 'settings' : next)
              }}
            />
          )}
        </div>
      </div>
    </PhoneLayoutContext.Provider>
  )
}

export default function WebShell({ machine, peer, tokens, target, onSignOut, paired = false, composerScope = null, openDevices }) {
  return (
    <WebConsoleProvider
      peer={peer}
      tokens={tokens}
      target={target}
      initialMachineId={machine?.id ?? null}
      pairedMachine={paired ? machine : null}
      onSignOut={onSignOut}
    >
      <KeyboardProvider>
        <Shell onSignOut={onSignOut} target={target} composerScope={composerScope} pairedMachine={paired ? machine : null} openDevices={openDevices} />
      </KeyboardProvider>
    </WebConsoleProvider>
  )
}
