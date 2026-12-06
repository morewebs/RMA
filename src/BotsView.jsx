// Bots workspace view: sidebar-style list grouped by Needs You badge, Pinned,
// and Bots (plus Bot Groups preview with the 3-hop handoff cap), paired with
// BotHome (3 activity panels) and the 12-template gallery.
//
// Stitch-ready standalone view: reads `useConsole()` when mounted inside the
// shell, falls back gracefully to localStorage until daemon `/bots` routes are
// available, and keeps all persistence side-effects strictly outside React
// state updater callbacks (StrictMode safe).

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  MagnifyingGlass,
  Plus,
  PushPin,
  Robot,
  Sparkle,
  UploadSimple,
  UsersThree,
  X,
} from '@phosphor-icons/react'
import BotEditorModal from './BotEditorModal.jsx'
import BotHome from './BotHome.jsx'
import BotTemplateGallery from './BotTemplateGallery.jsx'
import {
  MAX_HANDOFF_HOPS,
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
  togglePinnedBot,
  undoMemory,
} from './bots.js'
import { pickable } from './harness-manager.js'
import { errorCopy } from './error-copy.js'
import { useConsole } from './state/console.jsx'
import './bots.css'

export default function BotsView({ onStartChat = null }) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null
  const allHarnesses = consoleState?.capabilities?.harnesses ?? []
  const availableApps = useMemo(() => allHarnesses.filter(pickable), [allHarnesses])
  const defaultAppId = availableApps[0]?.id ?? 'claude'

  const client = useMemo(() => createBotsClient({ api }), [api])
  const [workspace, setWorkspace] = useState(loadLocalBotsState)
  const workspaceRef = useRef(workspace)
  workspaceRef.current = workspace

  const [source, setSource] = useState('local-fallback')
  const [storageWarning, setStorageWarning] = useState(false)
  const [loadError, setLoadError] = useState(null)
  const [selectedId, setSelectedId] = useState(() => workspace.bots[0]?.config?.id ?? null)
  const [showGallery, setShowGallery] = useState(false)
  const [query, setQuery] = useState('')
  const [modal, setModal] = useState(null)
  const [groupDraft, setGroupDraft] = useState(null)

  useEffect(() => {
    let cancelled = false
    client
      .list()
      .then((res) => {
        if (cancelled) return
        workspaceRef.current = res.workspace
        setWorkspace(res.workspace)
        setSource(res.source)
        setLoadError(null)
        setSelectedId((current) => {
          if (current && res.workspace.bots.some((b) => b.config.id === current)) return current
          return res.workspace.bots[0]?.config?.id ?? null
        })
      })
      .catch((err) => {
        if (!cancelled) setLoadError(errorCopy(err))
      })
    return () => {
      cancelled = true
    }
  }, [client])

  // Apply and persist a local workspace change outside any setState updater.
  const applyWorkspace = useCallback((next, nextSource = null) => {
    workspaceRef.current = next
    setWorkspace(next)
    if (nextSource) setSource(nextSource)
    const ok = saveLocalBotsState(next)
    setStorageWarning(!ok)
  }, [])

  const saveBundle = useCallback(
    async (bundle) => {
      const current = workspaceRef.current
      const res = await client.saveBot(bundle, current)
      workspaceRef.current = res.workspace
      setWorkspace(res.workspace)
      setSource(res.source)
      setStorageWarning(!res.saved)
      setSelectedId(bundle.config.id)
      setShowGallery(false)
    },
    [client],
  )

  const deleteBot = useCallback(
    async (botId) => {
      const current = workspaceRef.current
      const res = await client.deleteBot(botId, current)
      workspaceRef.current = res.workspace
      setWorkspace(res.workspace)
      setSource(res.source)
      setStorageWarning(!res.saved)
      setSelectedId((prev) =>
        prev === botId ? res.workspace.bots[0]?.config?.id ?? null : prev,
      )
    },
    [client],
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

  const grouped = useMemo(
    () => groupBotsForSidebar(workspace.bots, workspace.pinned, query),
    [workspace.bots, workspace.pinned, query],
  )
  const existingIds = useMemo(() => workspace.bots.map((b) => b.config.id), [workspace.bots])
  const selectedBot = useMemo(
    () => workspace.bots.find((b) => b.config.id === selectedId) ?? null,
    [workspace.bots, selectedId],
  )

  const openFromTemplate = (template) => {
    const draft = createBotFromTemplate(template, {
      harnessId: defaultAppId,
      existingIds,
    })
    setModal({ bot: draft, tab: 'soul', isNew: true })
  }

  const openBlank = () => {
    const draft = createBotFromTemplate(null, {
      name: 'New Bot',
      harnessId: defaultAppId,
      existingIds,
    })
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

  const handleCreateGroup = (e) => {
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
    applyWorkspace({ ...current, groups: [...current.groups, nextGroup] })
    setGroupDraft(null)
  }

  const renderBotRow = (bundle) => {
    const cfg = bundle.config
    const needs = countNeedsYou(bundle)
    const isSelected = !showGallery && selectedId === cfg.id
    const isPinned = workspace.pinned.includes(cfg.id)
    const active = cfg.enabled && !cfg.paused
    return (
      <button
        key={cfg.id}
        type="button"
        className={`bt-row${isSelected ? ' is-active' : ''}`}
        aria-current={isSelected ? 'true' : undefined}
        onClick={() => {
          setShowGallery(false)
          setSelectedId(cfg.id)
        }}
      >
        <span className="bt-avatar bt-avatar--sm" aria-hidden="true">
          {cfg.avatar || cfg.name.slice(0, 2).toUpperCase()}
        </span>
        <span className="bt-row-copy">
          <span className="bt-row-name pv">{cfg.name}</span>
          <span className="bt-row-sub">
            @{cfg.handle}
            {!active && ' - paused'}
          </span>
        </span>
        {needs > 0 ? (
          <span className="bt-count is-accent" aria-label={`${needs} needing attention`}>
            {needs}
          </span>
        ) : isPinned ? (
          <PushPin size={11} weight="fill" className="bt-pin-mark" aria-hidden="true" />
        ) : (
          <span className={`bt-dot${active ? ' is-active' : ''}`} aria-hidden="true" />
        )}
      </button>
    )
  }

  return (
    <div className="bots-view">
      <aside className="bt-rail" aria-label="Bots list">
        <header className="bt-rail-head">
          <div className="bt-rail-title">
            <Robot size={17} weight="duotone" aria-hidden="true" />
            <span>Bots</span>
            {grouped.totalNeedsYou > 0 && (
              <span className="bt-count is-accent" title="Total threads needing you">
                {grouped.totalNeedsYou}
              </span>
            )}
          </div>
          <div className="bt-rail-btns">
            <button
              type="button"
              className="bt-icon-btn"
              onClick={openImport}
              title="Import bot folder"
              aria-label="Import bot folder"
            >
              <UploadSimple size={14} />
            </button>
            <button
              type="button"
              className="bt-icon-btn"
              onClick={() => setShowGallery(true)}
              title="New bot from template"
              aria-label="New bot from template"
            >
              <Plus size={14} weight="bold" />
            </button>
          </div>
        </header>

        <label className="bt-search bt-search--rail">
          <MagnifyingGlass size={13} aria-hidden="true" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault()
                if (query) setQuery('')
                else e.currentTarget.blur()
              }
            }}
            placeholder="Filter bots..."
            aria-label="Filter bots"
            spellCheck={false}
          />
          {query && (
            <button
              type="button"
              className="bt-search-clear"
              onClick={() => setQuery('')}
              aria-label="Clear bot filter"
            >
              <X size={11} weight="bold" />
            </button>
          )}
        </label>

        <div className="bt-rail-scroll">
          {grouped.needsYou.length > 0 && (
            <section className="bt-group" aria-label="Needs You">
              <div className="bt-group-label">
                <span>Needs You</span>
                <span className="bt-count is-accent">{grouped.totalNeedsYou}</span>
              </div>
              {grouped.needsYou.map(renderBotRow)}
            </section>
          )}

          {grouped.pinned.length > 0 && (
            <section className="bt-group" aria-label="Pinned bots">
              <div className="bt-group-label">
                <span>Pinned</span>
                <span className="bt-group-num">{grouped.pinned.length}</span>
              </div>
              {grouped.pinned.map(renderBotRow)}
            </section>
          )}

          <section className="bt-group" aria-label="All bots">
            <div className="bt-group-label">
              <span>Bots</span>
              <span className="bt-group-num">{grouped.bots.length}</span>
            </div>
            {workspace.bots.length === 0 ? (
              <p className="bt-rail-empty">
                No bots yet. Pick a starter template or import an existing bot folder.
              </p>
            ) : grouped.needsYou.length === 0 &&
              grouped.pinned.length === 0 &&
              grouped.bots.length === 0 ? (
              <p className="bt-rail-empty">No bots match &quot;{query}&quot;.</p>
            ) : (
              grouped.bots.map(renderBotRow)
            )}
          </section>

          <section className="bt-group bt-group--channels" aria-label="Bot Groups preview">
            <div className="bt-group-label">
              <span>
                <UsersThree size={11} aria-hidden="true" /> Bot Groups
              </span>
              {workspace.bots.length >= 2 && (
                <button
                  type="button"
                  className="bt-text-btn"
                  onClick={() =>
                    setGroupDraft(
                      groupDraft ? null : { name: '', bot_ids: workspace.bots.slice(0, 2).map((b) => b.config.id) },
                    )
                  }
                >
                  {groupDraft ? 'Cancel' : '+ Group'}
                </button>
              )}
            </div>

            {groupDraft && (
              <form className="bt-group-form" onSubmit={handleCreateGroup}>
                <input
                  type="text"
                  value={groupDraft.name}
                  onChange={(e) => setGroupDraft({ ...groupDraft, name: e.target.value })}
                  placeholder="Group name (e.g. Release crew)"
                  aria-label="New bot group name"
                  autoFocus
                />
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
                <button
                  type="submit"
                  className="bt-mini-btn"
                  disabled={!groupDraft.name.trim() || groupDraft.bot_ids.length === 0}
                >
                  Save group
                </button>
              </form>
            )}

            {workspace.groups.length === 0 ? (
              <p className="bt-rail-empty">
                Preview: pair bots for @mention handoffs (capped at {MAX_HANDOFF_HOPS} hops per
                item to stop loops).
              </p>
            ) : (
              workspace.groups.map((group) => (
                <div key={group.id} className="bt-group-card">
                  <div className="bt-group-card-head">
                    <span className="pv">{group.name}</span>
                    <button
                      type="button"
                      className="bt-icon-btn"
                      aria-label={`Remove group ${group.name}`}
                      onClick={() =>
                        applyWorkspace({
                          ...workspaceRef.current,
                          groups: workspaceRef.current.groups.filter((g) => g.id !== group.id),
                        })
                      }
                    >
                      <X size={10} />
                    </button>
                  </div>
                  <span className="bt-row-sub">
                    {group.bot_ids.length} {group.bot_ids.length === 1 ? 'bot' : 'bots'} - max{' '}
                    {MAX_HANDOFF_HOPS} hops
                  </span>
                </div>
              ))
            )}
          </section>
        </div>

        <footer className="bt-rail-foot">
          <button
            type="button"
            className={`bt-btn bt-rail-tpl-btn${showGallery ? ' is-on' : ''}`}
            onClick={() => setShowGallery((openNow) => !openNow)}
          >
            <Sparkle size={13} aria-hidden="true" />
            Starter templates (12)
          </button>
        </footer>
      </aside>

      <div className="bt-stage" role="region" aria-label="Bot workspace">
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

        {showGallery ? (
          <BotTemplateGallery
            onUseTemplate={openFromTemplate}
            onCreateBlank={openBlank}
            onOpenImport={openImport}
            onClose={selectedBot ? () => setShowGallery(false) : null}
          />
        ) : selectedBot ? (
          <BotHome
            bot={selectedBot}
            pinned={workspace.pinned.includes(selectedBot.config.id)}
            harnesses={allHarnesses}
            source={source}
            onTogglePin={(id) => applyWorkspace(togglePinnedBot(workspaceRef.current, id))}
            onTogglePause={(id) =>
              mutateBot(id, (bundle) => ({
                ...bundle,
                config: { ...bundle.config, paused: !bundle.config.paused },
              }))
            }
            onEdit={(tab) => setModal({ bot: selectedBot, tab, isNew: false })}
            onDelete={deleteBot}
            onReplyThread={(botId, threadId, text) =>
              mutateBot(botId, (bundle) => replyToBotThread(bundle, threadId, text))
            }
            onCloseThread={(botId, threadId) =>
              mutateBot(botId, (bundle) => closeBotThread(bundle, threadId))
            }
            onToggleAutomation={(botId, automationId) =>
              mutateBot(botId, (bundle) => toggleBotAutomation(bundle, automationId))
            }
            onPromoteSuggestion={(botId, suggestionId) =>
              mutateBot(botId, (bundle) => promoteSuggestionToAutomation(bundle, suggestionId))
            }
            onDismissSuggestion={(botId, suggestionId) =>
              mutateBot(botId, (bundle) => dismissBotSuggestion(bundle, suggestionId))
            }
            onUndoMemory={(botId) =>
              mutateBot(botId, (bundle) => undoMemory(bundle)?.bundle ?? bundle)
            }
            onStartChat={onStartChat}
          />
        ) : (
          <div className="bt-empty-stage">
            <header className="bt-empty-hero">
              <span className="bt-hero-icon" aria-hidden="true">
                <Robot size={24} weight="duotone" />
              </span>
              <h1>Bots</h1>
              <p>
                Create named background helpers backed by your installed Apps, with plain Markdown
                SOUL.md and MEMORY.md files, OS keychain connectors, fail-closed access lists, and
                1-click Undo history.
              </p>
              <div className="bt-empty-cta">
                <button type="button" className="bt-btn bt-btn--primary" onClick={openBlank}>
                  <Plus size={14} weight="bold" aria-hidden="true" />
                  Create blank bot
                </button>
                <button type="button" className="bt-btn" onClick={openImport}>
                  <UploadSimple size={14} aria-hidden="true" />
                  Import bot folder
                </button>
              </div>
            </header>

            <BotTemplateGallery
              onUseTemplate={openFromTemplate}
              onCreateBlank={openBlank}
              onOpenImport={openImport}
            />
          </div>
        )}
      </div>

      {modal && (
        <BotEditorModal
          open
          initialBot={modal.bot}
          initialTab={modal.tab}
          isNew={modal.isNew}
          existingIds={existingIds}
          harnesses={allHarnesses}
          availableApps={availableApps}
          onSave={saveBundle}
          onImportComplete={saveBundle}
          onClose={() => setModal(null)}
        />
      )}
    </div>
  )
}
