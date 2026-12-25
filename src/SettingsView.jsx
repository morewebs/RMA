import { useAnchoredPicker } from './use-anchored-picker.js'
import './settings-list.css'
import SearchResetButton from './SearchResetButton.jsx'
import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { selectCatalogModel } from './harness-carry.js'
import {
  Archive, Bell, CaretDown, CaretLeft, ChatCircle, CircleNotch, Cloud, Cube, Globe, Info, Keyboard, MagnifyingGlass, Palette, PictureInPicture, Power, PuzzlePiece, TerminalWindow, Timer, UserCircle, X,
} from '@phosphor-icons/react'
import AboutModal from './AboutModal.jsx'
import AccountSignIn from './AccountSignIn.jsx'
import DiagnosticsActions, { BackupRow } from './DiagnosticsActions.jsx'
import CloudLegalSettings from './CloudLegalSettings.jsx'
import { SettingsCategoryHeader, SettingsCategoryNav } from './SettingsCategoryNav.jsx'
import SettingsModelsSection from './SettingsModelsSection.jsx'
import SettingsSearchResults from './SettingsSearchResults.jsx'
import { SplashMark } from './Splash.jsx'
import UpdatesRow from './UpdatesRow.jsx'
import PlayStoreUpdateButton from './PlayStoreUpdateButton.jsx'
import { githubAndroidUpdates, playAndroidUpdates } from './android-updates.js'
import { subscribeUpdates, updateState } from './updates.js'
import McpServersSection from './McpServersSection.jsx'
import PluginSettings from './PluginSettings.jsx'
import { usePlugins } from './plugins-host.jsx'
import AgentsSection from './AgentsSection.jsx'
import IntegrationModeSection from './IntegrationModeSection.jsx'
import DeleteChatModal from './DeleteChatModal.jsx'
import { AppsManager } from './HarnessManagerModal.jsx'

import PickerMenu from './PickerMenu.jsx'
import AppearanceSetting from './AppearanceSetting.jsx'
import Toggle from './Toggle.jsx'
import { Segmented, SettingsFold, SettingsGroup, openFolds } from './settings-controls.jsx'
import SidebarSearchSetting from './SidebarSearchSetting.jsx'
import SidebarShortcutsSetting from './SidebarShortcutsSetting.jsx'
import { FEATURE_SETTINGS, SETTINGS_ENTRIES, dynamicEntries, resultToOpen, searchSettings, visibleSettingGroups } from './settings-search.js'
import { FEATURE_CATEGORY_ICONS, FeatureSettingsSection } from './features/settings-sections.jsx'
import { projectName } from './projects.js'
import { focusables } from './dialog-focus.js'
import { chatTitle } from './shape.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import { browserCall, call as callShell, clearHistory, getState as getBrowserState, removeBookmark, subscribe as subscribeBrowser } from './browser-store.js'
import { STARTUP_CHOICES, browserSetting, loadBrowserPrefs, setBrowserPref, setSitePermission, useBrowserPrefs } from './browser-prefs.js'
import { hostOf, permissionName, permissionRows } from './browser-chrome.js'
import { SEARCH_ENGINES } from './browser-omnibox.js'
import BrowserClearData from './BrowserClearData.jsx'
import BrowserFilterLists from './BrowserFilterLists.jsx'
import BrowserImport from './BrowserImport.jsx'
import { adblockLine, listLabel, loadAdblock, setAdblock, setAdblockSite, siteOf } from './browser-adblock.js'
import { useBack } from './use-back.js'
import { dismissSurface } from './surface-motion.js'
import { useEscLayer } from './esc-layer.js'
import { useConsole } from './state/console.jsx'
import { signedIn, signOutNote } from './cloud.js'
import { isIOS, isMobile } from './platform.js'
import { usePhoneLayout } from './phone-layout.js'
import { archivedSessions } from './archive.js'
import { appTag, harnessName } from './harness-names.js'
import { NATIVE_SETTINGS_HARNESSES, pickable } from './harness-manager.js'
import { loadDefaults, saveDefaults } from './defaults.js'
import { modelDisplayName, prettyModelName } from './model-display.js'
import { permissionModeItems, resolvePermissionWord } from './permission-modes.js'
import { modelMaker } from './model-maker.js'
import { ModelMark } from './model-marks.jsx'
import {
  loadPrefs,
  savePrefs,
  applyReduceMotion,
  applyAppearance,
  applyDensity,
  applyPrivacyMode,
} from './settings.js'
import { hasTauri } from './pick-folder.js'
import { errorCopy } from './error-copy.js'
import { usePrivacyMode } from './privacy.js'
import { version } from '../package.json'
import './devices.css'
import './panels.css'
import './settings.css'
import './keyboard.css'
import { useKeyboard, isMac } from './keyboard.jsx'
import { BROWSER_ACTIONS, CATALOG, GROUPS, ISLAND_ACTIONS, captureRefusal, comboFromEvent, comboLabel, isOverridden, shownActions } from './shortcuts.js'

const distribution = import.meta.env.VITE_ANDROID_DISTRIBUTION
const playUpdates = distribution === 'play' && playAndroidUpdates({
  native: hasTauri,
  mobile: isMobile,
  distribution,
})
const AndroidUpdateBadge = (distribution === 'github' || distribution === 'github-nightly')
  ? lazy(() => import('./AndroidUpdateBadge.jsx'))
  : null
const githubUpdates = Boolean(AndroidUpdateBadge) && githubAndroidUpdates({
  native: hasTauri,
  mobile: isMobile,
  distribution,
})

const CATEGORY_ICONS = {
  preferences: Palette,
  startup: Power,
  notifications: Bell,
  island: PictureInPicture,
  focus: Timer,
  keyboard: Keyboard,
  chats: ChatCircle,
  integrations: TerminalWindow,
  models: Cube,
  extensions: PuzzlePiece,
  browser: Globe,
  account: UserCircle,
  support: Info,
  // A group a feature folder adds names its glyph in its settings.js.
  ...FEATURE_CATEGORY_ICONS,
}
const COMPACT_WIDTH = 680
// Inside the web console's own frame there is no rail to leave room for.
const COMPACT_PAGE_WIDTH = 480
const MAX_RESULTS = 24
const DENSITIES = [{ id: 'comfortable', name: 'Comfortable' }, { id: 'compact', name: 'Compact' }]
const START_VIEWS = [{ id: 'new', name: 'New chat' }, { id: 'last', name: 'Last view' }]

// The browser's keys are listed only where there is a browser: the desktop
// app, not a phone or a plain browser tab.
const BROWSER_KEYS = hasTauri && !isMobile

// The time a fact was read, said plainly. A row the console cannot re-read on
// focus says when it last looked rather than pretending to be live.
const checkedAt = (at) =>
  new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })

