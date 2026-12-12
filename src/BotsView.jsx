// Bots workspace view: single-column console layout (no double sidebar) with
// clean tabs for Bots, Templates, and Bot Groups, plus drill-in BotHome detail
// and the streamlined BotEditorModal.
//
// Reads `useConsole()` when mounted inside the shell, falls back gracefully to
// localStorage until daemon `/bots` routes are available, and keeps all
// persistence side-effects strictly outside React state updater callbacks.

import { PanelSkeleton } from './web/ConsoleSkeleton.jsx'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowRight,
  ChatCircleDots,
  Eye,
  EyeSlash,
  Globe,
  MagnifyingGlass,
  Plus,
  PushPin,
  UploadSimple,
  X,
} from '@phosphor-icons/react'
import BotEditorModal from './BotEditorModal.jsx'
import BotFace from './BotFace.jsx'
import { botFace, faceAvatar } from './bot-faces.js'
import BotHome from './BotHome.jsx'
import BotTemplateGallery from './BotTemplateGallery.jsx'
import { HarnessMark } from './brand-marks.jsx'
import {
  MAX_HANDOFF_HOPS,
  STARTER_TEMPLATES,
  backendDisplayLabel,
  closeBotThread,
  countNeedsYou,
  createBotFromTemplate,
  createBotsClient,
  dismissBotSuggestion,
  groupBotsForSidebar,
  loadLocalBotsState,
  promoteSuggestionToAutomation,
  replyToBotThread,
  saveLocalBotsState,
  slugifyBotId,
  toggleBotAutomation,
} from './bots.js'
import { pickable } from './harness-manager.js'
import { harnessLabel } from './harness-names.js'
import { errorCopy } from './error-copy.js'
import { useConsole } from './state/console.jsx'
import './bots.css'

const VIEWS = [
  { id: 'bots', label: 'Roster' },
  { id: 'templates', label: 'Templates' },
  { id: 'groups', label: 'Groups' },
]

