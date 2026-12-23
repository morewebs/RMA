// Plugins, in three tabs. Discover: every plugin the marketplaces offer.
// Installed: the six harnesses RMA drives, built in, and the
// plugins the user installed - each with its runtime and the powers it
// was given. Marketplaces: where Discover's plugins come from. MCP servers
// set up by hand live in Settings, under MCP servers.

import './settings-list.css'
import SearchResetButton from './SearchResetButton.jsx'
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { CaretRight, MagnifyingGlass, Plus, PuzzlePiece } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { HarnessMark } from './brand-marks.jsx'
import LoadingIndicator from './LoadingIndicator.jsx'
import InstallPluginModal from './InstallPluginModal.jsx'
import PluginDiscover from './PluginDiscover.jsx'
import PluginIcon from './PluginIcon.jsx'
import { PluginStatusLine, SmoothHeight } from './PluginStatus.jsx'
import { UpdateBadge } from './PluginUpdates.jsx'
import { blockedUpdateNote, needsNewerApp, plainInstallError, updateOffered } from './plugin-updates.js'
import PluginMarketplaces from './PluginMarketplaces.jsx'
import Toggle from './Toggle.jsx'
import {
  INSTALLED_EMPTY_NONE,
  POWER_SHORT,
  RUNTIME_LABEL,
  activeInstalledSection,
  appNote,
  clashes,
  installedCountLine,
  installedEmptyLine,
  installedSearchHint,
  marketplaceName,
  notSandboxed,
  pluginTitle,
  removeScopeNote,
  reviewWaitingLine,
  scopeLabel,
  searchInstalled,
  sourceLabel,
} from './plugins.js'
import { projectName } from './projects.js'
import { useArmedRow } from './use-armed-row.js'
import { errorCopy } from './error-copy.js'
import { usePlugins } from './plugins-host.jsx'
import './devices.css'
import './panels.css'
import './plugins.css'
import MotionFold from './MotionFold.jsx'

const TABS = [
  { id: 'discover', label: 'Discover' },
  { id: 'installed', label: 'Installed' },
  { id: 'marketplaces', label: 'Marketplaces' },
]