// `onClose` is optional: the window instance (opened over the app) has a close
// control and passes one, the pane instance does not and hides it. Saying so
// with a default keeps the shell's prop check honest - it reads these
// declarations, and a required-looking prop that is never passed is how a
// call site goes unchecked.
export default function SettingsView({
  web = false,
  onReplay = null, onOpenChat, onClose = null, onManualConnect = null,
  onAddProject = null, onBrowsePlugins = null, target = null, onSidebarSearchChange,
  onSidebarToolsChange = null,
  machineControl = null,
  onUseModel = null,
  pluginsControl = null,
  extraAppearance = null,
  nativeHistory = null,
  nativeArchived = [],
  embeddedSection = null, onSelectEmbeddedSection = null,
}) {
  const embedded = embeddedSection !== null
  const categories = useMemo(() => visibleSettingGroups(isMobile, { web }), [web])
  const sections = useMemo(() => categories.flatMap((category) => category.sections), [categories])
  const sectionIds = useMemo(() => new Set(sections.map(({ id }) => id)), [sections])
  const privacy = usePrivacyMode()
  const {
    connection,
    capabilities,
    setIntegrationMode,
    api,
    sessions,
    disconnect,
    modelsFor,
    cloud,
    signOutCloud,
    projects: projectsList,
    removeProject,
    chats,
    archived,
    mcpServers,
    setChatArchived,
    deleteChat,
    machineId = null,
    connectionsState,
  } = useConsole()
  const [deleting, setDeleting] = useState(null)
  // A profile that refuses storage leaves the archived flag where it was; the toggles
  // above report that refusal, and until now this section did not.
  const [archiveRefused, setArchiveRefused] = useState(false)
  const archivedRows = nativeArchived.length
    ? [...archivedSessions(sessions, archived), ...nativeArchived].sort((a, b) => b.updated_at - a.updated_at)
    : archivedSessions(sessions, archived)
  // The search finds a model source by the name its person gave it.
  const modelSources = connectionsState?.(machineId).connections ?? null
  const [confirmSignOut, setConfirmSignOut] = useState(false)
  const inCloud = signedIn(cloud)
  const harnessList = capabilities?.harnesses ?? []
  const available = (harnessList ?? []).filter(pickable)
  const [defaults, setDefaults] = useState(() => loadDefaults())
  const [models, setModels] = useState([])
  const menus = useAnchoredPicker('settings')
  const pickerOpen = menus.anyOpen
  const [about, setAbout] = useState(false)
  const [selectedAppTarget, setSelectedAppTarget] = useState(null)


  const [prefs, setPrefs] = useState(() => loadPrefs())
  const [confirmDisconnect, setConfirmDisconnect] = useState(false)
  // Keyboard: the action waiting for its new keys, and the last move's
  // note ("moved from New chat") under the action that took the key.
  const kb = useKeyboard()
  const [capturing, setCapturing] = useState(null)
  const [moved, setMoved] = useState(null)
  // Why the last key pressed in the capture was refused, shown under the row
  // that is waiting for keys. Cleared when the capture ends or a key is taken.
  const [refused, setRefused] = useState(null)

  // While an action waits for its keys, every keystroke is the binding:
  // Esc cancels, Backspace or Delete clears the key, a lone modifier
  // waits for the rest. A click anywhere else cancels too.
  useEffect(() => {
    if (!capturing || !kb) return
    kb.setCapturing(true)
    const onKey = (e) => {
      e.preventDefault()
      e.stopPropagation()
      const bare = !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey
      if (e.key === 'Escape' && bare) {
        setRefused(null)
        setCapturing(null)
        return
      }
      if ((e.key === 'Backspace' || e.key === 'Delete') && bare) {
        kb.unbind(capturing)
        setMoved(null)
        setRefused(null)
        setCapturing(null)
        return
      }
      const combo = comboFromEvent(e, isMac)
      if (!combo) return
      // A key the dispatcher would never deliver while the user types is not
      // a binding this page may store: it would draw a key that never runs
      // where the message is written. The capture stays open so the next
      // keypress can be the one that works.
      const refusal = captureRefusal(combo)
      if (refusal) {
        setRefused(refusal)
        return
      }
      setRefused(null)
      const displaced = kb.rebind(capturing, combo)
      setMoved(
        displaced.length
          ? { id: capturing, from: displaced.map((id) => CATALOG.find((a) => a.id === id)?.label ?? id).join(', ') }
          : null,
      )
      setCapturing(null)
    }
    const onDown = () => {
      setRefused(null)
      setCapturing(null)
    }
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('mousedown', onDown, true)
    return () => {
      kb.setCapturing(false)
      window.removeEventListener('keydown', onKey, true)
      window.removeEventListener('mousedown', onDown, true)
    }
  }, [capturing, kb])
  const defaultHarness = available.find((h) => h.id === defaults.harness) ?? available[0] ?? null

  // The model row only renders where the default harness advertises -
  // the same rule the composer holds.
  useEffect(() => {
    let active = true
    if (!defaultHarness) {
      setModels([])
      return
    }
    modelsFor(defaultHarness.id).then((catalog) => {
      if (!active) return
      const availableModels = Array.isArray(catalog) ? catalog : []
      setModels(availableModels)
      const stored = loadDefaults()
      const picked = selectCatalogModel(availableModels, stored.model)
      if (picked != null && picked !== stored.model) {
        const next = { model: picked }
        saveDefaults(next)
        setDefaults({ ...stored, ...next })
      }
    }).catch(() => {
      // A list that did not load leaves the row as it was and the saved
      // default untouched; the next connection change asks again.
    })
    return () => {
      active = false
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [defaultHarness?.id, connection.state])

  const set = (partial) => {
    saveDefaults(partial)
    setDefaults(loadDefaults())
    menus.close()
  }

  // The effort row offers only the default model's own tiers - the same
  // rule the composer holds. A default model without tiers, or a saved
  // tier the model doesn't offer, means no row: never a dead selection.
  const defaultModel =
    models.find((m) => m.model === defaults.model) ??
    models.find((m) => m.is_default) ??
    null
  const resolvedModelName = defaultModel?.resolved_model && defaultModel.resolved_model !== defaultModel.model
    ? modelDisplayName(models, defaultModel.resolved_model, defaultHarness?.id)
    : null
  const defaultModelMaker = modelMaker(defaultHarness?.id, defaultModel?.model, defaultModel?.resolved_model)
  const effortTiers = defaultModel?.reasoning_efforts ?? []
  const savedEffort = defaults.efforts?.[defaultHarness?.id] ?? null
  const chosenEffort = effortTiers.includes(savedEffort) ? savedEffort : null
  // The permission row offers only the default harness's own words -
  // the same rule the composer holds. No words, no row. The saved word is
  // shown only while the harness still offers it, so a word from another
  // harness reads as unset rather than as a choice that would not apply.
  const permissionWords = defaultHarness?.permission_modes ?? []
  const permissionItems = permissionModeItems(permissionWords)
  const defaultPermission = resolvePermissionWord(permissionWords, defaultHarness?.default_permission)
  const savedPermission = defaults.permissions?.[defaultHarness?.id] ?? null
  const chosenPermission = resolvePermissionWord(permissionWords, savedPermission)
  const chosenPermissionOption = permissionItems.find((item) => item.id === chosenPermission) ?? null

  // The one line for a setting whose write did not land: a startup row the
  // shell refused, or a preference the storage refused. Both used to fail
  // silently - the switch simply did not move - which reads as a broken app
  // rather than as a machine that said no.
  const [startupNote, setStartupNote] = useState(null)

  const setPref = (partial) => {
    const landed = savePrefs(partial)
    setPrefs(loadPrefs())
    // A pref chosen from a picker closes it, the way `set` does for the New
    // tasks rows: leaving the menu open read as "the choice did not land".
    menus.close()
    // The rows re-read the stored value, so a refused write leaves them showing
    // the value from before. The note is what tells the press was heard and not
    // kept; a write that landed clears it again.
    setStartupNote(landed ? null : 'The console could not save that setting, so it is unchanged.')
    return landed
  }

  // The document attribute follows the stored preference, never ahead of it: a
  // switch that reads on while the app is not is worse than one that stayed
  // off, and a failed save has to leave both of them where they were.
  const toggleReduce = () => {
    const value = !prefs.reduce_motion
    if (!setPref({ reduce_motion: value })) return
    applyReduceMotion(document, value)
  }

  const togglePrivacy = () => {
    const value = !prefs.privacy_mode
    if (!setPref({ privacy_mode: value })) return
    applyPrivacyMode(document, value)
  }

  // The Windows startup toggle: the shell's autostart plugin writes the
  // Run key. The fact is asked once on open; toggling flips it through
  // the plugin and re-reads. Browser dev has no shell - the row never
  // renders there.
  // A tick that moves whenever the window is looked at again. Two of these
  // rows read a fact that can change outside this panel (the tray setting, the
  // daemon's address), so they ask again on focus instead of showing what was
  // true when Settings opened.
  const [focusTick, setFocusTick] = useState(0)
  useEffect(() => {
    const bump = () => {
      if (!document.hidden) setFocusTick((n) => n + 1)
    }
    window.addEventListener('focus', bump)
    document.addEventListener('visibilitychange', bump)
    return () => {
      window.removeEventListener('focus', bump)
      document.removeEventListener('visibilitychange', bump)
    }
  }, [])

  // The Windows startup toggle: the shell's autostart plugin writes the Run
  // key. This one is read once on open and not re-read on focus - the row says
  // when it was read, so a key changed outside the app reads as "older news"
  // rather than as a lie. Toggling re-reads it.
  const [autoStart, setAutoStart] = useState(null)
  const [autoStartAt, setAutoStartAt] = useState(null)
  useEffect(() => {
    if (!hasTauri || isMobile) return
    let cancelled = false
    ;(async () => {
      try {
        const { isEnabled } = await import('@tauri-apps/plugin-autostart')
        const enabled = await isEnabled()
        if (!cancelled) {
          setAutoStart(enabled)
          setAutoStartAt(Date.now())
        }
      } catch {
        /* the row stays absent */
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])
  const toggleAutoStart = async () => {
    if (autoStart == null) return
    const wanted = !autoStart
    setStartupNote(null)
    try {
      const { isEnabled, enable, disable } = await import('@tauri-apps/plugin-autostart')
      if (autoStart) await disable()
      else await enable()
      const enabled = await isEnabled()
      setAutoStart(enabled)
      setAutoStartAt(Date.now())
      // Windows can refuse the Run-key write without throwing: the plugin's own
      // read-back then still says what it said before. Say so, or the switch
      // reads as inert and the person cannot tell a locked-down machine from a
      // broken app.
      if (enabled !== wanted) {
        setStartupNote('Launch at login is unchanged: this computer did not let the startup entry change.')
      }
    } catch (err) {
      setStartupNote(errorCopy(err))
    }
  }

  // Keeping RMA in the tray when the window closes: the shell's own
  // setting (on by default when this computer is a machine). Absent in the
  // browser, and where no tray can be shown. Re-asked on focus, because the
  // close behaviour can change it while Settings sits open behind another
  // window.
  const [tray, setTray] = useState(null)
  useEffect(() => {
    if (!hasTauri || isMobile) return
    let cancelled = false
    ;(async () => {
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        const view = await invoke('tray_prefs')
        if (!cancelled) setTray(view)
      } catch {
        /* the row stays absent, or keeps the value it had */
      }
    })()
    return () => {
      cancelled = true
    }
  }, [focusTick])
  const toggleTray = async () => {
    if (!tray) return
    const wanted = !tray.keep_running
    setStartupNote(null)
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      const next = await invoke('set_tray_prefs', { keepRunning: wanted })
      setTray(next)
      // The shell answers with the setting it holds. One that comes back the
      // other way round means the change did not take, and the row must not
      // look as though it did.
      if (next && typeof next.keep_running === 'boolean' && next.keep_running !== wanted) {
        setStartupNote('Keep running in the tray is unchanged: RMA could not change this setting.')
      }
    } catch (err) {
      setStartupNote(errorCopy(err))
    }
  }

  // The window's z-order: the shell's own setting, off until the person turns
  // it on. The shell writes the flag at launch and at every change, so this
  // row is the whole of the choice. Absent in the browser, and on a phone.
  const [above, setAbove] = useState(null)
  useEffect(() => {
    if (!hasTauri || isMobile) return
    let cancelled = false
    ;(async () => {
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        const view = await invoke('window_prefs')
        if (!cancelled) setAbove(view)
      } catch {
        /* the row stays absent, or keeps the value it had */
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])
  const toggleAbove = async () => {
    if (!above) return
    const wanted = !above.keep_above
    setStartupNote(null)
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      const next = await invoke('set_window_prefs', { keepAbove: wanted })
      setAbove(next)
      // The shell answers with the setting it holds. One that comes back the
      // other way round means the change did not take, and the row must not
      // look as though it did.
      if (next && typeof next.keep_above === 'boolean' && next.keep_above !== wanted) {
        setStartupNote('Keep above other windows is unchanged: RMA could not change this setting.')
      }
    } catch (err) {
      setStartupNote(errorCopy(err))
    }
  }

  // The shell restart: this side is a single invoke; the console heals
  const [restarting, setRestarting] = useState(false)
  const restartDaemon = async () => {
    if (!hasTauri || restarting) return
    setRestarting(true)
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      await invoke('daemon_restart')
    } catch {
      /* the poll reports the outcome either way */
    }
    setTimeout(() => setRestarting(false), 4000)
  }

  // The daemon's port and data dir, straight from the shell's own
  // record of the sidecar. Browser dev has no sidecar - no dead rows. Asked
  // again on a reconnect and on focus: a restart can move the port while the
  // window is in the background.
  const [daemonDetail, setDaemonDetail] = useState(null)
  useEffect(() => {
    if (!hasTauri) return
    let cancelled = false
    const ask = async () => {
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        const info = await invoke('daemon_info')
        if (!cancelled && info?.url) setDaemonDetail(info)
      } catch {
        /* the row simply stays absent */
      }
    }
    ask()
    return () => {
      cancelled = true
    }
  }, [connection.state, focusTick])

  const [localActive, setActive] = useState(() => sections[0]?.id ?? 'appearance')
  const active = embeddedSection ?? localActive
  // A tab is a page: every section of the active section's group shows on it.
  const pageOf = (id) => sections.find((section) => section.id === id)?.group
  const page = pageOf(active)
  const off = (id) => !!query || pageOf(id) !== page
  // Where a link to a section lands: the top of its page, or the section itself.
  const landing = (id) => (sections.find((section) => section.group === pageOf(id))?.id === id ? null : id)
  const phone = usePhoneLayout()
  const [compact, setCompact] = useState(phone)
  const [categoryOpen, setCategoryOpen] = useState(false)
  const [query, setQuery] = useState('')
  const backToDirectory = () => {
    if (query) {
      setQuery('')
      return
    }
    if (categoryOpen) {
      focusNext.current = page
      setCategoryOpen(false)
      setFlash(null)
      menus.close()
      return
    }
    onClose?.()
  }
  // On a wide window every tab is beside the page, so back means out.
  const closeSettings = (event) => (phone ? backToDirectory() : dismissSurface(event, onClose))
  const inSection = categoryOpen || query !== ''
  useBack(!embedded && inSection, backToDirectory)
  useEscLayer(!embedded && phone && inSection, backToDirectory)
  const [shortcutQuery, setShortcutQuery] = useState('')
  const [flash, setFlash] = useState(null)
  // Appearance and Sidebar share a page and the save-failed line: it is drawn
  // under whichever of the two was last in use.
  const [noteAt, setNoteAt] = useState('appearance')
  // The project waiting on a "remove?" answer. Removing one keeps its chats
  // and never touches the folder, but there is no undo, so the chip arms the
  // row first. row-confirm.js owns the rule (one armed row at a time, no id,
  // no arming) so this list and the sidebar cannot drift apart.
  const [armedProject, setArmedProject] = useState(null)
  const [removingProject, setRemovingProject] = useState(null)
  const [projectError, setProjectError] = useState(null)
  const confirmProjectRemoval = async (id) => {
    if (removingProject != null) return
    setArmedProject(clearRow())
    setRemovingProject(id)
    setProjectError(null)
    panelRef.current?.focus({ preventScroll: true })
    try {
      await removeProject(id)
    } catch (err) {
      setProjectError(errorCopy(err))
    } finally {
      setRemovingProject(null)
    }
  }
  // The browser's own answers to "what is kept here": its store already holds
  // the bookmarks, the reading record and the download ledger on this
  // computer, so the section reads that store rather than a second copy. The
  // armed row is the same rule as the project's (one press to ask, one to
  // act), and the note carries the store's own words when an action finishes.
  const browserStore = useSyncExternalStore(subscribeBrowser, getBrowserState)
  // Whether this build can update itself, so the search drops a row it hides.
  const updates = useSyncExternalStore(subscribeUpdates, updateState)
  const [armedBrowser, setArmedBrowser] = useState(null)
  const [browserNote, setBrowserNote] = useState(null)
  // The browser's own settings (the daemon keeps them; browser-prefs.js
  // shares them with the open browser), and whether this build's shell can
  // clear the profile's data (Windows today: it answers `clear_site`).
  const browserPrefs = useBrowserPrefs()
  const [profileClearable, setProfileClearable] = useState(false)
  const [clearingData, setClearingData] = useState(false)
  // Ad and tracker blocking (browser-adblock.js): the daemon's state on this
  // computer. Its rows show only where the browser here can block.
  const [adblock, setAdblockStatus] = useState(null)
  const [choosingLists, setChoosingLists] = useState(false)
  // Importing from another browser (browser-import.js): its dialog.
  const [importingBrowser, setImportingBrowser] = useState(false)
  const [siteDraft, setSiteDraft] = useState('')
  const adblockShown = hasTauri && !isMobile && adblock?.supported === true
  useEffect(() => {
    if (!hasTauri || isMobile) return undefined
    let live = true
    loadBrowserPrefs(browserCall)
    loadAdblock(browserCall)
      .then((status) => {
        if (live) setAdblockStatus(status)
      })
      .catch(() => {
        /* the rows stay absent */
      })
    callShell('browser_features').then((features) => {
      if (live) setProfileClearable(Boolean(features?.clear_site))
    })
    return () => {
      live = false
    }
  }, [])
  // While a picked list downloads, look again every few seconds so the line
  // under the toggle moves on by itself.
  const adblockUpdating = adblock?.state === 'updating'
  useEffect(() => {
    if (!adblockUpdating) return undefined
    const timer = setInterval(() => {
      loadAdblock(browserCall)
        .then(setAdblockStatus)
        .catch(() => {})
    }, 3000)
    return () => clearInterval(timer)
  }, [adblockUpdating])
  const toggleAdblock = () => {
    setBrowserNote(null)
    setAdblock(browserCall, { on: !adblock.on })
      .then(setAdblockStatus)
      .catch((err) => setBrowserNote(errorCopy(err)))
  }
  const allowAdsOn = (site, allow) => {
    setBrowserNote(null)
    setAdblockSite(browserCall, site, allow)
      .then((status) => {
        setAdblockStatus(status)
        if (allow) setSiteDraft('')
      })
      .catch((err) => setBrowserNote(errorCopy(err)))
  }
  const draftSite = siteOf(siteDraft)
  const pickedLists = adblock?.lists?.filter((l) => l.picked).length ?? 0
  const allowedSites = adblock?.sites?.length ?? 0
  const adblockSummary = `${pickedLists} ${pickedLists === 1 ? 'list' : 'lists'} picked, ${allowedSites} ${allowedSites === 1 ? 'site' : 'sites'} allowed.`
  const searchEngine = browserSetting(browserPrefs.settings, 'search')
  const barEverywhere = browserSetting(browserPrefs.settings, 'bookmarks_bar')
  const agentTabs = browserSetting(browserPrefs.settings, 'agent_tabs')
  const browserStartup = browserSetting(browserPrefs.settings, 'startup')
  // Shown at once; a write the daemon refuses goes back and says why.
  const changeBrowserSetting = (key, value) => {
    setBrowserNote(null)
    setBrowserPref(browserCall, key, value).catch((err) => setBrowserNote(errorCopy(err)))
  }
  // The sites' remembered answers (the permission bar's "Remember for this
  // site"): Reset and the site asks again.
  const sitePermissions = permissionRows(browserPrefs.permissions)
  const resetSitePermission = (p) => {
    setBrowserNote(null)
    setSitePermission(browserCall, p.origin, p.kind, null).catch((err) => setBrowserNote(errorCopy(err)))
  }
  const bookmarkCount = browserStore.bookmarks.length
  const historyCount = browserStore.history.length
  const downloadCount = (browserStore.downloads ?? []).length
  const lastDownload = (browserStore.downloads ?? []).find((d) => d.path) ?? null
  // Clearing reads the store's own functions: the reading record has one
  // clear (its own), and a bookmark is removed by the same call the bar's
  // editor uses, so neither rule is restated here.
  const clearTheHistory = () => {
    setArmedBrowser(clearRow())
    // This window's record goes at once; the daemon's (which ranks the new
    // tab page's shortcuts) with it, and a refusal is said.
    clearHistory()
      .then(() => setBrowserNote('History cleared.'))
      .catch((err) => setBrowserNote(errorCopy(err)))
  }
  const clearTheBookmarks = () => {
    for (const mark of getBrowserState().bookmarks) removeBookmark(mark.id)
    setArmedBrowser(clearRow())
    setBrowserNote('Bookmarks cleared.')
  }
  // The shell's own call, the one the pane's download row makes: it reveals a
  // downloaded file in its folder. A download is not cleared from here, so the
  // row only shows the newest one where it already is.
  const showLastDownload = () => {
    if (!lastDownload) return
    callShell('browser_reveal', { path: lastDownload.path })
  }
  const panelRef = useRef(null)
  const viewRef = useRef(null)
  const directoryRef = useRef(null)
  const focusNext = useRef(null)
  const searchRef = useRef(null)
  useLayoutEffect(() => {
    if (phone) {
      setCompact(true)
      return
    }
    if (!viewRef.current) return
    const view = viewRef.current
    const measure = () => setCompact(view.clientWidth < (embedded ? COMPACT_PAGE_WIDTH : COMPACT_WIDTH))
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(view)
    return () => observer.disconnect()
  }, [phone, embedded])
  const directoryOpen = !embedded && compact && !categoryOpen && !query
  // A page is headed by its tab's name. Its first section does that where the
  // two share the name.
  const pageLabel = categories.find((category) => category.id === page)?.label
  const firstSection = sections.find((section) => section.group === page)

  // The rows whose list is daemon data are built by the module from these same
  // arrays (settings-search.js), so a seventh harness or a freshly archived
  // chat is searchable without an edit here or there.
  // The installed plugins that declare settings (Settings > Plugins), as the
  // search reads them.
  const pluginSettingsRecords = usePlugins()?.settingsPlugins
  const pluginSettingsList = useMemo(
    () =>
      (pluginSettingsRecords ?? []).map((r) => ({
        id: r.plugin.id,
        name: r.name,
        settings: r.ui.settings,
      })),
    [pluginSettingsRecords],
  )
  const index = useMemo(
    () => [
      ...SETTINGS_ENTRIES,
      ...dynamicEntries({
        harnesses: harnessList,
        mcpServers,
        archived: archivedRows,
        chats,
        connections: modelSources,
        plugins: pluginSettingsList,
      }),
    ],
    [harnessList, mcpServers, archivedRows, chats, modelSources, pluginSettingsList],
  )

  // A row that is not on screen (no model catalog, no tray, browser dev)
  // must not answer the search: a result that lands nowhere is dead UI.
  const absent = useMemo(() => {
    const keys = new Set()
    if (!models.length) keys.add('new-tasks-model')
    if (web || isMobile) keys.add('models-connect')
    if (!effortTiers.length) keys.add('new-tasks-effort')
    if (!permissionWords.length) keys.add('new-tasks-permission')
    if (autoStart == null) keys.add('startup-launch')
    if (!tray?.available) keys.add('startup-tray')
    if (!above) keys.add('startup-above')
    if (!daemonDetail?.url || web || isMobile) keys.add('daemon-address')
    if (!hasTauri || web || isMobile) keys.add('daemon-restart')
    if (!onReplay || web || isMobile) keys.add('install-first-run')
    // The connect row renders only while nothing is connected and only where
    // the shell can offer the form; the stale-key row only while there is a
    // stale key to clear.
    if (!onManualConnect || connection.state === 'connected' || web || isMobile) keys.add('daemon-connect')
    if (!(kb?.staleBindings?.length > 0)) keys.add('keyboard-stale')
    // "Reset every shortcut" is in the bar only while some key has been
    // changed with the defaults gone, there is nothing to reset.
    if (!(Object.keys(kb?.overrides ?? {}).length > 0)) keys.add('keyboard-reset')
    // The browser's settings live where there is a browser; clearing its
    // profile needs a shell that can.
    if (!hasTauri || isMobile) {
      keys.add('browser-search')
      keys.add('browser-bookmarks-bar')
      keys.add('browser-permissions')
      keys.add('browser-startup')
      keys.add('browser-import')
      keys.add('browser-agent-tabs')
    }
    if (!profileClearable) keys.add('browser-clear-data')
    // Ad blocking is drawn only where the browser here says it can block.
    if (!adblockShown) {
      keys.add('browser-adblock')
      keys.add('browser-adblock-lists')
      keys.add('browser-adblock-sites')
    }
    // The Browser key group is listed only where there is a browser.
    if (!BROWSER_KEYS) for (const a of [...BROWSER_ACTIONS, ...ISLAND_ACTIONS]) keys.add(`keyboard-${a.id}`)
    if (isMobile || !hasTauri) {
      keys.add('install-updates')
      keys.add('install-updates-auto')
    }
    if (!playUpdates) keys.add('install-updates-play')
    // A build that cannot update itself hides the automatic-look row.
    if (!updates.enabled) keys.add('install-updates-auto')
    return keys
  }, [models, effortTiers, permissionWords, autoStart, tray, above, daemonDetail, onManualConnect, onReplay, connection.state, kb, profileClearable, adblockShown, updates.enabled, web])

  // What the rail says about a tab before it is opened: only things that want
  // a look, never a count of what is fine.
  const appUpdates = harnessList.filter((h) => h.available && h.update_available === true).length
  const keysMissing = (mcpServers ?? []).filter((p) => p.enabled && p.needs_key && !p.has_key).length
  const notes = {
    ...(appUpdates > 0 && { integrations: { tone: 'news', text: `${appUpdates} ${appUpdates === 1 ? 'update' : 'updates'}` } }),
    ...(keysMissing > 0 && { extensions: { text: keysMissing === 1 ? 'Needs a key' : 'Need keys' } }),
    ...(connection.state === 'error' ? { support: { text: 'Not connected' } }
      : updates.available && { support: { tone: 'news', text: 'Update ready' } }),
  }

  const searchable = useMemo(
    () => index.filter((e) => sectionIds.has(e.section) && !absent.has(e.key)),
    [index, absent, sectionIds],
  )
  const results = useMemo(() => searchSettings(query, searchable), [query, searchable])
  const shown = results.slice(0, MAX_RESULTS)

  // The Keyboard tab's own filter: an action answers by its name, its
  // group, and both spellings of its key, and the row being rebound stays
  // on screen while its old keys stop matching.
  const keyboardFilter = shortcutQuery.trim().toLowerCase()
  // An action with no key is listed when it is asked for: by the filter, by a
  // link to it, or by the button under the list.
  const [showKeyless, setShowKeyless] = useState(false)
  const linkedKey = typeof flash === 'string' && flash.startsWith('keyboard-') ? flash.slice('keyboard-'.length) : null
  const keylessCount = shownActions(BROWSER_KEYS).filter((a) => !kb?.bindings?.[a.id]).length
  const keyboardGroups = useMemo(() => {
    const words = keyboardFilter.split(/\s+/).filter(Boolean)
    return GROUPS.map((group) => ({
      ...group,
      actions: shownActions(BROWSER_KEYS).filter((a) => {
        if (a.group !== group.id) return false
        const combo = kb?.bindings?.[a.id] ?? null
        if (capturing === a.id) return true
        if (!words.length) {
          return Boolean(combo) || showKeyless || linkedKey === a.id || isOverridden(kb?.overrides ?? {}, a.id)
        }
        const hay = [
          a.label,
          group.label,
          combo ? comboLabel(combo, isMac) : '',
          combo ?? '',
          combo ? '' : 'no key unbound',
        ]
          .join(' ')
          .toLowerCase()
        return words.every((word) => hay.includes(word))
      }),
    })).filter((group) => group.actions.length > 0)
  }, [keyboardFilter, kb, capturing, showKeyless, linkedKey])
  const shortcutCount = keyboardGroups.reduce((sum, group) => sum + group.actions.length, 0)

  const selectSection = (id, key = null) => {
    if (!sectionIds.has(id)) return
    if (embedded) onSelectEmbeddedSection?.({ section: id, key })
    else setActive(id)
    setCategoryOpen(true)
    setQuery('')
    setShortcutQuery('')
    menus.close()
    setArmedProject(clearRow())
    setArmedBrowser(clearRow())
    setConfirmSignOut(false)
    setConfirmDisconnect(false)
    setStartupNote(null)
    setFlash(key ?? landing(id))
    if (typeof key === 'string' && key.startsWith('harness-')) {
      setSelectedAppTarget({ id: key.slice('harness-'.length), nonce: Date.now() })
    }
  }

  useEffect(() => {
    if (!target?.section || !sectionIds.has(target.section)) return
    if (embedded) {
      setFlash(target.key ?? landing(target.section))
      if (target.key?.startsWith('harness-')) {
        setSelectedAppTarget({ id: target.key.slice('harness-'.length), nonce: Date.now() })
      }
    } else {
      focusNext.current = 'panel'
      selectSection(target.section, target.key ?? null)
    }
  }, [target, sectionIds, embedded])

  const openResult = (entry) => {
    focusNext.current = 'panel'
    selectSection(entry.section, entry.key)
  }

  useLayoutEffect(() => {
    if (panelRef.current) panelRef.current.scrollTop = 0
  }, [active, query, directoryOpen])

  useLayoutEffect(() => {
    const next = focusNext.current
    if (!next) return
    focusNext.current = null
    const destination = next === 'panel' ? panelRef.current
      : next === 'search' ? searchRef.current
      : directoryRef.current?.querySelector(`[data-category="${CSS.escape(next)}"]`)
    destination?.focus({ preventScroll: true })
  }, [active, query, directoryOpen, categoryOpen, flash, target])

  useLayoutEffect(() => {
    const panel = panelRef.current
    if (!panel) return
    if (!flash || query || directoryOpen) return
    const land = () => {
      const match = panel.querySelector(`[data-stg="${CSS.escape(flash)}"]`)
      if (!match || match.closest('[hidden]')) return null
      openFolds(match)
      match.classList.add('stg-found')
      const anchor = match.matches('.stg-section')
        ? match.querySelector('.stg-title') ?? match
        : focusables(match)[0] ?? match
      const wasFocusable = anchor.matches('button, a[href], input, [tabindex]')
      if (!wasFocusable) anchor.tabIndex = -1
      anchor.focus({ preventScroll: true })
      if (match.matches('.stg-section')) match.scrollIntoView({ block: 'start', inline: 'nearest' })
      else anchor.scrollIntoView({ block: 'nearest', inline: 'nearest' })
      return () => {
        match.classList.remove('stg-found')
        if (!wasFocusable) anchor.removeAttribute('tabindex')
      }
    }
    let leave = land()
    if (leave) return leave
    // A page still loading draws the row later. Land then, unless the person
    // has gone on to something else.
    const drawn = new MutationObserver(() => {
      leave = land()
      if (leave) stop()
    })
    const stop = () => {
      drawn.disconnect()
      for (const type of ['pointerdown', 'keydown']) window.removeEventListener(type, stop, true)
    }
    drawn.observe(panel, { childList: true, subtree: true })
    for (const type of ['pointerdown', 'keydown']) window.addEventListener(type, stop, true)
    return () => {
      stop()
      leave?.()
    }
  }, [flash, active, query, directoryOpen, target])

  // "/" reaches the settings search from anywhere in the window, except
  // from a field that is already typing and while a key is being bound.
  useEffect(() => {
    if (embedded) return
    const onKey = (e) => {
      if (e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return
      if (capturing || pickerOpen || deleting || about) return
      const target = e.target
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))
      ) {
        return
      }
      e.preventDefault()
      if (compact && categoryOpen) {
        focusNext.current = 'search'
        setCategoryOpen(false)
        menus.close()
        setFlash(null)
      } else {
        searchRef.current?.focus()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [capturing, pickerOpen, deleting, about, compact, categoryOpen, embedded])

  return (
    <div ref={viewRef} className={`settings${embedded ? ' settings--embedded' : ''}${compact ? ' settings--compact' : ''}`}>
      {!embedded && <aside className="stg-side" hidden={compact && categoryOpen && !query}>
        <header className="stg-side-head">
          {onClose && (
            <button type="button" className="stg-back stg-close" onClick={closeSettings}
              aria-label={phone && query ? 'Clear the search' : 'Close settings'} title={phone ? undefined : 'Back to RMA (Esc)'}>
              <CaretLeft size={phone ? 20 : 16} weight={phone ? 'regular' : 'bold'} aria-hidden="true" />
            </button>
          )}
          <h1 className="stg-side-title">Settings</h1>
        </header>
        <div className="stg-search" onClick={() => searchRef.current?.focus()}>
          <MagnifyingGlass size={14} className="stg-search-icon" aria-hidden="true" />
          <input
            ref={searchRef}
            data-dialog-initial={phone ? undefined : ''}
            type="search"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value)
              setFlash(null)
            }}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return
              if (e.key === 'Escape') {
                // Clear first, leave the field second. The window's own Escape
                // layer closes Settings; stopping the event here is what keeps
                // a clear from also closing the pane behind it.
                e.preventDefault()
                e.stopPropagation()
                if (query) setQuery('')
                else e.currentTarget.blur()
                return
              }
              // Down hands the keyboard to the rows (they are buttons, and a
              // focused row answers its own Enter); every other arrow, Home and
              // End stay the field's, for the caret.
              if (e.key === 'ArrowDown' && shown.length) {
                e.preventDefault()
                panelRef.current?.querySelector('.stg-result')?.focus()
                return
              }
              if (e.key === 'Enter') {
                // The same opener the rows call, through the one rule that
                // decides which row Enter means - so a click and a keystroke
                // cannot land in different places.
                const entry = resultToOpen(shown)
                if (!entry) return
                e.preventDefault()
                openResult(entry)
              }
            }}
            placeholder="Search settings"
            aria-label="Search settings"
            spellCheck={false}
          />
          {query ? (
            <SearchResetButton label="Clear the search" onClear={() => setQuery('')} inputRef={searchRef} />
          ) : !compact ? <kbd className="stg-search-key" aria-hidden="true">/</kbd> : null}
        </div>
        <SettingsCategoryNav
          directoryRef={directoryRef}
          categories={categories}
          categoryIcons={CATEGORY_ICONS}
          active={page}
          compact={compact}
          query={query}
          focusNext={focusNext}
          selectSection={selectSection}
          notes={notes}
        />
      </aside>}
      <div className="panel stg-panel" ref={panelRef} tabIndex={-1} role="region" aria-label="Settings content" hidden={directoryOpen}>
        <div className={`stg-content${!off('harnesses') ? ' stg-content--wide' : ''}`} data-browsing={categoryOpen || undefined}>
          {!embedded && !query && (
            <SettingsCategoryHeader
              compact={compact}
              label={pageLabel}
              backToDirectory={backToDirectory}
            />
          )}
          {!query && firstSection?.label !== pageLabel && <h2 className="stg-page-title">{pageLabel}</h2>}
        <SettingsSearchResults
          query={query}
          results={results}
          shown={shown}
          onClear={() => {
            setQuery('')
            searchRef.current?.focus()
          }}
          openResult={openResult}
        />

        <section
          className="stg-section"
          id="stg-new-tasks"
          aria-labelledby="stg-title-new-tasks"
          data-stg="new-tasks"
          hidden={off('new-tasks')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-new-tasks">New chat defaults</h2>
            <p className="stg-lead">What a new chat starts with. You can still change it before your first message.</p>
          </header>
          {machineControl}
          <div className="pn-list pn-list--tight">
              <div className="pn-row" data-stg="new-tasks-harness">
                <div>
                  <div className="pn-name">App</div>
                  <div className="pn-detail">Which coding app runs the chat.</div>
                </div>
                <button
                  type="button"
                  className="pn-btn"
                  data-unset={!defaultHarness || undefined}
                  {...menus.trigger('harness')}
                >
                  {defaultHarness?.name ?? 'No app installed'}
                  <CaretDown size={12} aria-hidden="true" />
                </button>
                {menus.isOpen('harness') && (
                  <PickerMenu
                    label="App"
                    searchPlaceholder="Search apps"
                    items={available.map((h) => ({ id: h.id, name: h.name, tag: appTag(h.id) }))}
                    groups={null}
                    selectedId={defaultHarness?.id ?? ''}
                    onChoose={(id) => set({ harness: id, model: null })}
                    {...menus.menu}
                  />
                )}
              </div>
              {models.length > 0 && (
                <div className="pn-row" data-stg="new-tasks-model">
                  <div>
                    <div className="pn-name">Model</div>
                    <div className="pn-detail">
                      {resolvedModelName ? `Currently uses ${resolvedModelName}.` : 'Which model answers in the chat.'}
                    </div>
                  </div>
                  <button
                    type="button"
                    className="pn-btn stg-model-choice"
                    {...menus.trigger('model')}
                  >
                    {defaultModelMaker && <ModelMark maker={defaultModelMaker} size={14} />}
                    {defaults.model && models.some((m) => m.model === defaults.model)
                      ? modelDisplayName(models, defaults.model, defaultHarness?.id)
                      : 'App default'}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                  {menus.isOpen('model') && (
                    <PickerMenu
                      label="Model"
                      searchPlaceholder="Search models"
                      compact
                      items={models.map((m) => ({
                        id: m.model,
                        name: prettyModelName(m.display_name ?? m.model, defaultHarness?.id),
                        resolved_model: m.resolved_model,
                      }))}
                      groups={null}
                      selectedId={defaults.model ?? ''}
                      onChoose={(id) => set({ model: id })}
                      {...menus.menu}
                      renderIcon={(m) => (
                        <ModelMark maker={modelMaker(defaultHarness?.id, m.id, m.resolved_model)} size={14} />
                      )}
                      footer={
                        NATIVE_SETTINGS_HARNESSES.has(defaultHarness?.id) ? (
                          <button
                            type="button"
                            onClick={() => {
                              menus.close()
                              selectSection('harnesses', `harness-${defaultHarness.id}`)
                            }}
                          >
                            Manage providers &amp; models…
                          </button>
                        ) :
                        <button
                          type="button"
                          onClick={() => {
                            menus.close()
                            selectSection('models')
                          }}
                        >
                          Manage models…
                        </button>
                      }
                    />
                  )}
                </div>
              )}
              {effortTiers.length > 0 && (
                <div className="pn-row" data-stg="new-tasks-effort">
                  <div>
                    <div className="pn-name">Effort</div>
                    <div className="pn-detail">How much reasoning the model does before answering.</div>
                  </div>
                  <button
                    type="button"
                    className="pn-btn"
                    {...menus.trigger('effort')}
                  >
                    {chosenEffort ?? 'App default'}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                  {menus.isOpen('effort') && (
                    <PickerMenu
                      label="Effort"
                      searchPlaceholder="Search efforts"
                      items={effortTiers.map((t) => ({ id: t, name: t }))}
                      groups={null}
                      selectedId={chosenEffort ?? ''}
                      onChoose={(id) =>
                        set({ efforts: { ...defaults.efforts, [defaultHarness.id]: id } })
                      }
                      {...menus.menu}
                    />
                  )}
                </div>
              )}
              {permissionItems.length > 0 && (
                <div className="pn-row" data-stg="new-tasks-permission">
                  <div>
                    <div className="pn-name">Permission</div>
                    <div className="pn-detail">
                      When the app must ask before taking an action.
                    </div>
                  </div>
                  <button
                    type="button"
                    className="pn-btn"
                    {...menus.trigger('permission')}
                  >
                    {chosenPermissionOption?.name ?? 'App default'}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                  {menus.isOpen('permission') && (
                    <PickerMenu
                      label="Permission"
                      wide
                      hideSearch
                      items={permissionItems}
                      groups={null}
                      selectedId={chosenPermission ?? ''}
                      onChoose={(id) =>
                        set({ permissions: { ...defaults.permissions, [defaultHarness.id]: id } })
                      }
                      {...menus.menu}
                      renderSubline={(item) =>
                        item.id === defaultPermission ? (
                          <span className="nc-item-sub">
                            {defaultHarness?.name} runs this by default
                          </span>
                        ) : null
                      }
                    />
                  )}
                </div>
              )}
            </div>
          </section>

        <section
          className="stg-section"
          id="stg-appearance"
          onFocusCapture={() => setNoteAt('appearance')}
          aria-labelledby="stg-title-appearance"
          data-stg="appearance"
          hidden={off('appearance')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-appearance">Appearance</h2>
            <p className="stg-lead">How RMA looks on this device.</p>
          </header>
          <div className="pn-list pn-list--tight">
            <AppearanceSetting value={prefs.appearance} onChange={(appearance) => {
              if (setPref({ appearance })) applyAppearance(document, appearance)
            }} />
            <div className="pn-row" data-stg="appearance-density">
              <div>
                <div className="pn-name">Density</div>
                <div className="pn-detail">
                  How close rows sit in lists and the sidebar. Chats keep their spacing.
                </div>
              </div>
              <Segmented
                label="Density"
                value={prefs.density === 'compact' ? 'compact' : 'comfortable'}
                options={DENSITIES}
                onChange={(value) => {
                  // The same rule as the two toggles below: the document
                  // follows a preference that was actually kept.
                  if (!setPref({ density: value })) return
                  applyDensity(document, value)
                }}
              />
            </div>
            <div className="pn-row" data-stg="appearance-motion">
              <div>
                <div className="pn-name">Reduce motion</div>
                <div className="pn-detail">Turns off decorative motion and picker transitions.</div>
              </div>
              <Toggle checked={prefs.reduce_motion} onChange={toggleReduce} label="Reduce motion" />
            </div>
            <div className="pn-row" data-stg="appearance-privacy">
              <div>
                <div className="pn-name">Privacy mode</div>
                <div className="pn-detail">
                  For recordings and streams: blurs chat titles, projects, paths, device names, your
                  email and the transcript. What you type stays readable.
                </div>
              </div>
              <Toggle checked={prefs.privacy_mode} onChange={togglePrivacy} label="Privacy mode" />
            </div>
          </div>
          {/* The same line as the Startup rows', where a preference's own press
              happens: the storage can refuse a write on this tab too, and a
              sentence on another tab would be no sentence at all. */}
          {startupNote && noteAt !== 'sidebar' && (
            <p className="pn-error" role="status">
              {startupNote}
            </p>
          )}
          {extraAppearance}
        </section>

        <section
          className="stg-section"
          id="stg-sidebar"
          onFocusCapture={() => setNoteAt('sidebar')}
          aria-labelledby="stg-title-sidebar"
          data-stg="sidebar"
          hidden={off('sidebar')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-sidebar">Sidebar</h2>
            <p className="stg-lead">What the sidebar shows and how its search works.</p>
          </header>
          <div className="pn-list pn-list--tight">
            <SidebarSearchSetting mode={prefs.sidebar_search} onChange={(mode) => {
              if (setPref({ sidebar_search: mode })) onSidebarSearchChange?.(mode)
            }} />
          </div>
          <SidebarShortcutsSetting tools={prefs.sidebar_tools} web={web} onChange={tools => {
            if (!setPref({ sidebar_tools: tools })) return false
            onSidebarToolsChange?.(tools)
            return true
          }} />
          {startupNote && noteAt === 'sidebar' && (
            <p className="pn-error" role="status">
              {startupNote}
            </p>
          )}
        </section>

        <section
          className="stg-section"
          id="stg-startup"
          aria-labelledby="stg-title-startup"
          data-stg="startup"
          hidden={off('startup')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-startup">Startup</h2>
            <p className="stg-lead">
              {web || isMobile
                ? 'Choose what opens when you return to RMA.'
                : 'Choose what opens and what happens when you close the window.'}
            </p>
          </header>
            <div className="pn-list pn-list--tight">
              <div className="pn-row" data-stg="startup-reopen">
                <div>
                  <div className="pn-name">Start with</div>
                  <div className="pn-detail">What you see when RMA opens.</div>
                </div>
                <Segmented
                  label="Start with"
                  value={prefs.startup_view === 'last' ? 'last' : 'new'}
                  options={START_VIEWS}
                  onChange={(id) => setPref({ startup_view: id })}
                />
              </div>
              {autoStart != null && (
                <div className="pn-row" data-stg="startup-launch">
                  <div>
                    <div className="pn-name">Launch at login</div>
                    <div className="pn-detail">
                      Starts RMA when you sign in to this computer.
                      {autoStartAt ? ` Checked at ${checkedAt(autoStartAt)}.` : ''}
                    </div>
                  </div>
                  <Toggle checked={autoStart} onChange={toggleAutoStart} label="Launch at login" />
                </div>
              )}
              {tray?.available && (
                <div className="pn-row" data-stg="startup-tray">
                  <div>
                    <div className="pn-name">Keep running in the tray</div>
                    <div className="pn-detail">
                      {tray.machine
                        ? 'Closing the window leaves RMA running, so your other devices can still reach this one. Quit from the tray icon.'
                        : 'Closing the window leaves RMA running, so chats here keep going. Quit from the tray icon.'}
                    </div>
                  </div>
                  <Toggle
                    checked={tray.keep_running}
                    onChange={toggleTray}
                    label="Keep running in the tray"
                  />
                </div>
              )}
              {above && (
                <div className="pn-row" data-stg="startup-above">
                  <div>
                    <div className="pn-name">Keep above other windows</div>
                    <div className="pn-detail">
                      The window stays in front of other apps while RMA is open.
                    </div>
                  </div>
                  <Toggle
                    checked={above.keep_above}
                    onChange={toggleAbove}
                    label="Keep above other windows"
                  />
                </div>
              )}
              {/* One line under the startup rows for either failure: a row the
                  shell refused, or a preference the storage refused. */}
              {startupNote && (
                <p className="pn-error" role="status">
                  {startupNote}
                </p>
              )}
            </div>
          </section>

        <section
          className="stg-section"
          id="stg-cloud"
          aria-labelledby="stg-title-cloud"
          data-stg="cloud"
          hidden={embedded || off('cloud')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-cloud">Account</h2>
            <p className="stg-lead">Your moreweb account, and {web ? "this browser's" : isMobile ? "this phone's" : "this computer's"} place in it.</p>
          </header>
          <div className="pn-list pn-list--tight">
            {!inCloud && !web ? <AccountSignIn /> : <div className="pn-row stg-identity" data-stg="cloud-account">
          <UserCircle size={40} weight="light" className="stg-identity-mark" aria-hidden="true" />
          <div>
            <div className="pn-name">
              {inCloud ? (
                cloud.account?.email ? (
                  <>Signed in as <span className="pv">{cloud.account.email}</span></>
                ) : (
                  'Signed in to your moreweb account'
                )
              ) : (
                'Not signed in'
              )}
            </div>
            <div className="pn-detail">
              {inCloud
                ? confirmSignOut
                  ? signOutNote(web ? 'browser' : isMobile ? 'phone' : 'computer', isIOS)
                  : web
                    ? `This browser is ${cloud.device?.name ?? 'here'}.`
                    : isMobile
                      ? `This phone is ${cloud.device?.name ?? 'here'}.`
                      : `This computer is ${cloud.device?.name ?? 'here'}, ${cloud.device?.kind === 'machine' ? 'a machine your other devices can run chats on' : 'a desktop'}.`
                : 'Local chats never need an account.'}
            </div>
          </div>
          {inCloud &&
            (confirmSignOut ? (
              <div className="pn-actions">
                <button type="button" className="pn-btn" onClick={() => setConfirmSignOut(false)}>Cancel</button>
                <button
                  type="button"
                  className="pn-btn"
                  onClick={async () => {
                    setConfirmSignOut(false)
                    await signOutCloud()
                  }}
                >
                  Sign out
                </button>
              </div>
            ) : (
              <button type="button" className="pn-btn" onClick={() => setConfirmSignOut(true)}>
                Sign out
              </button>
            ))}
            </div>}
          </div>
          <SettingsGroup title="Privacy & terms">
            <CloudLegalSettings />
          </SettingsGroup>
        </section>

        <section
          className="stg-section"
          id="stg-harnesses"
          aria-labelledby="stg-title-harnesses"
          data-stg="harnesses"
          hidden={off('harnesses')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-harnesses">Apps</h2>
            <p className="stg-lead">The coding apps RMA can run, their accounts and what each has left.</p>
          </header>
          {machineControl}
          {!off('harnesses') && (
            <AppsManager
              embedded
              tiles={!compact}
              initialDeviceId={web ? machineId : null}
              initialHarnessId={selectedAppTarget?.id ?? null}
              selectionNonce={selectedAppTarget?.nonce ?? 0}
              web={web}
              onOpenModels={() => selectSection('models')}
            />
          )}
          <div className="pn-list pn-list--tight">
            <div className="pn-row" data-stg="sign-in-pages">
              <div>
                <div className="pn-name">Open sign-in pages automatically</div>
                <div className="pn-detail">
                  Adding an account opens your default browser. Off, you choose to open the page or copy its link.
                </div>
              </div>
              <Toggle
                checked={prefs.open_sign_in_pages}
                onChange={() => setPref({ open_sign_in_pages: !prefs.open_sign_in_pages })}
                label="Open sign-in pages automatically"
              />
            </div>
          </div>
          {startupNote && (
            <p className="pn-error" role="status">
              {startupNote}
            </p>
          )}
          {!web && !isMobile && nativeHistory?.sources.length > 0 && (
            <div className="pn-list pn-list--tight" data-stg="native-history">
              {nativeHistory.sources.map((source) => (
                <div className="pn-row" key={source.id}>
                  <div>
                    <div className="pn-name">Show {harnessName(source.app)} history{source.label ? <> · <span className="pv">{source.label}</span></> : null}</div>
                    <div className="pn-detail">{source.supported === false ? 'Only local chat folders are supported.'
                      : 'Shows past and new chats in your sidebar. History stays on this device.'}</div>
                  </div>
                  <Toggle checked={source.enabled} pending={nativeHistory.pending}
                    disabled={source.supported === false} label={'Show ' + harnessName(source.app) + ' history' + (source.label ? ' for ' + source.label : '')}
                    onChange={() => nativeHistory.configure([source.id], !source.enabled)} />
                </div>
              ))}
              {nativeHistory.error && <p className="pn-detail" role="alert">Couldn’t change chat history settings. Try again.</p>}
            </div>
          )}
        </section>

        <section
          className="stg-section"
          id="stg-integration-mode"
          aria-labelledby="stg-title-integration-mode"
          data-stg="integration-mode"
          hidden={off('integration-mode')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-integration-mode">Integration mode</h2>
            <p className="stg-lead">How much RMA adds to your Apps. Switching keeps your plugins, bots and chats.</p>
          </header>
          <div data-stg="integration-mode-selector">
            <IntegrationModeSection
              capabilities={capabilities}
              setIntegrationMode={setIntegrationMode}
            />
          </div>
        </section>

        <section
          className="stg-section"
          id="stg-agents"
          aria-labelledby="stg-title-agents"
          data-stg="agents"
          hidden={off('agents')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-agents">Agent delegation</h2>
            <p className="stg-lead">What a chat&apos;s agent may do with worker chats of its own.</p>
          </header>
          {(!embedded || !off('agents')) && <AgentsSection />}
        </section>

        <section
          className="stg-section"
          id="stg-mcp-servers"
          aria-labelledby="stg-title-mcp-servers"
          data-stg="mcp-servers"
          hidden={off('mcp-servers')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-mcp-servers">MCP servers</h2>
            <p className="stg-lead">Give chats more tools, from a local command or a remote address.</p>
          </header>
          {machineControl}
          <McpServersSection />
        </section>

        <section
          className="stg-section"
          id="stg-plugins"
          aria-labelledby="stg-title-plugins"
          data-stg="plugins"
          hidden={off('plugins')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-plugins">Plugins</h2>
            <p className="stg-lead">
              Each plugin&apos;s own settings. An API key stays on the device running the plugin and is
              never shown again.
            </p>
          </header>
          {pluginsControl ?? <PluginSettings onBrowse={onBrowsePlugins} />}
        </section>

        <SettingsModelsSection
          shown={!off('models')}
          web={web}
          machineId={web || isMobile ? machineId : null}
          headerSlot={machineControl}
          onUseModel={onUseModel}
        />

        {!isMobile && !web && (
          <section
            className="stg-section"
            id="stg-browser"
            aria-labelledby="stg-title-browser"
            data-stg="browser"
            hidden={off('browser')}
          >
            <header className="stg-head">
              <h2 className="stg-title" id="stg-title-browser">Browsing &amp; privacy</h2>
              <p className="stg-lead">
                How the built-in browser searches, restores tabs, blocks trackers, and handles site permissions.
              </p>
            </header>
            {hasTauri && !isMobile && (
              <>
              <SettingsGroup>
                <div className="pn-row" data-stg="browser-search">
                  <div>
                    <div className="pn-name">Search engine</div>
                    <div className="pn-detail">What the address bar searches when you type words, not an address.</div>
                  </div>
                  <button
                    type="button"
                    className="pn-btn"
                    {...menus.trigger('browser-search')}
                  >
                    {SEARCH_ENGINES[searchEngine].name}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                  {menus.isOpen('browser-search') && (
                    <PickerMenu
                      label="Search engine"
                      searchPlaceholder="Search engines"
                      items={Object.entries(SEARCH_ENGINES).map(([id, engine]) => ({ id, name: engine.name }))}
                      groups={null}
                      selectedId={searchEngine}
                      onChoose={(id) => {
                        changeBrowserSetting('search', id)
                        menus.close()
                      }}
                      {...menus.menu}
                    />
                  )}
                </div>
                <div className="pn-row" data-stg="browser-startup">
                  <div>
                    <div className="pn-name">On startup</div>
                    <div className="pn-detail">
                      Your tabs from last time, or a new tab. Private tabs never come back.
                    </div>
                  </div>
                  <button
                    type="button"
                    className="pn-btn"
                    {...menus.trigger('browser-startup')}
                  >
                    {STARTUP_CHOICES.find((c) => c.id === browserStartup)?.name}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                  {menus.isOpen('browser-startup') && (
                    <PickerMenu
                      label="On startup"
                      searchPlaceholder="Search"
                      items={STARTUP_CHOICES}
                      groups={null}
                      selectedId={browserStartup}
                      onChoose={(id) => {
                        changeBrowserSetting('startup', id)
                        menus.close()
                      }}
                      {...menus.menu}
                    />
                  )}
                </div>
                <div className="pn-row" data-stg="browser-bookmarks-bar">
                  <div>
                    <div className="pn-name">Show bookmarks bar</div>
                    <div className="pn-detail">On every page. Off, it shows on the new tab page only.</div>
                  </div>
                  <Toggle
                    checked={barEverywhere}
                    onChange={() => changeBrowserSetting('bookmarks_bar', !barEverywhere)}
                    label="Show bookmarks bar"
                  />
                </div>
                <div className="pn-row" data-stg="browser-import">
                  <div>
                    <div className="pn-name">Import from another browser</div>
                    <div className="pn-detail">
                      Bookmarks and history from Chrome, Edge, Brave, Firefox or Safari on this computer. Only those are
                      read, never sign-ins, passwords or site data.
                    </div>
                  </div>
                  <button
                    type="button"
                    className="pn-btn"
                    onClick={() => {
                      setBrowserNote(null)
                      setImportingBrowser(true)
                    }}
                  >
                    Import…
                  </button>
                </div>
              </SettingsGroup>
              <SettingsGroup title="Privacy">
                <div className="pn-row" data-stg="browser-agent-tabs">
                  <div>
                    <div className="pn-name">Give every chat my tabs and browser tools</div>
                    <div className="pn-detail">
                      Every chat can see your open tabs and use the browser. Off, only chats that already used the
                      browser can. Running chats pick this up shortly.
                    </div>
                  </div>
                  <Toggle
                    checked={agentTabs}
                    onChange={() => changeBrowserSetting('agent_tabs', !agentTabs)}
                    label="Give every chat my tabs and browser tools"
                  />
                </div>
                {adblockShown && (
                  <>
                    <div className="pn-row" data-stg="browser-adblock">
                      <div>
                        <div className="pn-name">Block ads and trackers</div>
                        <div className="pn-detail">{adblockLine(adblock)}</div>
                      </div>
                      <Toggle checked={adblock.on} onChange={toggleAdblock} label="Block ads and trackers" />
                    </div>
                    <SettingsFold title="Filter lists and allowed sites" detail={adblockSummary}>
                    <div className="pn-row" data-stg="browser-adblock-lists">
                      <div>
                        <div className="pn-name">Filter lists</div>
                        <div className="pn-detail">
                          {adblock.lists.some((l) => l.picked)
                            ? adblock.lists
                                .filter((l) => l.picked)
                                .map(listLabel)
                                .join(', ')
                            : `None picked. On offer: ${adblock.lists.map(listLabel).join(', ')}.`}
                        </div>
                      </div>
                      <button type="button" className="pn-btn" onClick={() => setChoosingLists(true)}>
                        Choose…
                      </button>
                    </div>
                    <div className="pn-row pn-row--stack" data-stg="browser-adblock-sites">
                      <div>
                        <div className="pn-name">Sites allowed to show ads</div>
                        <div className="pn-detail">
                          Nothing is blocked on these sites or the pages below them. Your own computer and
                          network are never filtered.
                        </div>
                      </div>
                      {adblock.sites.length > 0 && (
                        <div className="bws-sites">
                          {adblock.sites.map((site) => (
                            <div key={site} className="bws-site">
                              <span className="bws-site-host pv">{site}</span>
                              <button type="button" className="pn-btn" onClick={() => allowAdsOn(site, false)}>
                                Remove
                              </button>
                            </div>
                          ))}
                        </div>
                      )}
                      <form
                        className="bws-add"
                        onSubmit={(e) => {
                          e.preventDefault()
                          if (draftSite) allowAdsOn(draftSite, true)
                        }}
                      >
                        <input
                          type="text"
                          value={siteDraft}
                          onChange={(e) => setSiteDraft(e.target.value)}
                          placeholder="example.com"
                          aria-label="A site to allow ads on"
                          spellCheck={false}
                        />
                        <button type="submit" className="pn-btn" disabled={!draftSite}>
                          Allow
                        </button>
                      </form>
                    </div>
                    </SettingsFold>
                  </>
                )}
                <div className="pn-row pn-row--stack" data-stg="browser-permissions">
                  <div>
                    <div className="pn-name">Site permissions</div>
                    <div className="pn-detail">
                      {sitePermissions.length
                        ? 'What you told sites they may or may not use. Reset and the site asks again.'
                        : 'Sites ask before using your camera, microphone, location and the like. Answers you remember show here.'}
                    </div>
                  </div>
                  {sitePermissions.length > 0 && (
                    <div className="bws-sites">
                      {sitePermissions.map((p) => (
                        <div key={`${p.origin}|${p.kind}`} className="bws-site">
                          <span className="bws-site-host pv">{hostOf(p.origin) || p.origin}</span>
                          <span className="bws-site-kind">
                            {permissionName(p.kind)}: {p.state === 'allow' ? 'allowed' : 'blocked'}
                          </span>
                          <button type="button" className="pn-btn" onClick={() => resetSitePermission(p)}>
                            Reset
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </SettingsGroup>
              </>
            )}
            {browserNote && (
              <p className="stg-note" role="status">
                {browserNote}
              </p>
            )}
            {choosingLists && adblock && (
              <BrowserFilterLists
                status={adblock}
                onClose={() => setChoosingLists(false)}
                onSaved={setAdblockStatus}
              />
            )}
            {importingBrowser && (
              <BrowserImport onClose={() => setImportingBrowser(false)} onImported={setBrowserNote} />
            )}
          </section>
        )}

        {!isMobile && !web && (
          <section
            className="stg-section"
            id="stg-browser-data"
            aria-labelledby="stg-title-browser-data"
            data-stg="browser-data"
            hidden={off('browser-data')}
          >
            <header className="stg-head">
              <h2 className="stg-title" id="stg-title-browser-data">Data &amp; downloads</h2>
              <p className="stg-lead">
                What the built-in browser keeps on this computer. With Cloud on, bookmarks follow your account;
                the rest stays here.
              </p>
            </header>
            <div className="pn-list pn-list--tight">
              <div className="pn-row" data-stg="browser-bookmarks">
                <div>
                  <div className="pn-name">Bookmarks</div>
                  <div className="pn-detail">
                    {bookmarkCount} kept. With this computer in Cloud they follow your
                    account to your other devices.
                  </div>
                </div>
                <span data-stg="browser-bookmarks-clear">
                {rowIsArmed(armedBrowser, 'browser-bookmarks-clear') ? (
                  <button
                    type="button"
                    className="pn-btn pn-btn--danger"
                    onClick={clearTheBookmarks}
                    onBlur={() => setArmedBrowser(clearRow())}
                    onKeyDown={(e) => {
                      if (e.key === 'Escape') {
                        e.preventDefault()
                        setArmedBrowser(clearRow())
                      }
                    }}
                  >
                    Clear them
                  </button>
                ) : (
                  <button
                    type="button"
                    className="pn-btn"
                    disabled={bookmarkCount === 0}
                    title={bookmarkCount === 0 ? 'Nothing is kept yet.' : undefined}
                    onClick={() => setArmedBrowser((current) => armRow(current, 'browser-bookmarks-clear'))}
                  >
                    Clear bookmarks
                  </button>
                )}
                </span>
              </div>
              <div className="pn-row" data-stg="browser-history">
                <div>
                  <div className="pn-name">History</div>
                  <div className="pn-detail">
                    {historyCount} {historyCount === 1 ? 'page' : 'pages'} in history, on this computer
                    only. A private tab is never recorded.
                  </div>
                </div>
                <span data-stg="browser-history-clear">
                {rowIsArmed(armedBrowser, 'browser-history-clear') ? (
                  <button
                    type="button"
                    className="pn-btn pn-btn--danger"
                    onClick={clearTheHistory}
                    onBlur={() => setArmedBrowser(clearRow())}
                    onKeyDown={(e) => {
                      if (e.key === 'Escape') {
                        e.preventDefault()
                        setArmedBrowser(clearRow())
                      }
                    }}
                  >
                    Clear it
                  </button>
                ) : (
                  <button
                    type="button"
                    className="pn-btn"
                    disabled={historyCount === 0}
                    title={historyCount === 0 ? 'Nothing has been read in this window yet.' : undefined}
                    onClick={() => setArmedBrowser((current) => armRow(current, 'browser-history-clear'))}
                  >
                    Clear history
                  </button>
                )}
                </span>
              </div>
              <div className="pn-row" data-stg="browser-profile">
                <div>
                  <div className="pn-name">Cookies and site data</div>
                  {/* No button: the shell clears site data for the tab you are
                      on, so this is a fact about where it lives rather than an
                      action that would do nothing from here. */}
                  <div className="pn-detail">
                    Shared by every tab on this computer. Clear one site from the
                    browser's own menu{profileClearable ? ', or every site with Clear browsing data below' : ''}.
                  </div>
                </div>
              </div>
              <div className="pn-row" data-stg="browser-downloads">
                <div>
                  <div className="pn-name">Downloads</div>
                  <div className="pn-detail">
                    {downloadCount} file{downloadCount === 1 ? '' : 's'} the tabs saved, in your
                    Downloads folder. The browser lists them on its own Downloads page.
                  </div>
                </div>
                <span data-stg="browser-downloads-open">
                <button
                  type="button"
                  className="pn-btn"
                  disabled={!lastDownload}
                  title={lastDownload ? lastDownload.path : 'No download has finished yet.'}
                  onClick={showLastDownload}
                >
                  Show the last one
                </button>
                </span>
              </div>
              {/* Every site at once: the shell clears the shared profile
                  whole, so this shows only where the shell says it can. */}
              {profileClearable && (
                <div className="pn-row" data-stg="browser-clear-data">
                  <div>
                    <div className="pn-name">Clear browsing data</div>
                    <div className="pn-detail">
                      History over a time range, and every site's cookies, site data and cached files.
                    </div>
                  </div>
                  <button type="button" className="pn-btn" onClick={() => setClearingData(true)}>
                    Clear…
                  </button>
                </div>
              )}
            </div>
            {browserNote && (
              <p className="stg-note" role="status">
                {browserNote}
              </p>
            )}
            {clearingData && (
              <BrowserClearData
                onClose={() => setClearingData(false)}
                onCleared={() => setBrowserNote('Browsing data cleared.')}
              />
            )}
          </section>
        )}

        <section
          className="stg-section"
          id="stg-confirmations"
          aria-labelledby="stg-title-confirmations"
          data-stg="confirmations"
          hidden={off('confirmations')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-confirmations">Projects</h2>
            <p className="stg-lead">Manage the folders that organize your chats and what happens when chats move.</p>
          </header>
          <SettingsGroup data-stg="new-tasks-projects">
              {projectError && <p className="pn-error stg-project-error" role="alert">{projectError}</p>}
              {projectsList.length ? projectsList.map((p) => {
                const name = projectName(p)
                const armed = rowIsArmed(armedProject, p.id)
                return (
                  <div
                    className="pn-row"
                    key={p.id}
                    onBlur={(e) => {
                      if (armed && e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) {
                        setArmedProject(clearRow())
                      }
                    }}
                    onKeyDown={(e) => {
                      if (armed && e.key === 'Escape') {
                        e.preventDefault()
                        setArmedProject(clearRow())
                        e.currentTarget.querySelector('[data-project-remove]')?.focus()
                      }
                    }}
                  >
                    <div>
                      <div className="pn-name pv">{name}</div>
                      <div className="pn-detail">
                        {armed
                          ? 'The project goes; its chats move to Chats and the folder on disk is never touched.'
                          : <span className="pv">{p.folders[0]}</span>}
                      </div>
                    </div>
                    <div className="pn-actions">
                      <button
                        type="button"
                        className="pn-btn"
                        data-project-remove
                        disabled={removingProject != null}
                        aria-label={armed ? 'Keep project' : privacy ? 'Remove project' : `Remove project ${name}`}
                        onClick={() => setArmedProject((current) => armed ? clearRow() : armRow(current, p.id))}
                      >
                        {armed ? 'Keep' : removingProject === p.id ? 'Removing…' : 'Remove'}
                      </button>
                      {armed && (
                        <button
                          type="button"
                          className="pn-btn pn-btn--danger"
                          aria-label={privacy ? 'Remove this project' : `Remove the project ${name}`}
                          onClick={() => confirmProjectRemoval(p.id)}
                        >
                          Remove it
                        </button>
                      )}
                    </div>
                  </div>
                )
              }) : (
                <div className="pn-row">
                  <div>
                    <div className="pn-name">No projects yet</div>
                    <div className="pn-detail">Add a folder to organize chats by project.</div>
                  </div>
                  {onAddProject && <button type="button" className="pn-btn" onClick={onAddProject}>Add project</button>}
                </div>
              )}
          </SettingsGroup>
          <SettingsGroup>
            <div className="pn-row" data-stg="confirmations-move">
              <div>
                <div className="pn-name">Ask before moving a chat</div>
                <div className="pn-detail">
                  Says which folder the agent works in next before a chat moves to another project.
                </div>
              </div>
              <Toggle
                checked={prefs.ask_move_chat}
                onChange={() => setPref({ ask_move_chat: !prefs.ask_move_chat })}
                label="Ask before moving a chat"
              />
            </div>
          </SettingsGroup>
          {startupNote && (
            <p className="pn-error" role="status">
              {startupNote}
            </p>
          )}
        </section>

        <section
          className="stg-section"
          id="stg-archived"
          aria-labelledby="stg-title-archived"
          data-stg="archived"
          hidden={off('archived')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-archived">Archived chats</h2>
            <p className="stg-lead">
              Hidden on this {web ? 'browser' : isMobile ? 'device' : 'computer'} only. They keep running and syncing.
              Deleting a synced chat removes it from your other devices too.
            </p>
          </header>
          {archiveRefused && (
            <p className="stg-note" role="status">
              This computer refused to save that change, so the chat is still archived.
            </p>
          )}
          <div className="pn-list pn-list--tight">
            {archivedRows.length === 0 ? (
              <div className="pn-row">
                <div>
                  <div className="pn-name">Nothing archived</div>
                  <div className="pn-detail">Archive a chat from the sidebar to tuck it away here.</div>
                </div>
              </div>
            ) : (
              archivedRows.map((s) => (
                <div className="pn-row" key={s.id} data-stg={`archived-${s.id}`}>
                  <div>
                    <div className="pn-name pv">{chatTitle({ title: chats[s.id]?.title ?? s.title })}</div>
                    <div className="pn-detail">
                      {harnessName(s.harness)}
                      {s.workspace ? <> · <span className="pv">{s.workspace}</span></> : ''}
                    </div>
                  </div>
                  <button type="button" className="pn-btn" onClick={() => onOpenChat(s.id)}>Open</button>
                  {!s.nativeArchived && (
                    <button
                      type="button"
                      className="pn-btn"
                      data-stg="archived-restore-action"
                      onClick={() => setArchiveRefused(!setChatArchived(s.id, false))}
                    >
                      Restore
                    </button>
                  )}
                  {s.executor && (
                    <button
                      type="button"
                      className="pn-btn pn-btn--danger"
                      data-stg="archived-delete-action"
                      title="Delete this chat here; other devices delete their copy when they next sync."
                      onClick={() => setDeleting(s)}
                    >
                      Delete
                    </button>
                  )}
                </div>
              ))
            )}
          </div>
        </section>

        <section
          className="stg-section"
          id="stg-this-install"
          aria-labelledby="stg-title-this-install"
          data-stg="this-install"
          hidden={off('this-install')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-this-install">About</h2>
          </header>
          <div className="pn-list pn-list--tight">
            <div className="pn-row stg-identity" data-stg="install-version">
              <SplashMark className="stg-identity-mark" />
              <div>
                <div className="pn-name">RMA</div>
                <div className="pn-detail">Version {version}, background service {capabilities?.daemon ?? 'not connected'}</div>
              </div>
              <button type="button" className="pn-btn" onClick={() => setAbout(true)}>Licenses</button>
            </div>
            {playUpdates && (
              <div className="pn-row" data-stg="install-updates-play">
                <div>
                  <div className="pn-name">Updates</div>
                  <div className="pn-detail">Google Play handles updates for this build.</div>
                </div>
                <PlayStoreUpdateButton className="pn-btn" />
              </div>
            )}
            {githubUpdates && AndroidUpdateBadge && (
              <div className="pn-row" data-stg="install-updates-android">
                <div>
                  <div className="pn-name">Updates</div>
                  <div className="pn-detail">Check GitHub releases for a newer Android build.</div>
                </div>
                <Suspense fallback={<span className="pn-state" role="status"><CircleNotch size={14} aria-hidden="true" /> Checking…</span>}>
                  <AndroidUpdateBadge version={version} />
                </Suspense>
              </div>
            )}
            {!isMobile && hasTauri && <UpdatesRow />}
            {!web && !isMobile && onReplay && (
              <div className="pn-row" data-stg="install-first-run">
                <div>
                  <div className="pn-name">First-run steps</div>
                  <div className="pn-detail">Shows them again. The chats stay.</div>
                </div>
                <button type="button" className="pn-btn" onClick={onReplay}>Show</button>
              </div>
            )}
          </div>
        </section>

        <section
          className="stg-section"
          id="stg-diagnostics"
          aria-labelledby="stg-title-diagnostics"
          data-stg="diagnostics"
          hidden={off('diagnostics')}
        >
          <header className="stg-head">
            <h2 className="stg-title" id="stg-title-diagnostics">Diagnostics</h2>
            <p className="stg-lead">
              {web || isMobile
                ? 'Check the connection and inspect diagnostics for the selected machine.'
                : 'The background service that runs chats on this computer.'}
            </p>
          </header>
          {machineControl}
          <div className="pn-list pn-list--tight">
            <div className="pn-row" data-stg="daemon-connection">
              <div>
                <div className="pn-name">{connection.state === 'connected' ? 'Connected' : 'Not connected'}</div>
                <div className="pn-detail">
                  {connection.state === 'connected'
                    ? confirmDisconnect
                      ? 'The saved address and token are forgotten; your chats, plugins and settings stay.'
                      : web
                        ? "Connected to the selected machine over your encrypted Cloud link."
                        : isMobile
                          ? "Connected to RMA's background service."
                          : "Connected to RMA's background service on this computer."
                    : connection.error ?? 'Start the app, or use Connect by address below.'}
                </div>
              </div>
              {!web && !isMobile ? (
                confirmDisconnect ? (
                  <div className="pn-actions">
                    <button type="button" className="pn-btn" onClick={() => setConfirmDisconnect(false)}>Cancel</button>
                    <button type="button" className="pn-btn" onClick={disconnect}>Forget</button>
                  </div>
                ) : connection.state === 'connected' ? (
                  <button
                    type="button"
                    className="pn-btn"
                    onClick={() => setConfirmDisconnect(true)}
                  >
                    Forget
                  </button>
                ) : null
              ) : null}
            </div>
            {!web && !isMobile && onManualConnect && connection.state !== 'connected' && (
              <div className="pn-row" data-stg="daemon-connect">
                <div>
                  <div className="pn-name">Connect by address</div>
                  <div className="pn-detail">Connect to an RMA service you run yourself, by its address and access key.</div>
                </div>
                <button type="button" className="pn-btn" onClick={onManualConnect}>
                  Connect
                </button>
              </div>
            )}
            {hasTauri && !web && !isMobile && (
              <div className="pn-row" data-stg="daemon-restart">
                <div>
                  <div className="pn-name">Restart the background service</div>
                  <div className="pn-detail">
                    {restarting
                      ? 'The background service is coming back; this window reconnects on its own.'
                      : 'Stops running chats (stopped ones can resume) and starts the service again.'}
                  </div>
                </div>
                <button
                  type="button"
                  className="pn-btn"
                  onClick={restartDaemon}
                  disabled={restarting}
                >
                  {restarting ? 'Restarting' : 'Restart'}
                </button>
              </div>
            )}
            <DiagnosticsActions
              api={api}
              connection={connection}
              sessionCount={(sessions ?? []).length}
              appVersion={version}
            />
            <SettingsFold title="Service details" detail="Chats on record, its address, and a backup.">
            <div className="pn-row" data-stg="daemon-chats">
              <div>
                <div className="pn-name">{(sessions ?? []).length} {(sessions ?? []).length === 1 ? 'chat' : 'chats'} on record</div>
                <div className="pn-detail">Chats survive a restart of the background service; stopped ones can resume.</div>
              </div>
            </div>
            {!web && !isMobile && daemonDetail?.url && (
              <div className="pn-row" data-stg="daemon-address">
                <div>
                  <div className="pn-name">{daemonDetail.url.replace(/^https?:\/\//, '')}</div>
                  <div className="pn-detail">
                    {daemonDetail.data_dir ? <span className="pv">{daemonDetail.data_dir}</span> : 'The local address the console talks to.'}
                  </div>
                </div>
              </div>
            )}
            <BackupRow api={api} connection={connection} />
            </SettingsFold>
          </div>
        </section>

        {/* The feature folders' tabs (src/features/<id>/settings.js), each in
            the same wrapper as the console's own, under the Machine picker
            when the tab says `machine`. */}
        {FEATURE_SETTINGS.sections.filter((s) => sectionIds.has(s.id)).map((s) => (
          <section
            key={s.id}
            className="stg-section"
            id={`stg-${s.id}`}
            aria-labelledby={`stg-title-${s.id}`}
            data-stg={s.id}
            hidden={off(s.id)}
          >
            <header className="stg-head">
              <h2 className="stg-title" id={`stg-title-${s.id}`}>{s.label}</h2>
              <p className="stg-lead">{FEATURE_SETTINGS.blurbs[s.id]}</p>
            </header>
            {s.machine && machineControl}
            <FeatureSettingsSection id={s.id} label={s.label} web={web} />
          </section>
        ))}

        {kb && (
          <section
            className="stg-section"
            id="stg-keyboard"
            aria-labelledby="stg-title-keyboard"
            data-stg="keyboard"
            hidden={off('keyboard')}
          >
            <header className="stg-head">
              <h2 className="stg-title" id="stg-title-keyboard">Keyboard shortcuts</h2>
              <p className="stg-lead">
                Click an action, then press its new keys. A key another action holds moves here.
                Backspace clears a key, Esc cancels.
              </p>
            </header>
            <div className="stg-kb-bar">
              <label className="stg-kb-filter">
                <MagnifyingGlass size={13} className="stg-search-icon" />
                <input
                  type="search"
                  value={shortcutQuery}
                  onChange={(e) => setShortcutQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Escape') {
                      e.preventDefault()
                      e.stopPropagation()
                      if (shortcutQuery) setShortcutQuery('')
                      else e.currentTarget.blur()
                    }
                  }}
                  placeholder="Filter shortcuts"
                  aria-label="Filter keyboard shortcuts"
                  spellCheck={false}
                />
                {shortcutQuery && (
                  <button
                    type="button"
                    className="stg-kb-clear"
                    onClick={() => setShortcutQuery('')}
                    title="Clear the filter"
                    aria-label="Clear the filter"
                  >
                    <X size={11} weight="bold" />
                  </button>
                )}
              </label>
              {shortcutQuery && (
                <span className="stg-kb-count" aria-live="polite">
                  {shortcutCount} of {shownActions(BROWSER_KEYS).length}
                </span>
              )}
              {Object.keys(kb.overrides).length > 0 && (
                <button
                  type="button"
                  className="pn-btn"
                  onClick={() => {
                    kb.resetAll()
                    setMoved(null)
                  }}
                  title="Puts every key back to its default and touches nothing else."
                >
                  Reset every shortcut
                </button>
              )}
            </div>
            {keyboardGroups.length === 0 ? (
              <div className="stg-empty">
                <p className="stg-empty-name">Nothing matches "{shortcutQuery.trim()}".</p>
                <p className="stg-empty-detail">
                  Search an action, a group, or a key like "Ctrl+N".
                </p>
              </div>
            ) : (
              keyboardGroups.map((group) => (
                <div key={group.id} className="kb-block">
                  <h3 className="kb-group-label">{group.label}</h3>
                  {group.id === 'browser' && (
                    <div className="pn-detail kb-group-note">
                      These act while the browser has focus. Everywhere else the same keys keep their meaning above.
                      From a page, a key reaches the browser only if it is one the browser listens for.
                    </div>
                  )}
                  {group.id === 'island' && (
                    <div className="pn-detail kb-group-note">
                      These act while the open island has the keyboard: after its shortcut, or while you answer there.
                    </div>
                  )}
                  <div className="pn-list pn-list--tight kb-set">
                  {group.actions.map((a) => (
                    <div className="pn-row" key={a.id} data-stg={`keyboard-${a.id}`}>
                      <div>
                        <div className="pn-name">{a.label}</div>
                        {moved?.id === a.id && <div className="pn-detail">Moved from {moved.from}.</div>}
                        {refused && capturing === a.id && <div className="pn-detail">{refused}</div>}
                      </div>
                      <div className="pn-actions">
                        {isOverridden(kb.overrides, a.id) && (
                          <button
                            type="button"
                            className="pn-btn"
                            onClick={() => {
                              kb.reset(a.id)
                              setMoved(null)
                            }}
                          >
                            Reset
                          </button>
                        )}
                        <button
                          type="button"
                          className={capturing === a.id ? 'pn-btn on' : 'pn-btn'}
                            data-binding-set={capturing !== a.id && Boolean(kb.bindings[a.id]) || undefined}
                          // Its own mousedown would cancel the capture it starts.
                          onMouseDown={(e) => e.stopPropagation()}
                          onClick={() => setCapturing(capturing === a.id ? null : a.id)}
                        >
                          {capturing === a.id ? (
                            'Press keys…'
                          ) : kb.bindings[a.id] ? (
                            <span className="kb-combo">
                              {comboLabel(kb.bindings[a.id], isMac).split(/\+(?=.)/).map((key, i) => <kbd key={i} className="kb-keys">{key}</kbd>)}
                            </span>
                          ) : (
                            'No key'
                          )}
                        </button>
                      </div>
                    </div>
                  ))}
                  </div>
                </div>
              ))
            )}
            {!keyboardFilter && keylessCount > 0 && (
              <button type="button" className="pn-btn stg-kb-more" aria-expanded={showKeyless} onClick={() => setShowKeyless(!showKeyless)}>
                {showKeyless ? 'Hide actions without a key' : `Show ${keylessCount} actions without a key`}
              </button>
            )}
            {kb.staleBindings?.length > 0 && (
              // A saved key whose action this build no longer has. Deliberately
              // outside the filtered groups: it is not an action, so a search
              // for actions must not hide it, and its "Saved" label is what
              // keeps it from reading as a match. It names no action - the
              // action is gone - so it shows the key and a way to forget it.
              <div className="kb-block">
                <h3 className="kb-group-label">Saved</h3>
                <div className="pn-list pn-list--tight kb-set">
                <div className="pn-row" data-stg="keyboard-stale">
                  <div>
                    <div className="pn-name">Saved shortcut for an action this build no longer has</div>
                    <div className="pn-detail">
                      {kb.staleBindings
                        .map((b) => (b.combo ? comboLabel(b.combo, isMac) : 'no key'))
                        .join(', ')}
                    </div>
                  </div>
                  <div className="pn-actions">
                    <button type="button" className="pn-btn" onClick={() => kb.clearStale()}>
                      Clear
                    </button>
                  </div>
                </div>
                </div>
              </div>
            )}
          </section>
        )}

        </div>
      </div>
      {deleting && (
        <DeleteChatModal
          title={chats[deleting.id]?.title ?? deleting.title ?? 'This chat'}
          onClose={() => setDeleting(null)}
          onDelete={() => deleteChat(deleting.id)}
        />
      )}
      {about && (
        <AboutModal
          initialView="licenses"
          onClose={() => setAbout(false)}
          daemonVersion={capabilities?.daemon ?? null}
          api={api}
        />
      )}
    </div>
  )
}
