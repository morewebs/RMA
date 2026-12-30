import './settings-list.css'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { ArrowLeft, CaretLeft, MagnifyingGlass } from '@phosphor-icons/react'
import SearchResetButton from './SearchResetButton.jsx'
import { SettingsCategoryHeader, SettingsCategoryNav } from './SettingsCategoryNav.jsx'
import SettingsModelsSection from './SettingsModelsSection.jsx'
import SettingsSearchResults from './SettingsSearchResults.jsx'
import { subscribeUpdates, updateState } from './updates.js'
import McpServersSection from './McpServersSection.jsx'
import PluginSettings from './PluginSettings.jsx'
import { usePlugins } from './plugins-host.jsx'
import { openFolds } from './settings-controls.jsx'
import { FEATURE_SETTINGS, SETTINGS_ENTRIES, dynamicEntries, resultToOpen, searchSettings, settingTarget, visibleSettingGroups } from './settings-search.js'
import { CATEGORY_ICONS } from './settings-icons.js'
import { FeatureSettingsSection } from './features/settings-sections.jsx'
import { openPopup } from './popups.js'
import { focusables } from './dialog-focus.js'
import { useBack } from './use-back.js'
import { dismissSurface } from './surface-motion.js'
import { useEscLayer } from './esc-layer.js'
import { useConsole } from './state/console.jsx'
import { drawnHere } from './features/settings-registry.js'
import { isIOS, isMobile } from './platform.js'
import { usePhoneLayout } from './phone-layout.js'
import { archivedSessions } from './archive.js'
import { SettingsShell } from './settings-pages/shell.js'
import Page from './settings-pages/Page.jsx'
import Account from './settings-pages/Account.jsx'
import Appearance from './settings-pages/Appearance.jsx'
import Sidebar from './settings-pages/Sidebar.jsx'
import Startup from './settings-pages/Startup.jsx'
import Window from './settings-pages/Window.jsx'
import Keyboard from './settings-pages/Keyboard.jsx'
import Projects from './settings-pages/Projects.jsx'
import Archived from './settings-pages/Archived.jsx'
import OutsideChats from './settings-pages/OutsideChats.jsx'
import Apps from './settings-pages/Apps.jsx'
import Agents from './settings-pages/Agents.jsx'
import Context from './settings-pages/Context.jsx'
import Browser from './settings-pages/Browser.jsx'
import BrowserData from './settings-pages/BrowserData.jsx'
import Diagnostics from './settings-pages/Diagnostics.jsx'
import About from './settings-pages/About.jsx'
import './devices.css'
import './panels.css'
import './settings.css'
import './keyboard.css'

const COMPACT_WIDTH = 680
// Inside the web console's own frame there is no rail to leave room for.
const COMPACT_PAGE_WIDTH = 480
const MAX_RESULTS = 24
// `harness-<App>`, or `harness-<App>/<row>` for one of its own settings.
const appOf = (key) => key.slice('harness-'.length).split('/')[0]