export default function PluginsView() {
  const [tab, setTab] = useState('discover')
  const [toolbarHost, setToolbarHost] = useState(null)
  const tabGroup = useId()
  const tabId = (id) => `${tabGroup}-tab-${id}`
  const panelId = (id) => `${tabGroup}-panel-${id}`
  // What the Install dialog is open for: a Discover entry, or a direct
  // install (folder, git repo, archive).
  const [installing, setInstalling] = useState(null)
  const [addingMarketplace, setAddingMarketplace] = useState(false)
  const {
    pluginCatalogPending, pluginsError, marketplacesError, refreshPlugins, refreshMarketplaces, setPluginEnabled,
  } = useConsole()
  const enablementInFlight = useRef(false)
  const [togglePending, setTogglePending] = useState(false)
  const [toggleError, setToggleError] = useState(null)
  // Both tabs read the same refresh. Do not let a second write start while
  // an earlier snapshot is still being fetched.
  const setEnabled = async (id, enabled) => {
    if (enablementInFlight.current) return
    enablementInFlight.current = true
    setTogglePending(true)
    setToggleError(null)
    try {
      await setPluginEnabled(id, enabled)
    } catch (err) {
      const action = enabled ? 'enable' : 'disable'
      setToggleError({ id, message: `Could not ${action} this plugin. ${errorCopy(err)}` })
    } finally {
      enablementInFlight.current = false
      setTogglePending(false)
    }
  }
  const enablement = { set: setEnabled, pending: togglePending, error: toggleError }

  // One field carries both refreshes (the state layer's), so the row must not
  // name one of them: a failure on the marketplace side used to read as a
  // plugin-list failure whose Retry then cleared it. The row names both
  // surfaces and retries both, marketplaces last. Each refresher keeps its own
  // failure in the shared field rather than throwing, so the last one to run
  // is the one whose answer the row shows: a marketplace that is still failing
  // puts the row straight back instead of being declared fine.
  // One row carries whichever refresh failed, because a person reading it
  // wants the truth about the list below rather than a diagnosis of which
  // request went wrong. Its retry refreshes the surface that failed, and both
  // surfaces when both failed, so a marketplace that is still failing is not
  // cleared by a plugin refresh that never touched it.
  const retryFailed = async () => {
    if (pluginsError) await refreshPlugins()
    if (marketplacesError) await refreshMarketplaces()
  }
  const refreshCopy =
    pluginsError && marketplacesError
      ? 'Could not refresh the plugins or the marketplaces, so what is below may be out of date.'
      : pluginsError
        ? 'Could not refresh the plugins, so the installed list may be out of date.'
        : 'Could not refresh the marketplaces, so Discover may be missing plugins.'

  const onTabKey = (event) => {
    const index = TABS.findIndex((item) => item.id === tab)
    const next = {
      ArrowLeft: (index + TABS.length - 1) % TABS.length,
      ArrowRight: (index + 1) % TABS.length,
      Home: 0,
      End: TABS.length - 1,
    }[event.key]
    if (!Number.isInteger(next)) return
    event.preventDefault()
    setTab(TABS[next].id)
    event.currentTarget.querySelectorAll('[role="tab"]')[next]?.focus()
  }

  return (
    <div className="panel pg-panel">
      <header className="pg-head">
        <div className="pg-tabs" role="tablist" aria-label="Plugins" onKeyDown={onTabKey}>
          {TABS.map((t) => (
            <button
              key={t.id}
              id={tabId(t.id)}
              type="button"
              role="tab"
              className="pg-tab"
              aria-selected={tab === t.id}
              aria-controls={panelId(t.id)}
              tabIndex={tab === t.id ? 0 : -1}
              onClick={() => setTab(t.id)}
            >
              {t.label}
              {t.id === 'installed' && <UpdateBadge />}
            </button>
          ))}
        </div>
        {tab === 'marketplaces' ? (
          <button type="button" className="dv-act primary pg-install-action" disabled={pluginCatalogPending}
            onClick={() => setAddingMarketplace(true)}>
            <Plus size={16} aria-hidden="true" />
            Add marketplace
          </button>
        ) : (
          <button type="button" className="dv-act primary pg-install-action" onClick={() => setInstalling({ entry: null })}>
            <Plus size={16} aria-hidden="true" />
            Install a plugin
          </button>
        )}
      </header>
      <div className="pg-toolbar-slot" ref={setToolbarHost} />

      {(pluginsError || marketplacesError) && (
        <p className="pn-error pg-refresh-error" role="alert">
          {refreshCopy}
          <button type="button" className="pn-btn" onClick={retryFailed}>
            Retry
          </button>
        </p>
      )}

      {/* Discover stays mounted across the tabs, hidden rather than dropped:
          its search, its two filters and its expanded sections are view
          state the user typed, and going to Installed to check something
          and coming back used to empty all of it. */}
      <div className="pg-stage" hidden={tab !== 'discover'} role="tabpanel" id={panelId('discover')} aria-labelledby={tabId('discover')}>
        {pluginCatalogPending ? <LoadingIndicator label="Loading plugins and marketplaces" skeleton /> : (
          <PluginDiscover
            onInstall={(entry) => setInstalling({ entry })}
            toolbarHost={toolbarHost}
            active={tab === 'discover'}
            onMarketplaces={() => setTab('marketplaces')}
            enablement={enablement}
          />
        )}
      </div>
      <div className="pg-stage pg-installed-stage" hidden={tab !== 'installed'} role="tabpanel" id={panelId('installed')} aria-labelledby={tabId('installed')}>
        {tab === 'installed' && (pluginCatalogPending ? <LoadingIndicator label="Loading installed plugins" skeleton /> : (
          <InstalledPlugins
            onDiscover={() => setTab('discover')}
            onUpdate={(entry) => setInstalling({ entry })}
            onReview={(source) => setInstalling({ source })}
            enablement={enablement}
          />
        ))}
      </div>
      <div className="pg-stage" hidden={tab !== 'marketplaces'} role="tabpanel" id={panelId('marketplaces')} aria-labelledby={tabId('marketplaces')}>
        {pluginCatalogPending ? <LoadingIndicator label="Loading marketplaces" skeleton /> :
          <PluginMarketplaces adding={addingMarketplace} onClose={() => setAddingMarketplace(false)} />}
      </div>

      {installing && (
        <InstallPluginModal entry={installing.entry} source={installing.source} onClose={() => setInstalling(null)} />
      )}
    </div>
  )
}

function sectionTop(panel, nav, target) {
  const inset = nav.offsetWidth >= nav.parentElement.clientWidth ? nav.offsetHeight : 12
  return target.getBoundingClientRect().top - panel.getBoundingClientRect().top + panel.scrollTop - inset
}