export default function BotsView({ onStartChat = null, onStartGroupChat = null, searchTarget = null }) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null
  const allHarnesses = consoleState?.capabilities?.harnesses ?? []
  const availableApps = useMemo(() => allHarnesses.filter(pickable), [allHarnesses])
  const defaultAppId = availableApps[0]?.id ?? 'claude'

  const client = useMemo(() => createBotsClient({ api }), [api])
  const [workspace, setWorkspace] = useState(loadLocalBotsState)
  const [readClient, setReadClient] = useState(null)
  const botsPending = globalThis.window?.__OPENREMOTE_WEB__ && readClient !== client && !workspace.bots.length
  const workspaceRef = useRef(workspace)
  workspaceRef.current = workspace

  const [storageWarning, setStorageWarning] = useState(false)
  const [loadError, setLoadError] = useState(null)
  const [selectedId, setSelectedId] = useState(null)
  const [view, setView] = useState('bots')
  const [query, setQuery] = useState('')
  const [showHidden, setShowHidden] = useState(false)
  const [modal, setModal] = useState(null)
  const [groupDraft, setGroupDraft] = useState(null)
  const searchTargetId = searchTarget?.record
  const searchedBotExists = workspace.bots.some(({ config }) => config.id === searchTargetId)
  useEffect(() => {
    if (!searchedBotExists) return
    setView('bots')
    setSelectedId(searchTargetId)
  }, [searchTarget, searchTargetId, searchedBotExists])

  useEffect(() => {
    let cancelled = false
    client
      .list()
      .then((res) => {
        if (cancelled) return
        workspaceRef.current = res.workspace
        setWorkspace(res.workspace)
        setReadClient(client)
        setLoadError(null)
        setSelectedId((current) => {
          if (current && res.workspace.bots.some((b) => b.config.id === current)) return current
          return null
        })
      })
      .catch((err) => {
        if (!cancelled) {
          setReadClient(client)
          setLoadError(errorCopy(err))
        }
      })
    return () => {
      cancelled = true
    }
  }, [client])

  // Apply a daemon or local workspace result strictly outside React setState updaters.
  const commitWorkspace = useCallback((next, { saved = true, persistLocal = false } = {}) => {
    workspaceRef.current = next
    setWorkspace(next)
    if (persistLocal) {
      const ok = saveLocalBotsState(next)
      setStorageWarning(!ok)
    } else {
      setStorageWarning(!saved)
    }
  }, [])

  const saveBundle = useCallback(
    async (bundle) => {
      const current = workspaceRef.current
      const res = await client.saveBot(bundle, current)
      commitWorkspace(res.workspace, { saved: res.saved })
      setLoadError(null)
      setSelectedId(bundle.config.id)
      setView('bots')
    },
    [client, commitWorkspace],
  )

  const deleteBot = useCallback(
    async (botId) => {
      try {
        const current = workspaceRef.current
        const res = await client.deleteBot(botId, current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
        setSelectedId((prev) => (prev === botId ? null : prev))
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const mutateBot = useCallback(
    async (botId, transform) => {
      const current = workspaceRef.current
      const existing = current.bots.find((item) => item.config.id === botId)
      if (!existing) return
      const updated = transform(existing)
      if (!updated || updated === existing) return
      try {
        await saveBundle(updated)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [saveBundle],
  )

  const handleUndoMemory = useCallback(
    async (botId) => {
      try {
        const res = await client.undoMemory(botId, workspaceRef.current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const handleDuplicate = useCallback(
    async (botId) => {
      try {
        const res = await client.duplicateBot(botId, {}, workspaceRef.current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
        if (res.bot?.config?.id) setSelectedId(res.bot.config.id)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const handleResetMemory = useCallback(
    async (botId) => {
      try {
        const res = await client.resetMemory(botId, workspaceRef.current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const handleTogglePin = useCallback(
    async (botId) => {
      const current = workspaceRef.current
      const bot = current.bots.find((b) => b.config.id === botId)
      const currentlyPinned = current.pinned.includes(botId) || Boolean(bot?.preferences?.pinned)
      try {
        const res = await client.updatePreferences(botId, { pinned: !currentlyPinned }, current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const handleToggleHide = useCallback(
    async (botId) => {
      const current = workspaceRef.current
      const bot = current.bots.find((b) => b.config.id === botId)
      const currentlyHidden = Boolean(bot?.preferences?.hidden)
      try {
        const res = await client.updatePreferences(botId, { hidden: !currentlyHidden }, current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const handleRespondQuestion = useCallback(
    async (botId, qid, reply) => {
      try {
        const res = await client.respondQuestion(botId, qid, reply, workspaceRef.current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const handleDismissQuestion = useCallback(
    async (botId, qid) => {
      try {
        const res = await client.dismissQuestion(botId, qid, workspaceRef.current)
        commitWorkspace(res.workspace, { saved: res.saved })
        setLoadError(null)
      } catch (err) {
        setLoadError(errorCopy(err))
      }
    },
    [client, commitWorkspace],
  )

  const handleSaveGuardRules = useCallback(
    async (botId, rules) => {
      const res = await client.saveGuardRules(botId, rules, workspaceRef.current)
      commitWorkspace(res.workspace, { saved: res.saved })
      setLoadError(null)
      return res
    },
    [client, commitWorkspace],
  )

  const grouped = useMemo(
    () => groupBotsForSidebar(workspace.bots, workspace.pinned, query, { showHidden }),
    [workspace.bots, workspace.pinned, query, showHidden],
  )
  const existingIds = useMemo(() => workspace.bots.map((b) => b.config.id), [workspace.bots])
  const botsById = useMemo(
    () => new Map(workspace.bots.map((b) => [b.config.id, b])),
    [workspace.bots],
  )
  const selectedBot = useMemo(
    () => (selectedId ? workspace.bots.find((b) => b.config.id === selectedId) ?? null : null),
    [workspace.bots, selectedId],
  )
  const featuredTemplates = STARTER_TEMPLATES.slice(0, 3)
  const firstBot = view === 'bots' && workspace.bots.length === 0

  const openFromTemplate = (template) => {
    const draft = createBotFromTemplate(template, {
      harnessId: defaultAppId,
      existingIds,
    })
    draft.config.avatar = faceAvatar(botFace(template.id).id)
    setModal({ bot: draft, tab: 'soul', isNew: true, templateName: template.name })
  }

  const openBlank = () => {
    const draft = createBotFromTemplate(null, {
      harnessId: defaultAppId,
      existingIds,
    })
    draft.config = { ...draft.config, name: '', avatar: faceAvatar('01') }
    draft.soul_md = ''
    setModal({ bot: draft, tab: 'soul', isNew: true })
  }

  const openImport = () => {
    const draft = createBotFromTemplate(null, {
      name: 'Imported Bot',
      harnessId: defaultAppId,
      existingIds,
    })
    setModal({ bot: draft, tab: 'import', isNew: true })
  }

  const handleCreateGroup = async (e) => {
    e.preventDefault()
    if (!groupDraft?.name?.trim()) return
    const current = workspaceRef.current
    const name = groupDraft.name.trim()
    const id = slugifyBotId(`${name}-${current.groups.length + 1}`)
    const nextGroup = {
      id,
      name,
      bot_ids: groupDraft.bot_ids ?? [],
      note: `Shared bot channel (max ${MAX_HANDOFF_HOPS} handoff hops)`,
    }
    try {
      const res = await client.saveGroup(nextGroup, current)
      commitWorkspace(res.workspace, { saved: res.saved })
      setLoadError(null)
      setGroupDraft(null)
    } catch (err) {
      setLoadError(errorCopy(err))
    }
  }

  const handleDeleteGroup = async (groupId) => {
    try {
      const res = await client.deleteGroup(groupId, workspaceRef.current)
      commitWorkspace(res.workspace, { saved: res.saved })
      setLoadError(null)
    } catch (err) {
      setLoadError(errorCopy(err))
    }
  }

  const launchGroupChat = (group, groupBots) => {
    if (onStartGroupChat) {
      onStartGroupChat(group, groupBots)
      return
    }
    if (onStartChat && groupBots.length > 0) {
      onStartChat({
        ...groupBots[0],
        group,
        group_bots: groupBots,
      })
    }
  }

  const renderBotRow = (bundle) => {
    const cfg = bundle.config
    const needs = countNeedsYou(bundle)
    const isPinned = workspace.pinned.includes(cfg.id) || Boolean(bundle.preferences?.pinned)
    const isHidden = Boolean(bundle.preferences?.hidden)
    const active = cfg.enabled && !cfg.paused
    const isRemote = cfg.backend?.kind === 'remote_ag_ui' || cfg.backend?.kind === 'remote_mastra'
    const appName = harnessLabel(cfg.harness_id, allHarnesses) || cfg.harness_id
    const runtimeLabel = backendDisplayLabel(cfg, appName)
    const connectorsCount = (bundle.connectors?.connectors ?? []).filter((c) => c.enabled).length

    return (
      <div key={cfg.id} className={`bt-list-row${isHidden ? ' is-hidden-bot' : ''}`}>
        <button
          type="button"
          className="bt-list-main"
          onClick={() => setSelectedId(cfg.id)}
        >
          <BotFace botId={cfg.id} avatar={cfg.avatar} dim={!active || isHidden} />
          <span className="bt-list-copy">
            <span className="bt-list-title-row">
              <span className="bt-list-name pv">{cfg.name}</span>
              <span className="bt-handle">@{cfg.handle}</span>
              {isPinned && (
                <PushPin size={11} weight="fill" className="bt-pin-mark" aria-hidden="true" />
              )}
              {isHidden && (
                <EyeSlash size={11} className="bt-pin-mark" aria-hidden="true" />
              )}
            </span>
            <span className="bt-list-meta">
              {isRemote ? (
                <Globe size={12} aria-hidden="true" />
              ) : (
                cfg.harness_id && <span aria-hidden="true"><HarnessMark harness={cfg.harness_id} size={12} /></span>
              )}
              <span>{runtimeLabel}</span>
              <span className="bt-sep" aria-hidden="true">·</span>
              <span className={active ? 'bt-state-active' : 'bt-state-muted'}>
                {!cfg.enabled ? 'Disabled' : cfg.paused ? 'Paused' : 'Active'}
              </span>
              {isHidden && (
                <>
                  <span className="bt-sep" aria-hidden="true">·</span>
                  <span className="bt-state-muted">Hidden</span>
                </>
              )}
              {connectorsCount > 0 && (
                <>
                  <span className="bt-sep" aria-hidden="true">·</span>
                  <span>
                    {connectorsCount} {connectorsCount === 1 ? 'connector' : 'connectors'}
                  </span>
                </>
              )}
            </span>
          </span>
        </button>

        <div className="bt-list-trailing">
          {needs > 0 && (
            <span className="bt-count is-accent" title="Waiting on you">
              {needs}
            </span>
          )}
          {onStartChat && (
            <button
              type="button"
              className="bt-btn bt-btn--sm"
              onClick={() => onStartChat(bundle)}
            >
              Chat
            </button>
          )}
        </div>
      </div>
    )
  }

  return (
    <div className="bots-view">
      <div className="bt-page">
        {storageWarning && (
          <p className="bt-notice" role="status">
            Could not write bots workspace to local storage. Changes stay only for this session.
          </p>
        )}
        {loadError && (
          <p className="bt-modal-error" role="alert">
            {loadError}
          </p>
        )}

        {selectedBot ? (
          <BotHome
            bot={selectedBot}
            pinned={workspace.pinned.includes(selectedBot.config.id) || Boolean(selectedBot.preferences?.pinned)}
            allBots={workspace.bots}
            harnesses={allHarnesses}
            onBack={() => setSelectedId(null)}
            onTogglePin={handleTogglePin}
            onToggleHide={handleToggleHide}
            onDuplicate={handleDuplicate}
            onTogglePause={(id) =>
              mutateBot(id, (bundle) => ({
                ...bundle,
                config: { ...bundle.config, paused: !bundle.config.paused },
              }))
            }
            onEdit={(tab) => setModal({ bot: selectedBot, tab, isNew: false })}
            onDelete={deleteBot}
            onResetMemory={handleResetMemory}
            onReplyThread={(botId, threadId, text) =>
              mutateBot(botId, (bundle) => replyToBotThread(bundle, threadId, text))
            }
            onCloseThread={(botId, threadId) =>
              mutateBot(botId, (bundle) => closeBotThread(bundle, threadId))
            }
            onRespondQuestion={handleRespondQuestion}
            onDismissQuestion={handleDismissQuestion}
            onToggleAutomation={(botId, automationId) =>
              mutateBot(botId, (bundle) => toggleBotAutomation(bundle, automationId))
            }
            onPromoteSuggestion={(botId, suggestionId) =>
              mutateBot(botId, (bundle) => promoteSuggestionToAutomation(bundle, suggestionId))
            }
            onDismissSuggestion={(botId, suggestionId) =>
              mutateBot(botId, (bundle) => dismissBotSuggestion(bundle, suggestionId))
            }
            onUndoMemory={handleUndoMemory}
            onSaveGuardRules={handleSaveGuardRules}
            onListBoundaries={client.listBoundaries}
            onSaveBoundaries={client.saveBoundaries}
            onTranslateBoundary={client.translateBoundary}
            onCheckWhatIf={client.checkWhatIf}
            onExportAuditCsv={client.exportAuditCsv}
            onStartChat={onStartChat}
          />
        ) : (
          <div className="bt-workspace">
            <header className="bt-page-head">
              <h1>Bots</h1>
              <div className="bt-head-actions">
                <button type="button" className="bt-btn bt-btn--quiet" onClick={openImport}>
                  <UploadSimple size={16} aria-hidden="true" />
                  Import bot
                </button>
                {!firstBot && (
                  <button type="button" className="bt-btn bt-btn--primary" onClick={openBlank}>
                    <Plus size={16} aria-hidden="true" />
                    New bot
                  </button>
                )}
              </div>
            </header>

            <div className="bt-tabs" role="group" aria-label="Bots sections">
              {VIEWS.map((item) => (
                <button key={item.id} type="button" aria-pressed={view === item.id}
                  className={`bt-nav-tab${view === item.id ? ' is-on' : ''}`}
                  onClick={() => setView(item.id)}>
                  {item.label}
                </button>
              ))}
            </div>

            {view === 'bots' && (botsPending ? <PanelSkeleton label="Loading bots" /> : firstBot ? (
              <div className="bt-empty-state">
                <section className="bt-signal" aria-labelledby="bt-first-title">
                  <div className="bt-signal-story">
                    <h2 id="bt-first-title">Give a bot <br />a job.</h2>
                    <p>Decide what it should do and when it needs to ask you. Its instructions and memory stay with it.</p>
                    <button type="button" className="bt-btn bt-btn--primary" onClick={openBlank}>
                      <Plus size={17} aria-hidden="true" />
                      Create a bot
                    </button>
                  </div>
                  <div className="bt-signal-scene" aria-hidden="true">
                    <BotFace avatar="@02" className="bt-signal-relay" />
                    <BotFace avatar="@03" className="bt-signal-beacon" />
                    <BotFace avatar="@01" className="bt-signal-scout" />
                  </div>
                </section>

                <section className="bt-quick-starters" aria-label="Starter templates">
                  <div className="bt-section-head">
                    <h3>Start with a job in mind</h3>
                    <button type="button" className="bt-text-btn" onClick={() => setView('templates')}>
                      See all templates <ArrowRight size={15} aria-hidden="true" />
                    </button>
                  </div>
                  <BotTemplateGallery templates={featuredTemplates} onUseTemplate={openFromTemplate} compact />
                </section>
              </div>
            ) : (
              <div className="bt-list-wrap">
                {(workspace.bots.length > 3 || grouped.hiddenCount > 0) && (
                  <div className="bt-roster-bar">
                    {workspace.bots.length > 3 && (
                      <label className="bt-search">
                        <MagnifyingGlass size={16} aria-hidden="true" />
                        <input type="search" value={query} onChange={(e) => setQuery(e.target.value)}
                          placeholder="Find a bot" aria-label="Find a bot" spellCheck={false} />
                        {query && (
                          <button type="button" className="bt-search-clear" onClick={() => setQuery('')}
                            aria-label="Clear bot filter"><X size={14} aria-hidden="true" /></button>
                        )}
                      </label>
                    )}
                    {grouped.hiddenCount > 0 && (
                      <button
                        type="button"
                        className={`bt-cat-pill bt-hidden-toggle${showHidden ? ' is-on' : ''}`}
                        aria-pressed={showHidden}
                        onClick={() => setShowHidden((current) => !current)}
                      >
                        {showHidden ? <Eye size={13} aria-hidden="true" /> : <EyeSlash size={13} aria-hidden="true" />}
                        {showHidden ? `Showing hidden (${grouped.hiddenCount})` : `Show hidden (${grouped.hiddenCount})`}
                      </button>
                    )}
                  </div>
                )}
                {[
                  { title: 'Needs you', rows: grouped.needsYou, count: grouped.totalNeedsYou },
                  { title: 'Pinned', rows: grouped.pinned },
                  { title: 'All bots', rows: grouped.bots },
                ].map(({ title, rows, count }) => rows.length > 0 && (
                  <section key={title} className="bt-section" aria-label={title}>
                    <div className="bt-section-head">
                      <h2>{title}</h2>
                      {count > 0 && <span className="bt-count is-accent">{count}</span>}
                    </div>
                    <div className="bt-list">{rows.map(renderBotRow)}</div>
                  </section>
                ))}
                {grouped.needsYou.length === 0 && grouped.pinned.length === 0 && grouped.bots.length === 0 && (
                  query ? (
                    <div className="bt-empty-line-row">
                      <p className="bt-empty-line">No bots match “{query}”.</p>
                      <button type="button" className="bt-btn bt-btn--sm" onClick={() => setQuery('')}>Clear filter</button>
                    </div>
                  ) : grouped.hiddenCount > 0 && !showHidden ? (
                    <div className="bt-empty-line-row">
                      <p className="bt-empty-line">All {grouped.hiddenCount} bots are hidden.</p>
                      <button type="button" className="bt-btn bt-btn--sm" onClick={() => setShowHidden(true)}>
                        Show hidden
                      </button>
                    </div>
                  ) : null
                )}
              </div>
            ))}

            {view === 'templates' && <BotTemplateGallery onUseTemplate={openFromTemplate} />}

            {view === 'groups' && (
              <section className="bt-groups-panel" aria-label="Bot Groups">
                <div className="bt-section-head">
                  <div>
                    <h2>Bot Groups</h2>
                    <p className="bt-section-sub">
                      Pass work between bots with @mentions. Up to {MAX_HANDOFF_HOPS} handoffs per item.
                    </p>
                  </div>
                  {workspace.bots.length >= 2 && (
                    <button
                      type="button"
                      className="bt-btn bt-btn--sm"
                      onClick={() =>
                        setGroupDraft(
                          groupDraft
                            ? null
                            : {
                                name: '',
                                bot_ids: workspace.bots.slice(0, 2).map((b) => b.config.id),
                              },
                        )
                      }
                    >
                      {groupDraft ? 'Cancel' : 'New group'}
                    </button>
                  )}
                </div>

                {groupDraft && (
                  <form className="bt-group-form" onSubmit={handleCreateGroup}>
                    <label className="bt-field">
                      <span>Group name</span>
                      <input
                        type="text"
                        value={groupDraft.name}
                        onChange={(e) => setGroupDraft({ ...groupDraft, name: e.target.value })}
                        placeholder="Release crew"
                        aria-label="New bot group name"
                        autoFocus
                      />
                    </label>
                    <div className="bt-group-checks">
                      {workspace.bots.map((bundle) => {
                        const id = bundle.config.id
                        const checked = groupDraft.bot_ids.includes(id)
                        return (
                          <button
                            key={id}
                            type="button"
                            className={`bt-cat-pill${checked ? ' is-on' : ''}`}
                            aria-pressed={checked}
                            onClick={() =>
                              setGroupDraft({
                                ...groupDraft,
                                bot_ids: checked
                                  ? groupDraft.bot_ids.filter((x) => x !== id)
                                  : [...groupDraft.bot_ids, id],
                              })
                            }
                          >
                            @{bundle.config.handle}
                          </button>
                        )
                      })}
                    </div>
                    <div className="bt-form-foot">
                      <button
                        type="submit"
                        className="bt-btn bt-btn--primary bt-btn--sm"
                        disabled={!groupDraft.name.trim() || groupDraft.bot_ids.length === 0}
                      >
                        Save group
                      </button>
                    </div>
                  </form>
                )}

                {workspace.groups.length === 0 ? (
                  <div className="bt-empty-box">
                    <p>
                      {workspace.bots.length < 2
                        ? 'Create at least two bots to pair them into a handoff group.'
                        : 'No bot groups yet.'}
                    </p>
                    {workspace.bots.length < 2 ? (
                      <button type="button" className="bt-btn bt-btn--sm" onClick={openBlank}>
                        Create a bot
                      </button>
                    ) : !groupDraft ? (
                      <button
                        type="button"
                        className="bt-btn bt-btn--sm"
                        onClick={() =>
                          setGroupDraft({
                            name: '',
                            bot_ids: workspace.bots.slice(0, 2).map((b) => b.config.id),
                          })
                        }
                      >
                        New group
                      </button>
                    ) : null}
                  </div>
                ) : (
                  <div className="bt-list">
                    {workspace.groups.map((group) => {
                      const groupBots = (group.bot_ids ?? [])
                        .map((id) => botsById.get(id))
                        .filter(Boolean)
                      const handles = groupBots.map((b) => `@${b.config.handle}`).join(', ')
                      return (
                        <div key={group.id} className="bt-list-row">
                          <div className="bt-list-copy">
                            <span className="bt-list-name pv">{group.name}</span>
                            <span className="bt-list-meta">
                              <span>
                                {group.bot_ids.length} {group.bot_ids.length === 1 ? 'bot' : 'bots'}
                              </span>
                              {handles && (
                                <>
                                  <span className="bt-sep" aria-hidden="true">·</span>
                                  <span className="bt-mono">{handles}</span>
                                </>
                              )}
                              <span className="bt-sep" aria-hidden="true">·</span>
                              <span>max {MAX_HANDOFF_HOPS} hops</span>
                            </span>
                          </div>
                          <div className="bt-list-trailing">
                            {(onStartGroupChat || onStartChat) && groupBots.length > 0 && (
                              <button
                                type="button"
                                className="bt-btn bt-btn--sm"
                                onClick={() => launchGroupChat(group, groupBots)}
                              >
                                <ChatCircleDots size={13} aria-hidden="true" />
                                Open group chat
                              </button>
                            )}
                            <button
                              type="button"
                              className="bt-icon-btn bt-icon-btn--danger"
                              aria-label={`Remove group ${group.name}`}
                              title="Remove group"
                              onClick={() => handleDeleteGroup(group.id)}
                            >
                              <X size={14} aria-hidden="true" />
                            </button>
                          </div>
                        </div>
                      )
                    })}
                  </div>
                )}
              </section>
            )}
          </div>
        )}
      </div>

      {modal && (
        <BotEditorModal
          open
          initialBot={modal.bot}
          initialTab={modal.tab}
          templateName={modal.templateName}
          onBrowseTemplates={() => { setModal(null); setView('templates') }}
          isNew={modal.isNew}
          existingIds={existingIds}
          allBots={workspace.bots}
          harnesses={allHarnesses}
          availableApps={availableApps}
          modelsFor={consoleState?.modelsFor}
          connectionState={consoleState?.connection?.state}
          onTestConnection={client.testConnection}
          onListSecretRefs={client.listSecretRefs}
          onSetSecret={client.setSecret}
          onDeleteSecret={client.deleteSecret}
          onSave={saveBundle}
          onImportComplete={saveBundle}
          onClose={() => setModal(null)}
        />
      )}
    </div>
  )
}