// The window around the pages: the rail and the phone directory, the search,
// and landing on a row. Each page is a file in settings-pages/ and keeps its
// own state; what they share with this window is in settings-pages/shell.js.
//
// `onClose` is optional: the window instance (opened over the app) has a close
// control and passes one, the pane instance does not and hides it. Saying so
// with a default keeps the shell's prop check honest - it reads these
// declarations, and a required-looking prop that is never passed is how a
// call site goes unchecked.
export default function SettingsView({
  web = false,
  onReplay = null, onOpenChat, onClose = null, onManualConnect = null,
  onAddProject = null, onBrowsePlugins = null, onOpenTeams = null, onOpenMachines = null, target: link = null, onSidebarSearchChange,
  onSidebarToolsChange = null,
  machineControl = null,
  onUseModel = null,
  pluginsControl = null,
  extraAppearance = null,
  nativeHistory = null,
  nativeArchived = [],
  embeddedSection = null, onSelectEmbeddedSection = null,
}) {
  const target = useMemo(() => settingTarget(link), [link])
  const embedded = embeddedSection !== null
  // Moves when a built-in plugin is turned on or off: its tabs follow.
  const builtIns = usePlugins()?.builtIns
  const categories = useMemo(() => visibleSettingGroups(isMobile, { web }), [web, builtIns])
  const sections = useMemo(() => categories.flatMap((category) => category.sections), [categories])
  const sectionIds = useMemo(() => new Set(sections.map(({ id }) => id)), [sections])
  const {
    connection,
    capabilities,
    sessions,
    chats,
    archived,
    mcpServers,
    machineId = null,
    connectionsState,
  } = useConsole()
  const archivedRows = nativeArchived.length
    ? [...archivedSessions(sessions, archived), ...nativeArchived].sort((a, b) => b.updated_at - a.updated_at)
    : archivedSessions(sessions, archived)
  // The search finds a model source by the name its person gave it.
  const modelSources = connectionsState?.(machineId).connections ?? null
  const harnessList = capabilities?.harnesses ?? []
  // Whether an update waits, for the rail's note.
  const updates = useSyncExternalStore(subscribeUpdates, updateState)
  const [selectedAppTarget, setSelectedAppTarget] = useState(null)

  const [localActive, setActive] = useState('appearance')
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
  // Moves each time a page is chosen, so a page drops what was half done there.
  const [visit, setVisit] = useState(0)
  const backToDirectory = () => {
    if (query) {
      setQuery('')
      return
    }
    if (categoryOpen) {
      focusNext.current = page
      setCategoryOpen(false)
      setVisit((n) => n + 1)
      setFlash(null)
      return
    }
    onClose?.()
  }
  // On a wide window every tab is beside the page, so back means out.
  const closeSettings = (event) => (phone ? backToDirectory() : dismissSurface(event, onClose))
  const inSection = categoryOpen || query !== ''
  useBack(!embedded && inSection, backToDirectory)
  useEscLayer(!embedded && phone && inSection, backToDirectory)
  const [flash, setFlash] = useState(null)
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
  // A page with two sections a Machine keeps still has one Machine picker.
  const machineSection = sections.find((section) => section.group === page && section.machine)?.id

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

  // What each page says about itself (usePageReport): the rows it does not
  // draw now, which must not answer the search, and whether it has the keyboard.
  const [reports, setReports] = useState({})
  const report = useCallback((id, said) => setReports((now) => ({ ...now, [id]: said })), [])
  const absent = useMemo(() => new Set(Object.values(reports).flatMap(({ rows }) => rows.split(' '))), [reports])
  const pageBusy = Object.values(reports).some(({ busy }) => busy)

  // What the rail says about a tab before it is opened: only things that want
  // a look, never a count of what is fine.
  const appUpdates = harnessList.filter((h) => h.available && h.update_available === true).length
  const keysMissing = (mcpServers ?? []).filter((p) => p.enabled && p.needs_key && !p.has_key).length
  const notes = {
    ...(appUpdates > 0 && { integrations: { tone: 'news', text: `${appUpdates} ${appUpdates === 1 ? 'update' : 'updates'}` } }),
    ...(keysMissing > 0 && { 'mcp-servers': { text: keysMissing === 1 ? 'Needs a key' : 'Need keys' } }),
    ...(updates.available && { support: { tone: 'news', text: 'Update ready' } }),
    // Over an update: nothing here works until it is back.
    ...(connection.state === 'error' && { support: { text: 'Not connected' } }),
  }

  const searchable = useMemo(
    () => index.filter((e) => (sectionIds.has(e.section) || e.view) && !absent.has(e.key) && drawnHere(e.only, { mobile: isMobile, web, ios: isIOS })),
    [index, absent, sectionIds, web],
  )
  const results = useMemo(() => searchSettings(query, searchable), [query, searchable])
  const shown = results.slice(0, MAX_RESULTS)

  const selectSection = (id, key = null) => {
    if (!sectionIds.has(id)) return
    if (embedded) onSelectEmbeddedSection?.({ section: id, key })
    else setActive(id)
    setCategoryOpen(true)
    setQuery('')
    setVisit((n) => n + 1)
    setFlash(key ?? landing(id))
    if (typeof key === 'string' && key.startsWith('harness-')) {
      setSelectedAppTarget({ id: appOf(key), nonce: Date.now() })
    }
  }

  useEffect(() => {
    if (!target?.section || !sectionIds.has(target.section)) return
    if (embedded) {
      setFlash(target.key ?? landing(target.section))
      if (target.key?.startsWith('harness-')) {
        setSelectedAppTarget({ id: appOf(target.key), nonce: Date.now() })
      }
    } else {
      focusNext.current = 'panel'
      selectSection(target.section, target.key ?? null)
    }
  }, [target, sectionIds, embedded])

  const openResult = (entry) => {
    if (entry.view) {
      openPopup(entry.view, { key: entry.key })
      return
    }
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
      if (pageBusy) return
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
        setVisit((n) => n + 1)
        setFlash(null)
      } else {
        searchRef.current?.focus()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [pageBusy, compact, categoryOpen, embedded])

  const shell = {
    web, embedded, compact, off, visit, report, machineControl, machineSection,
    open: selectSection,
    focusPage: () => panelRef.current?.focus({ preventScroll: true }),
  }

  return (
    <div ref={viewRef} className={`settings${embedded ? ' settings--embedded' : ''}${compact ? ' settings--compact' : ''}`}>
      {!embedded && <aside className="stg-side" hidden={compact && categoryOpen && !query}>
        <header className="stg-side-head">
          {onClose && (
            <button type="button" className="stg-back stg-close" onClick={closeSettings}
              aria-label={phone && query ? 'Clear the search' : 'Close settings'} title={phone ? undefined : 'Back to RMA (Esc)'}>
              {phone ? <ArrowLeft size={22} aria-hidden="true" /> : <CaretLeft size={16} weight="bold" aria-hidden="true" />}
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
                // Clear first. With nothing to clear, the key is the window's,
                // which closes Settings.
                if (!query) return
                e.preventDefault()
                e.stopPropagation()
                setQuery('')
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
          <SettingsShell.Provider value={shell}>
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
              groups={categories}
              onClear={() => {
                setQuery('')
                searchRef.current?.focus()
              }}
              openResult={openResult}
            />

            <Account onOpenTeams={onOpenTeams} onOpenMachines={onOpenMachines} />
            <Appearance extra={extraAppearance} />
            <Sidebar onSearchChange={onSidebarSearchChange} onToolsChange={onSidebarToolsChange} />
            <Startup />
            {sectionIds.has('window') && <Window />}
            {sectionIds.has('keyboard') && <Keyboard linked={flash} />}

            <Projects onAddProject={onAddProject} />
            {sectionIds.has('native-history') && <OutsideChats history={nativeHistory} />}
            <Archived rows={archivedRows} onOpenChat={onOpenChat} />

            <Apps target={selectedAppTarget} />
            <Agents />
            <SettingsModelsSection machineId={web || isMobile ? machineId : null} onUseModel={onUseModel} />

            <Page id="mcp-servers" title="MCP servers" lead="Give chats more tools, from a local command or a remote address.">
              <McpServersSection />
            </Page>
            <Page
              id="plugins"
              title="Plugins"
              lead="Each plugin's own settings. An API key stays on the device running the plugin and is never shown again."
            >
              {pluginsControl ?? <PluginSettings onBrowse={onBrowsePlugins} />}
            </Page>

            {sectionIds.has('context') && <Context />}

            {sectionIds.has('browser') && <Browser />}
            {sectionIds.has('browser-data') && <BrowserData />}

            <About onReplay={onReplay} />
            <Diagnostics onManualConnect={onManualConnect} />

            {/* The feature folders' tabs (src/features/<id>/settings.js), under
                the Machine picker when the tab says `machine`. */}
            {sections.filter((s) => FEATURE_SETTINGS.owners.has(s.id)).map((s) => (
              <Page key={s.id} id={s.id} title={s.label} lead={FEATURE_SETTINGS.blurbs[s.id]}>
                <FeatureSettingsSection id={s.id} label={s.label} web={web} />
              </Page>
            ))}
          </SettingsShell.Provider>
        </div>
      </div>
    </div>
  )
}
