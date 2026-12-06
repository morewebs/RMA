// Unified cross-App SKILL.md manager: filter by Global vs Project scope,
// toggle skills on/off, inspect SKILL.md summary/body, and validate folder or
// HTTPS URL install drafts. StrictMode safe (all storage writes run outside
// React state updater callbacks).

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  BookOpen,
  CaretDown,
  CaretRight,
  FolderSimple,
  Globe,
  MagnifyingGlass,
  Plus,
  TrashSimple,
  X,
} from '@phosphor-icons/react'
import Toggle from './Toggle.jsx'
import { errorCopy } from './error-copy.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import {
  SKILL_SCOPES,
  STANDARD_SKILL_ROOTS,
  createSkillsClient,
  filterSkills,
  loadLocalSkills,
  removeSkillFromList,
  saveLocalSkills,
  upsertSkillInList,
  validateSkillInstallDraft,
} from './skills.js'
import { useConsole } from './state/console.jsx'
import './overhaul-panels.css'

const EMPTY_INSTALL = {
  sourceType: 'folder',
  source: '',
  name: '',
  scope: 'global',
  description: '',
}

export default function SkillsView({ projectPath = null, projectId = null }) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null
  const client = useMemo(() => createSkillsClient({ api }), [api])

  const [skills, setSkills] = useState(loadLocalSkills)
  const skillsRef = useRef(skills)
  skillsRef.current = skills

  const [source, setSource] = useState('local-fallback')
  const [storageWarning, setStorageWarning] = useState(false)
  const [error, setError] = useState(null)
  const [scope, setScope] = useState('all')
  const [query, setQuery] = useState('')
  const [expandedId, setExpandedId] = useState(null)
  const [installOpen, setInstallOpen] = useState(false)
  const [draft, setDraft] = useState(EMPTY_INSTALL)
  const [draftError, setDraftError] = useState(null)
  const [armedRemove, setArmedRemove] = useState(null)

  useEffect(() => {
    let cancelled = false
    client
      .list({ projectPath })
      .then((res) => {
        if (cancelled) return
        skillsRef.current = res.skills
        setSkills(res.skills)
        setSource(res.source)
        setError(null)
      })
      .catch((err) => {
        if (!cancelled) setError(errorCopy(err))
      })
    return () => {
      cancelled = true
    }
  }, [client, projectPath])

  const commitLocal = useCallback((next) => {
    skillsRef.current = next
    setSkills(next)
    const saved = saveLocalSkills(next)
    setStorageWarning(!saved)
  }, [])

  const handleToggle = useCallback(
    async (skill) => {
      setError(null)
      try {
        const res = await client.toggle(skill.id, !skill.enabled, skillsRef.current)
        skillsRef.current = res.skills
        setSkills(res.skills)
        setSource(res.source)
        setStorageWarning(!res.saved)
      } catch (err) {
        setError(errorCopy(err))
      }
    },
    [client],
  )

  const handleInstallSubmit = (e) => {
    e.preventDefault()
    const checked = validateSkillInstallDraft(draft)
    if (!checked.ok) {
      setDraftError(checked.error)
      return
    }
    const nextSkill = {
      ...checked.skill,
      project_id: checked.skill.scope === 'project' ? projectId : null,
    }
    const next = upsertSkillInList(skillsRef.current, nextSkill)
    commitLocal(next)
    setDraft(EMPTY_INSTALL)
    setDraftError(null)
    setInstallOpen(false)
    setExpandedId(nextSkill.id)
  }

  const handleRemove = (skillId) => {
    setArmedRemove(clearRow())
    if (expandedId === skillId) setExpandedId(null)
    commitLocal(removeSkillFromList(skillsRef.current, skillId))
  }

  const visible = useMemo(
    () => filterSkills(skills, { scope, query, projectId }),
    [skills, scope, query, projectId],
  )
  const enabledCount = useMemo(() => skills.filter((s) => s.enabled).length, [skills])

  return (
    <div className="op-page">
      <div className="op-wrap">
        <header className="op-head">
          <div>
            <h1>Skills</h1>
            <p>
              Discover and toggle cross-App <code>SKILL.md</code> instructions across{' '}
              {STANDARD_SKILL_ROOTS.join(', ')} and custom folders.
            </p>
          </div>
          <button
            type="button"
            className="op-btn op-btn--primary"
            onClick={() => {
              setDraftError(null)
              setInstallOpen((open) => !open)
            }}
          >
            <Plus size={14} weight="bold" aria-hidden="true" />
            {installOpen ? 'Close form' : 'Install skill'}
          </button>
        </header>

        {source === 'local-fallback' && (
          <p className="op-notice" role="status">
            Showing locally staged skills until daemon <code>/skills</code> discovery is connected.
          </p>
        )}
        {storageWarning && (
          <p className="op-notice" role="status">
            Could not save skill changes to local storage. Edits remain for this session only.
          </p>
        )}
        {error && (
          <p className="op-error" role="alert">
            {error}
          </p>
        )}

        {installOpen && (
          <form className="op-card op-form" onSubmit={handleInstallSubmit}>
            <div className="op-card-head">
              <h2>Add skill from folder or HTTPS URL</h2>
              <button
                type="button"
                className="op-icon-btn"
                onClick={() => setInstallOpen(false)}
                aria-label="Close install form"
              >
                <X size={14} weight="bold" />
              </button>
            </div>

            {draftError && (
              <p className="op-error" role="alert">
                {draftError}
              </p>
            )}

            <div className="op-pills" role="group" aria-label="Install source type">
              <button
                type="button"
                className={`op-pill${draft.sourceType === 'folder' ? ' is-on' : ''}`}
                aria-pressed={draft.sourceType === 'folder'}
                onClick={() => setDraft({ ...draft, sourceType: 'folder' })}
              >
                <FolderSimple size={12} aria-hidden="true" />
                Local folder
              </button>
              <button
                type="button"
                className={`op-pill${draft.sourceType === 'url' ? ' is-on' : ''}`}
                aria-pressed={draft.sourceType === 'url'}
                onClick={() => setDraft({ ...draft, sourceType: 'url' })}
              >
                <Globe size={12} aria-hidden="true" />
                HTTPS URL
              </button>
            </div>

            <div className="op-grid-2">
              <label className="op-field">
                <span>{draft.sourceType === 'url' ? 'Skill URL (https://)' : 'Folder path'}</span>
                <input
                  type="text"
                  className="op-mono"
                  value={draft.source}
                  onChange={(e) => {
                    setDraftError(null)
                    setDraft({ ...draft, source: e.target.value })
                  }}
                  placeholder={
                    draft.sourceType === 'url'
                      ? 'https://github.com/org/skills/tree/main/review'
                      : 'C:/Users/me/.agents/skills/my-skill'
                  }
                  spellCheck={false}
                />
              </label>
              <label className="op-field">
                <span>Display name (optional)</span>
                <input
                  type="text"
                  value={draft.name}
                  onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                  placeholder="Derived from folder or SKILL.md"
                />
              </label>
            </div>

            <div className="op-grid-2">
              <label className="op-field">
                <span>Summary (optional)</span>
                <input
                  type="text"
                  value={draft.description}
                  onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                  placeholder="When Apps should apply this skill"
                />
              </label>
              <div className="op-field">
                <span>Scope</span>
                <div className="op-pills" role="group" aria-label="Skill scope">
                  <button
                    type="button"
                    className={`op-pill${draft.scope === 'global' ? ' is-on' : ''}`}
                    aria-pressed={draft.scope === 'global'}
                    onClick={() => setDraft({ ...draft, scope: 'global' })}
                  >
                    Global
                  </button>
                  <button
                    type="button"
                    className={`op-pill${draft.scope === 'project' ? ' is-on' : ''}`}
                    aria-pressed={draft.scope === 'project'}
                    onClick={() => setDraft({ ...draft, scope: 'project' })}
                  >
                    Project
                  </button>
                </div>
              </div>
            </div>

            <div className="op-form-foot">
              <span className="op-hint">Validated locally before adding to your skill list.</span>
              <div className="op-btn-row">
                <button type="button" className="op-btn" onClick={() => setInstallOpen(false)}>
                  Cancel
                </button>
                <button type="submit" className="op-btn op-btn--primary">
                  Save skill
                </button>
              </div>
            </div>
          </form>
        )}

        <div className="op-toolbar">
          <label className="op-search">
            <MagnifyingGlass size={14} aria-hidden="true" />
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
              placeholder="Search skills..."
              aria-label="Search skills"
              spellCheck={false}
            />
            {query && (
              <button
                type="button"
                className="op-search-clear"
                onClick={() => setQuery('')}
                aria-label="Clear skill search"
              >
                <X size={12} weight="bold" />
              </button>
            )}
          </label>

          <div className="op-pills" role="group" aria-label="Filter by scope">
            {SKILL_SCOPES.map((entry) => (
              <button
                key={entry.id}
                type="button"
                className={`op-pill${scope === entry.id ? ' is-on' : ''}`}
                aria-pressed={scope === entry.id}
                onClick={() => setScope(entry.id)}
              >
                {entry.label}
              </button>
            ))}
          </div>

          <span className="op-stat">
            {enabledCount} of {skills.length} enabled
          </span>
        </div>

        {visible.length === 0 ? (
          <section className="op-empty-box">
            <BookOpen size={20} aria-hidden="true" />
            <p>
              {skills.length === 0
                ? 'No skills discovered yet. Place SKILL.md folders in .agents/skills, .claude/skills, or .codex/skills, or click Install skill.'
                : 'No skills match that filter.'}
            </p>
          </section>
        ) : (
          <ul className="op-list" aria-label="Discovered skills">
            {visible.map((skill) => {
              const expanded = expandedId === skill.id
              const armed = rowIsArmed(armedRemove, skill.id)
              return (
                <li key={skill.id} className="op-list-item">
                  <div className="op-row-main">
                    <button
                      type="button"
                      className="op-disclosure"
                      aria-expanded={expanded}
                      onClick={() => setExpandedId(expanded ? null : skill.id)}
                    >
                      {expanded ? (
                        <CaretDown size={12} weight="bold" aria-hidden="true" />
                      ) : (
                        <CaretRight size={12} weight="bold" aria-hidden="true" />
                      )}
                      <span className="op-row-copy">
                        <span className="op-row-title pv">{skill.name}</span>
                        {skill.description && (
                          <span className="op-row-desc pv">{skill.description}</span>
                        )}
                      </span>
                    </button>

                    <div className="op-row-trailing">
                      <span className={`op-chip${skill.scope === 'project' ? ' is-accent' : ''}`}>
                        {skill.scope === 'project' ? 'Project' : 'Global'}
                      </span>
                      <Toggle
                        checked={skill.enabled}
                        onChange={() => handleToggle(skill)}
                        label={`${skill.enabled ? 'Disable' : 'Enable'} ${skill.name}`}
                      />
                      {skill.custom &&
                        (armed ? (
                          <button
                            type="button"
                            className="op-btn op-btn--danger op-btn--xs"
                            autoFocus
                            onBlur={() => setArmedRemove(clearRow())}
                            onKeyDown={(e) => {
                              if (e.key === 'Escape') {
                                e.preventDefault()
                                setArmedRemove(clearRow())
                              }
                            }}
                            onClick={() => handleRemove(skill.id)}
                          >
                            Remove?
                          </button>
                        ) : (
                          <button
                            type="button"
                            className="op-icon-btn op-icon-btn--danger"
                            aria-label={`Remove ${skill.name}`}
                            title="Remove custom skill"
                            onClick={() => setArmedRemove(armRow(armedRemove, skill.id))}
                          >
                            <TrashSimple size={13} />
                          </button>
                        ))}
                    </div>
                  </div>

                  {expanded && (
                    <div className="op-row-detail">
                      <div className="op-meta-row">
                        <span className="op-chip op-mono">{skill.id}</span>
                        {skill.root && <span className="op-chip op-mono pv">{skill.root}</span>}
                        {skill.path && skill.path !== skill.root && (
                          <span className="op-chip op-mono pv">{skill.path}</span>
                        )}
                      </div>
                      {skill.body ? (
                        <pre className="op-code-preview pv">{skill.body}</pre>
                      ) : (
                        <p className="op-hint">
                          Apps without a native skill folder receive this skill&apos;s summary in
                          their system brief when enabled.
                        </p>
                      )}
                    </div>
                  )}
                </li>
              )
            })}
          </ul>
        )}
      </div>
    </div>
  )
}
