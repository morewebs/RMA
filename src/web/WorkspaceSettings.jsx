import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { ArrowLeft, ArrowSquareOut, CaretRight, DesktopTower, GearSix, MagnifyingGlass, Plugs, ShieldCheck, UserCircle, X } from '@phosphor-icons/react'
import CloudLegalSettings from '../CloudLegalSettings.jsx'
import ComponentBoundary from '../ComponentBoundary.jsx'
import SearchResetButton from '../SearchResetButton.jsx'
import { railGroups, showOpenPage } from '../SettingsCategoryNav.jsx'
import { CATEGORY_ICONS } from '../settings-icons.js'
import Toggle from '../Toggle.jsx'
import { signOutNote } from '../cloud.js'
import { focusables } from '../dialog-focus.js'
import { useEscLayer } from '../esc-layer.js'
import { usePhoneLayout } from '../phone-layout.js'
import { searchSettings } from '../settings-search.js'
import { useConsole } from '../state/console.jsx'
import { useBack } from '../use-back.js'
import { usePlugins } from '../plugins-host.jsx'
import { archivedSessions } from '../archive.js'
import { isMobile } from '../platform.js'
import { WorkspaceMcp, WorkspacePrivacy, useAccountSettings } from './WorkspaceAccountSettings.jsx'
import WorkspaceDevices from './WorkspaceDevices.jsx'
import { workspaceSettingGroups, workspaceSettingIndex, workspaceSettingTarget } from './workspace-settings.js'
import './workspace-settings.css'

const icons = {
  ...CATEGORY_ICONS,
  'workspace-general': UserCircle, 'workspace-devices': DesktopTower, 'workspace-security': ShieldCheck,
  'workspace-integrations': Plugs,
}