function InstalledJumps({ reviewCount, installedCount, builtinCount }) {
  const navRef = useRef(null)
  const [active, setActive] = useState(-1)
  const sections = [
    ...(reviewCount ? [['review', 'Needs review', reviewCount]] : []),
    ['plugins', 'Installed', installedCount],
    ...(builtinCount ? [['builtin', 'Built in', builtinCount]] : []),
  ]

  useLayoutEffect(() => {
    const nav = navRef.current
    const panel = nav.closest('.pg-panel')
    const content = nav.nextElementSibling
    const targets = [...content.querySelectorAll('[data-installed-section]')]
    const update = () => {
      const starts = targets.map(el => sectionTop(panel, nav, el))
      const max = panel.scrollHeight - panel.clientHeight
      const compact = nav.offsetWidth >= nav.parentElement.clientWidth
      setActive(compact && max <= nav.offsetHeight + 1 ? -1 : activeInstalledSection(starts, panel.scrollTop, max))
    }
    const observer = new ResizeObserver(update)
    observer.observe(panel)
    observer.observe(content)
    observer.observe(nav)
    panel.addEventListener('scroll', update)
    update()
    return () => {
      observer.disconnect()
      panel.removeEventListener('scroll', update)
    }
  }, [reviewCount, installedCount, builtinCount])

  function jump(id, index) {
    const nav = navRef.current
    const panel = nav.closest('.pg-panel')
    const target = panel.querySelector(`[data-installed-section="${id}"]`)
    const top = sectionTop(panel, nav, target)
    target.focus({ preventScroll: true })
    const reduced = document.documentElement.hasAttribute('data-reduce-motion') ||
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    panel.scrollTo({ top: index === 0 ? 0 : Math.ceil(top), behavior: reduced ? 'instant' : 'smooth' })
  }

  return (
    <nav ref={navRef} className="pg-installed-jumps" aria-label="Installed sections" hidden={active < 0}>
      {sections.map(([id, label, count], index) => (
        <button type="button" key={id} aria-current={active === index ? 'location' : undefined}
          onClick={() => jump(id, index)}>
          <span>{count}</span> {label}
        </button>
      ))}
    </nav>
  )
}

// Whether removing a plugin takes what it saved too: asked only when it has
// saved something here.
function SavedDataChoice({ id, checked, onChange, onKeep }) {
  const { api } = useConsole()
  const [saved, setSaved] = useState(false)
  useEffect(() => {
    let live = true
    const ask = async () => {
      try {
        const answer = await api.pluginStatus(id)
        if (live) setSaved(answer?.has_data === true)
      } catch {
        // A computer that cannot say keeps the data, as every removal does.
      }
    }
    ask()
    return () => {
      live = false
    }
  }, [api, id])
  return (
    <SmoothHeight>
      {saved && (
        // A press on the words must not take the focus, which would end the
        // question.
        <label className="pg-data-choice" onMouseDown={(e) => e.preventDefault()}>
          <input
            type="checkbox"
            checked={checked}
            onChange={(e) => onChange(e.target.checked)}
            onKeyDown={(e) => {
              if (e.key !== 'Escape') return
              e.preventDefault()
              e.stopPropagation()
              onKeep()
            }}
          />
          <span>
            Also delete what it saved on this computer
            <span className="pg-sub">
              {checked ? "This can't be undone." : 'Otherwise its data stays, and is there if you install it again.'}
            </span>
          </span>
        </label>
      )}
    </SmoothHeight>
  )
}