function AccountPage({ settings, onSignOut, cloud }) {
  const { prefs, prefsError, reloadPrefs, busy, write, report } = settings
  const [confirm, setConfirm] = useState(false)
  const [signingOut, setSigningOut] = useState(false)
  const [signOutError, setSignOutError] = useState(false)
  const signOutTrigger = useRef(null)
  const cancel = useRef(null)
  const closeConfirm = () => {
    if (signingOut) return
    setConfirm(false)
    requestAnimationFrame(() => signOutTrigger.current?.focus())
  }
  useEffect(() => { if (confirm) cancel.current?.focus() }, [confirm])
  useEscLayer(confirm, closeConfirm)
  useBack(confirm, closeConfirm)

  return <>
    <div className="wst-profile" data-wst="cloud-account">
      <span className="wst-profile-icon"><UserCircle size={29} weight="light" aria-hidden="true" /></span>
      <div><h3>Moreweb account</h3><p className="pv">{cloud?.account?.email || 'Signed in'}</p></div>
      <a className="wst-button" href="https://dash.moreweb.space/#account" target="_blank" rel="noreferrer">Manage account <ArrowSquareOut size={14} aria-hidden="true" /></a>
    </div>
    <section className="wst-section" data-wst="workspace-updates">
      <div className="wst-section-bar"><h3>Updates</h3></div>
      <div className="wst-list">
        <div className="wst-row">
          <div><h4>Update linked apps automatically</h4><p>Keep coding apps on your linked machines up to date.</p></div>
          {prefs ? <Toggle label="Update linked apps automatically" checked={Boolean(prefs.auto_update)} pending={busy}
            onChange={async () => {
              const problem = await write('/prefs', 'PUT', { auto_update: !prefs.auto_update }, 'Update preference saved.')
              if (problem) report(problem, true)
            }} />
            : <span className="wst-row-state" role="status">{prefsError ? 'Unavailable' : 'Loading…'}</span>}
        </div>
      </div>
      {prefsError && <div className="wst-feedback" role="alert"><span>{prefsError}</span><button type="button" className="wst-button" onClick={reloadPrefs}>Try again</button></div>}
    </section>
    <section className="wst-section">
      <div className="wst-section-bar"><h3>This browser</h3></div>
      <div className="wst-list">
        <div className="wst-row">
          <div><h4>Sign out of RMA Web</h4><p>Your chats stay on your computers.</p></div>
          <button type="button" ref={signOutTrigger} className="wst-button" aria-expanded={confirm} onClick={() => confirm ? closeConfirm() : setConfirm(true)}>Sign out</button>
        </div>
        {confirm && <div className="wst-inline-confirm">
          <p>{signOutNote('browser')}</p>
          {signOutError && <p role="alert">Couldn't sign out. Try again.</p>}
          <div className="wst-actions"><button type="button" className="wst-button" ref={cancel} disabled={signingOut} onClick={closeConfirm}>Cancel</button>
            <button type="button" className="wst-button wst-danger" disabled={signingOut} onClick={async () => {
              setSignOutError(false)
              setSigningOut(true)
              try { await onSignOut() } catch { setSignOutError(true); setSigningOut(false) }
            }}>{signingOut ? 'Signing out…' : 'Confirm sign out'}</button></div>
        </div>}
      </div>
    </section>
    <section className="wst-section">
      <div className="wst-section-bar"><h3>Policies</h3></div>
      <div className="wst-list wst-policy"><CloudLegalSettings /></div>
    </section>
  </>
}

export default function WorkspaceSettings({ target, gateway, onClose, activeMachineId, onPickMachine, openDevice, renderPreference }) {
  const phone = usePhoneLayout()
  const groups = workspaceSettingGroups(isMobile)
  const available = groups.flatMap(group => group.sections)
  const first = workspaceSettingTarget(target, available)
  const [selection, setSelection] = useState(first)
  const [compact, setCompact] = useState(phone)
  const [directory, setDirectory] = useState(true)
  const [query, setQuery] = useState('')
  const [scrollReset, setScrollReset] = useState(0)
  const frame = useRef(null)
  const panel = useRef(null)
  const rail = useRef(null)
  const search = useRef(null)
  const focusNext = useRef(null)
  const { cloud, signOutCloud, sessions, archived, chats, capabilities, mcpServers } = useConsole()
  const pluginHost = usePlugins()
  const setting = available.find(section => section.id === selection.section) ?? available[0]
  const isCloud = setting.id.startsWith('workspace-')
  const hasQuery = Boolean(query.trim())
  const atDirectory = compact && directory && !hasQuery
  const showRail = !compact || directory
  const showContent = !atDirectory
  const settings = useAccountSettings(gateway, setting.id, showContent && !hasQuery)
  const results = hasQuery ? searchSettings(query, workspaceSettingIndex({
    harnesses: capabilities?.harnesses, mcpServers, archived: archivedSessions(sessions, archived), chats,
    plugins: pluginHost?.settingsPlugins?.map(({ plugin, name, ui }) => ({ id: plugin.id, name, settings: ui.settings })),
  }, isMobile)).slice(0, 18) : []

  useLayoutEffect(() => {
    if (!frame.current) return undefined
    const node = frame.current
    const measure = () => setCompact(phone || node.clientWidth < 680)
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [phone])

  const show = (next, focus = true) => {
    const destination = workspaceSettingTarget(next, available)
    if (focus) focusNext.current = 'panel'
    setSelection(destination)
    setQuery('')
    setDirectory(false)
    setScrollReset(value => value + 1)
    settings.clearFeedback()
  }
  useEffect(() => { if (target) show(target) }, [target])

  const backToDirectory = () => {
    focusNext.current = hasQuery ? 'search' : 'nav'
    setQuery('')
    setDirectory(true)
  }
  const clearQuery = () => {
    setQuery('')
    search.current?.focus({ preventScroll: true })
  }
  useBack(compact && !directory, backToDirectory)
  useEscLayer(compact && !directory, backToDirectory)
  useBack(hasQuery, clearQuery)
  useEscLayer(hasQuery, clearQuery)

  useLayoutEffect(() => {
    if (panel.current) panel.current.scrollTop = 0
    const next = focusNext.current
    if (!next) return
    focusNext.current = null
    if (next === 'search') search.current?.focus({ preventScroll: true })
    if (next === 'nav') rail.current?.querySelector('[aria-current="page"]')?.focus({ preventScroll: true })
    if (next === 'panel') {
      const row = isCloud && selection.key && panel.current?.querySelector('[data-wst="' + CSS.escape(selection.key) + '"], [data-stg="' + CSS.escape(selection.key) + '"]')
      const fallback = panel.current?.querySelector('h2') ?? panel.current
      const destination = (row && focusables(row)[0]) || fallback
      destination?.focus({ preventScroll: true })
      if (row) row.scrollIntoView({ block: 'nearest' })
    }
  }, [selection, scrollReset, atDirectory, directory, hasQuery, isCloud])

  // The rail can be longer than the window: the open page's button stays in it.
  useLayoutEffect(() => {
    if (!compact) showOpenPage(rail.current?.querySelector('nav'))
  }, [setting.id, compact, hasQuery])

  // The account pages each have a button; every other tab is one page of sections.
  const navButton = ({ id, label }, icon = id, current = setting.id === id) => {
    const Icon = icons[icon] ?? GearSix
    return <button type="button" key={id} className="wst-nav-button" aria-current={!hasQuery && current ? 'page' : undefined}
      onClick={() => show({ section: id }, compact)}>
      <Icon size={18} weight={!compact && !hasQuery && current ? 'fill' : 'regular'} aria-hidden="true" /><strong>{label}</strong>
      <CaretRight size={14} className="wst-nav-arrow" aria-hidden="true" />
    </button>
  }

  return <div className="wst" ref={frame} data-compact={compact || undefined} onKeyDown={(event) => {
    if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || event.defaultPrevented) return
    if (event.target.closest('input, textarea, select, [contenteditable], .dv-modal-backdrop') || document.querySelector('.dv-modal[aria-modal="true"]')) return
    event.preventDefault()
    if (!showRail) {
      focusNext.current = 'search'
      setDirectory(true)
    } else search.current?.focus()
  }}>
    <header className="wst-frame-head">
      {compact && !directory && <button type="button" className="wst-icon-button" aria-label="Back to settings" onClick={backToDirectory}><ArrowLeft size={19} aria-hidden="true" /></button>}
      <h1>{compact && !directory ? (isCloud ? setting.label : groups.find(group => group.sections.includes(setting))?.label) : 'Settings'}</h1>
      {onClose && <button type="button" className="wst-icon-button wst-close" aria-label="Close settings" onClick={onClose}><X size={18} aria-hidden="true" /></button>}
    </header>
    <div className="wst-layout">
      <aside className="wst-rail" ref={rail} hidden={!showRail}>
        <div className="wst-search">
          <MagnifyingGlass size={17} aria-hidden="true" />
          <input ref={search} type="search" value={query} spellCheck={false} autoComplete="off" aria-label="Search settings" placeholder="Search settings" onChange={event => setQuery(event.currentTarget.value)}
            onKeyDown={event => {
              if (event.nativeEvent.isComposing) return
              if (event.key === 'Enter' && results[0]) { event.preventDefault(); show({ section: results[0].section, key: results[0].key }) }
              if (event.key === 'ArrowDown' && results.length) { event.preventDefault(); panel.current?.querySelector('.wst-result')?.focus() }
            }} />
          {query ? <SearchResetButton onClear={clearQuery} inputRef={search} /> : !compact && <kbd aria-hidden="true">/</kbd>}
        </div>
        <nav aria-label="Settings sections" hidden={compact && hasQuery}>
          <section className="wst-nav-group">
            <h2>{groups[0].label}</h2>
            <div className="wst-nav-tabs">{groups[0].sections.map(section => navButton(section))}</div>
          </section>
          {railGroups(groups.slice(1)).map(({ rail: heading, categories }) => <section className="wst-nav-group" key={heading}>
            <h2>{heading}</h2>
            <div className="wst-nav-tabs">{categories.map(group => navButton(
              { id: group.sections[0].id, label: group.label }, group.id,
              group.sections.some(({ id }) => id === setting.id),
            ))}</div>
          </section>)}
        </nav>
      </aside>
      <div className="wst-content" ref={panel} hidden={!showContent} tabIndex={-1} role="region" aria-label="Settings content">
        <div className="wst-content-inner">
          {hasQuery ? <>
            <header className="wst-heading"><h2 tabIndex={-1}>Search results</h2><p aria-live="polite">{results.length ? 'Choose a setting to open it.' : 'No settings match your search.'}</p></header>
            {results.length > 0 && <div className="wst-list">{results.map(entry => <button type="button" className="wst-result" key={entry.key} onClick={() => show({ section: entry.section, key: entry.key })}>
              <span><strong className="pv">{entry.label}</strong><small className="pv">{entry.detail}</small></span>
              <span>{available.find(({ id }) => id === entry.section)?.label}</span><CaretRight size={14} aria-hidden="true" />
            </button>)}</div>}
          </> : isCloud ? <div className="wst-page">
            <header className="wst-heading">
              {!compact && <h2 tabIndex={-1}>{setting.label}</h2>}
              <p>{setting.detail}.</p>
            </header>
            <div className="wst-page-body">
            {setting.id === 'workspace-general' && <AccountPage settings={settings} cloud={cloud} onSignOut={signOutCloud} />}
            {setting.id === 'workspace-devices' && <WorkspaceDevices activeMachineId={activeMachineId} onPickMachine={onPickMachine} openDevice={openDevice} />}
            {setting.id === 'workspace-security' && <WorkspacePrivacy settings={settings} openMcp={() => show({ section: 'workspace-integrations' })} />}
            {setting.id === 'workspace-integrations' && <WorkspaceMcp settings={settings} gateway={gateway} openPrivacy={() => show({ section: 'workspace-security' })} />}
            </div>
          </div> : <ComponentBoundary key={setting.id} label={setting.label}>{renderPreference(selection, show)}</ComponentBoundary>}
        </div>
      </div>
      {showContent && !hasQuery && settings.feedback && <p className="wst-announcement" data-error={settings.feedback.error || undefined} role={settings.feedback.error ? 'alert' : 'status'}>{settings.feedback.text}</p>}
    </div>
  </div>
}