function InstalledPlugins({ onDiscover, onUpdate, onReview, enablement }) {
  const { plugins, catalog, marketplaces, projects, removePlugin, capabilities } = useConsole()
  // Which plugins have settings of their own, and where a JavaScript
  // plugin shows up in the app - both read from the install record.
  const pluginHost = usePlugins()
  const hasSettings = (id) => (pluginHost?.settingsPlugins ?? []).some((r) => r.plugin.id === id)
  const [confirmRemove, setConfirmRemove] = useState(null)
  // The arm ends when the row scrolls out of view or loses focus, so a first
  // press cannot outlive the user's attention (use-armed-row.js).
  const armWatch = useArmedRow(confirmRemove, setConfirmRemove)
  // Every removal keeps what the plugin saved unless it is ticked for that one.
  const [deleteData, setDeleteData] = useState(false)
  // The row whose removal is in flight. A second press used to start a
  // second delete and a second refresh, so the list could settle one
  // action behind; the pane disables the button and says what it is doing
  // instead.
  const [removing, setRemoving] = useState(null)
  const [error, setError] = useState(null)
  // The installed list's search. It narrows what the list draws and never
  // reorders it; plugins.js owns what a word may match.
  const [query, setQuery] = useState('')
  const [expanded, setExpanded] = useState(null)
  const builtin = plugins?.builtin ?? []
  const installed = plugins?.installed ?? []
  const shown = searchInstalled(installed, query)
  const filtering = query.trim().length > 0
  const entries = new Map((catalog?.entries ?? []).map((e) => [e.id, e]))
  const known = new Set((marketplaces ?? []).map((m) => m.name))
  const clashing = clashes(installed)
  // Waiting for this computer's review: a project's repo plugins (new, or
  // changed since they were approved) and the account's Global plugins
  // that are not here yet. Nothing in either list runs until reviewed.
  const found = plugins?.found ?? []
  const pending = plugins?.global_pending ?? []
  const nameOf = (id) => {
    const project = (projects ?? []).find((p) => p.id === id)
    return project ? projectName(project) : null
  }

  const run = async (action) => {
    setError(null)
    try {
      await action()
    } catch (err) {
      setError(plainInstallError(errorCopy(err)))
    }
  }
  const switchError = (id) => enablement.error?.id === id && (
    <p className="pn-error pg-switch-error" role="alert">{enablement.error.message}</p>
  )

  return (
    <>
    <InstalledJumps reviewCount={found.length + pending.length} installedCount={shown.length} builtinCount={builtin.length} />
    <div className="pg-installed-view">
      {clashing.map((c) => (
        <p key={c.name} className="pg-warn-block pg-clash">
          Two plugins named {c.name} are on: {c.ids.join(' and ')}. Their skills and commands share
          the name, so a Claude chat may mix them up. Turn one off to be sure.
        </p>
      ))}

      {(found.length > 0 || pending.length > 0) && (
        <>
          <h2 className="pn-section" data-installed-section="review" tabIndex={-1}>Waiting for your review</h2>
          <p className="pn-lead">Nothing here runs on this computer until you have seen what it asks for.</p>
          <div className="pn-list pg-list-full pn-list--tight">
            {found.map((f) => (
              <div className="pn-row pg-found" key={`${f.project}/${f.name}`}>
                <div className="pg-main">
                  <PluginIcon name={f.name} />
                  <div>
                    <div className="pn-name">{pluginTitle(f.name)}</div>
                    <div className="pn-detail">{reviewWaitingLine(f, nameOf(f.project))}</div>
                  </div>
                </div>
                <button
                  type="button"
                  className="pn-btn"
                  onClick={() => onReview({ kind: 'project', project: f.project, name: f.name })}
                >
                  Review
                </button>
              </div>
            ))}
            {pending.map((g) => (
              <div className="pn-row pg-found" key={g.id}>
                <div className="pg-main">
                  <PluginIcon name={g.name} id={g.id} category={entries.get(g.id)?.category} icon={entries.get(g.id)?.icon_data_url} />
                  <div>
                    <div className="pn-name">
                      {pluginTitle(g.name)}
                      {g.version && <span className="pg-version">{g.version}</span>}
                    </div>
                    <div className="pn-detail">{reviewWaitingLine({ ...g, kind: 'account' })}</div>
                  </div>
                </div>
                {/* Another device's removal only turned it off here: removing it
                    on this device, with its settings and secrets, is this
                    device's user's own word. */}
                {g.why === 'removed' ? (
                  <button type="button" className="pn-btn" onClick={() => run(() => removePlugin(g.id))}>
                    Remove it here
                  </button>
                ) : (
                  <button type="button" className="pn-btn" onClick={() => onReview({ kind: 'account', id: g.id })}>
                    Review
                  </button>
                )}
              </div>
            ))}
          </div>
        </>
      )}

      <section data-installed-section="plugins" aria-label="Installed plugins" tabIndex={-1}>
      {/* The list's one way in. A field over an empty list would be a control
          with nothing to act on, so it appears with the first installed
          plugin; its hint appears only once the list is long enough that a
          person scans it. Escape clears the query, then leaves the field, the
          way the Discover search and the sidebar search do. */}
      {installed.length > 0 && (
        <div className="pg-installed-toolbar">
          <div className="pg-search-box">
            <MagnifyingGlass size={15} className="pg-search-icon" />
            <input
              type="text"
              className="pg-search-input"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key !== 'Escape') return
                e.preventDefault()
                if (query) setQuery('')
                else e.currentTarget.blur()
              }}
              placeholder={installedSearchHint(installed.length)}
              spellCheck={false}
              autoComplete="off"
              aria-label="Search installed plugins"
            />
            {query && (
              <SearchResetButton variant="catalog" onClear={() => setQuery('')} />
            )}
          </div>
          {!filtering && (
            <p className="pg-installed-count">{installed.filter(p => p.enabled).length} of {installed.length} enabled</p>
          )}
          {filtering && shown.length > 0 && (
            <p className="pg-installed-count">{installedCountLine(shown.length, installed.length)}</p>
          )}
          {filtering && !shown.length && <p className="pg-installed-count">0 of {installed.length} shown</p>}
        </div>
      )}
      {installed.length === 0 && (
        <div className="pg-installed-empty">
          <PuzzlePiece size={26} weight="duotone" aria-hidden="true" />
          <p className="pn-empty">{INSTALLED_EMPTY_NONE}</p>
          <button type="button" className="pn-btn" onClick={onDiscover}>Browse plugins</button>
        </div>
      )}
      {/* A query that found nothing is not an empty list: it names the query
          rather than inviting an install. */}
      {filtering && installed.length > 0 && shown.length === 0 && (
        <div className="pg-installed-empty">
          <MagnifyingGlass size={22} aria-hidden="true" />
          <p className="pn-empty">{installedEmptyLine(query)}</p>
          <button type="button" className="pn-btn" onClick={() => setQuery('')}>Clear search</button>
        </div>
      )}
      <div className="pg-installed-list">
        {shown.map((p) => {
          const entry = entries.get(p.id)
          const orphaned = p.marketplace !== 'local' && !known.has(p.marketplace)
          const author = p.author ?? entry?.author
          const open = expanded === p.id
          const scope = scopeLabel(p, nameOf(p.project))
          const appProblem = appNote(p, capabilities?.harnesses)
          return (
            <div className="pg-installed-item" key={p.id}>
              <div className="pg-installed-line">
                <button className="pg-main pg-installed-summary" type="button" aria-expanded={open}
                  onClick={() => setExpanded(open ? null : p.id)}>
                  <PluginIcon
                    name={p.name}
                    id={p.id}
                    category={entry?.category}
                    icon={entry?.icon_data_url}
                    harness={p.harness?.id}
                    size={36}
                  />
                  <span className="pg-installed-copy">
                    <span className="pn-name">
                      {pluginTitle(p.name)}
                      {p.version && <span className="pg-version"> {p.version}</span>}
                      {/* The daemon lists this plugin's harness among the
                          installed plugins when the plugin declares one; the
                          chip says which list's row it also fills. */}
                      {p.harness && <span className="pg-badge-harness">App</span>}
                    </span>
                    <span className="pn-detail">{p.description ?? RUNTIME_LABEL[p.runtime]}</span>
                    {p.project && <span className="pg-sub">{scope}</span>}
                    {notSandboxed(p) && <span className="pg-chip pg-warn">Runs as you, not sandboxed</span>}
                  </span>
                  <CaretRight size={14} aria-hidden="true" />
                </button>
                <div className="pn-actions">
                  {updateOffered(entry) && (
                    <button type="button" className="pn-btn pg-update" onClick={() => onUpdate(entry)}>
                      Update{entry.version ? ` to ${entry.version}` : ''}
                    </button>
                  )}
                  <Toggle
                    variant="inline"
                    checked={p.enabled}
                    label={`Enable ${pluginTitle(p.name)} (${marketplaceName(p.marketplace)})`}
                    pending={enablement.pending}
                    onChange={() => enablement.set(p.id, !p.enabled)}
                  />
                </div>
              </div>
              {switchError(p.id)}
              {appProblem && <div className="pg-sub" role="status">{appProblem}</div>}
              {(open || !needsNewerApp(entry)) && blockedUpdateNote(entry) && <div className="pg-sub">{blockedUpdateNote(entry)}</div>}
              {orphaned && (
                <div className="pg-sub">Its marketplace was removed: it keeps working, with no more updates.</div>
              )}
              <PluginStatusLine
                plugin={p}
                setUp={Boolean(p.contributes?.start || p.contributes?.actions?.length)}
                onSetUp={hasSettings(p.id) ? () => pluginHost.openSettings(p.id) : null}
              />
              {p.process?.state === 'waiting' && (
                <div className="pg-sub">
                  Its program stopped by itself{p.process.error ? ` (${p.process.error})` : ''} and starts again on
                  its next use, after a short pause.
                </div>
              )}
              <MotionFold open={open}>{open && (
                <div className="pg-installed-detail">
                  <div className="pg-facts">
                    <span className="pg-chip">{RUNTIME_LABEL[p.runtime] ?? p.runtime}</span>
                    {scope && !p.project && <span className="pg-chip">{scope}</span>}
                    {(p.powers ?? []).map((w) => (
                      <span key={w} className="pg-chip">{POWER_SHORT[w] ?? w}</span>
                    ))}
                    {p.contributes?.start && <span className="pg-chip">Starts with RMA</span>}
                    {pluginHost?.records.get(p.id)?.ui.inputs.length > 0 && (
                      <span className="pg-chip">In the composer</span>
                    )}
                    {pluginHost?.records.get(p.id)?.ui.views.length > 0 && (
                      <span className="pg-chip">In the sidebar</span>
                    )}
                  </div>
                  <div className="pg-source pv">{sourceLabel(p.source)}</div>
                  {(author || p.marketplace !== 'local') && (
                    <div className="pg-sub">
                      {author && <span>By {author} </span>}
                      {p.marketplace !== 'local' && <span className="pg-badge-marketplace">{marketplaceName(p.marketplace)}</span>}
                    </div>
                  )}
                  <p>Turning off a plugin keeps its settings.</p>
                  <div
                    onBlur={(e) => {
                      if (!e.currentTarget.contains(e.relatedTarget)) armWatch.onBlur()
                    }}
                  >
                    <div className="pg-installed-controls">
                      {hasSettings(p.id) && (
                        <button type="button" className="pn-btn" onClick={() => pluginHost.openSettings(p.id)}>
                          Settings
                        </button>
                      )}
                      {confirmRemove === p.id || removing === p.id ? (
                        <button
                          type="button"
                          className="pn-btn pn-btn--danger"
                          ref={armWatch.buttonRef}
                          disabled={removing === p.id}
                          onClick={() => {
                            setConfirmRemove(null)
                            setRemoving(p.id)
                            run(() => removePlugin(p.id, { deleteData })).finally(() => setRemoving(null))
                          }}
                        >
                          {removing === p.id ? 'Removing…' : 'Remove it'}
                        </button>
                      ) : (
                        <button type="button" className="pn-btn" disabled={removing != null}
                          onClick={() => {
                            setDeleteData(false)
                            setConfirmRemove(p.id)
                          }}>
                          Remove
                        </button>
                      )}
                    </div>
                    {confirmRemove === p.id && (
                      <div className="pg-sub" role="alert">
                        Its folder on this computer is deleted.{' '}
                        {p.marketplace === 'local' || orphaned
                          ? 'Install it again from its folder, repo or archive to get it back.'
                          : 'Its marketplace still lists it, so it can be installed again from there.'}
                        {removeScopeNote(p) ? ` ${removeScopeNote(p)}` : ''}
                      </div>
                    )}
                    {confirmRemove === p.id && (
                      <SavedDataChoice id={p.id} checked={deleteData} onChange={setDeleteData} onKeep={() => setConfirmRemove(null)} />
                    )}
                  </div>
                </div>
              )}</MotionFold>
            </div>
          )
        })}
      </div>
      {error && <p className="pn-error" role="alert">{error}</p>}
      </section>
      {builtin.length > 0 && (
        <section className="pg-builtin" data-installed-section="builtin" aria-label="Built in" tabIndex={-1}>
          <h2 className="pn-section">Built in</h2>
          <p className="pn-lead">Off hides an app from every picker. Its chats keep working.</p>
          <div className="pg-builtin-grid">
            {builtin.map((p) => (
              <div className="pg-builtin-row" key={p.id}>
                <div className="pg-main">
                  <HarnessMark harness={p.id} size={22} />
                  <div>
                    <div className="pn-name">{p.name}</div>
                    <div className="pn-detail">{p.available ? p.version || 'Available' : 'Not installed'}</div>
                  </div>
                </div>
                <Toggle
                  variant="inline"
                  checked={p.enabled}
                  label={`Enable ${p.name}`}
                  pending={enablement.pending}
                  onChange={() => enablement.set(p.id, !p.enabled)}
                />
                {switchError(p.id)}
              </div>
            ))}
          </div>
        </section>
      )}
      <p className="pn-lead pg-mcp-note">Manage manually added servers in Settings → Apps &amp; integrations → MCP servers.</p>
    </div>
    </>
  )
}
