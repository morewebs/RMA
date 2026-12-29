// Unified cross-App SKILL.md manager: filter by Global vs Project scope,
// toggle skills on/off, inspect SKILL.md summary/body, and validate folder or
// HTTPS URL install drafts. StrictMode safe (all storage writes run outside
// React state updater callbacks).

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  CaretDown,
  CaretRight,
  BookOpen,
  FolderSimple,
  Globe,
  MagnifyingGlass,
  Plus,
  X,
} from '@phosphor-icons/react'
import Toggle from './Toggle.jsx'
import { PanelSkeleton } from './web/ConsoleSkeleton.jsx'
import { errorCopy } from './error-copy.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import {
  SKILL_SCOPES,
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
import MotionFold from './MotionFold.jsx'

const EMPTY_INSTALL = {
  sourceType: 'folder',
  source: '',
  name: '',
  scope: 'global',
  description: '',
}

export default function SkillsView({ projectPath = null, projectId = null, searchTarget = null }) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null
  // Another machine's skills are its own: nothing this computer keeps is shown
  // for them, and what Add and Remove change is kept here.
  const elsewhere = Boolean(consoleState?.scopedMachine)
  const client = useMemo(() => createSkillsClient({ api, own: !elsewhere }), [api, elsewhere])

  const [skills, setSkills] = useState(() => (elsewhere ? [] : loadLocalSkills()))
  const [readFor, setReadFor] = useState(null)
  const [tooOld, setTooOld] = useState(false)
  const skillsPending = (elsewhere || globalThis.window?.__OPENREMOTE_WEB__) && (readFor?.client !== client || readFor?.projectPath !== projectPath) && !skills.length
  const skillsRef = useRef(skills)
  skillsRef.current = skills

  const [storageWarning, setStorageWarning] = useState(false)
  const [error, setError] = useState(null)
  const [scope, setScope] = useState('all')
  const [query, setQuery] = useState('')
  const [expandedId, setExpandedId] = useState(null)
  const [installOpen, setInstallOpen] = useState(false)
  const [draft, setDraft] = useState(EMPTY_INSTALL)
  const [draftError, setDraftError] = useState(null)
  const [armedRemove, setArmedRemove] = useState(null)
  const searchedSkill = useRef(null)
  const searchedSkillExists = skills.some(({ id }) => id === searchTarget?.record)
  useEffect(() => {
    if (!searchedSkillExists) return
    setScope('all')
    setQuery('')
    setExpandedId(searchTarget.record)
    const frame = requestAnimationFrame(() => searchedSkill.current?.focus())
    return () => cancelAnimationFrame(frame)
  }, [searchTarget, searchedSkillExists])

  useEffect(() => {
    let cancelled = false
    if (elsewhere) setSkills([])
    client
      .list({ projectPath })
      .then((res) => {
        if (cancelled) return
        skillsRef.current = res.skills
        setSkills(res.skills)
        setTooOld(res.source === 'too-old')
        setReadFor({ client, projectPath })
        setError(null)
      })
      .catch((err) => {
        if (!cancelled) {
          setReadFor({ client, projectPath })
          setError(errorCopy(err))
        }
      })
    return () => {
      cancelled = true
    }
  }, [client, projectPath, elsewhere])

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
    setQuery('')
    setScope('all')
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
  const addSkill = elsewhere ? null : (
    <button type="button" className="op-btn op-btn--primary" onClick={() => {
      setDraftError(null)
      setInstallOpen(true)
    }}>
      <Plus size={16} weight="bold" aria-hidden="true" />
      Add skill
    </button>
  )

  return (
    <div className="op-page">
      <div className="op-wrap">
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
            <div className="op-card-head"><h2>Add skill</h2></div>

            {draftError && (
              <p className="op-error" role="alert">
                {draftError}
              </p>
            )}

            <div className="op-inline-controls">
              <div className="op-pills" role="group" aria-label="Install source type">
                <button
                  type="button"
                  className={`op-pill${draft.sourceType === 'folder' ? ' is-on' : ''}`}
                  aria-pressed={draft.sourceType === 'folder'}
                  onClick={() => setDraft({ ...draft, sourceType: 'folder' })}
                >
                  <FolderSimple size={16} aria-hidden="true" />
                  Folder
                </button>
                <button
                  type="button"
                  className={`op-pill${draft.sourceType === 'url' ? ' is-on' : ''}`}
                  aria-pressed={draft.sourceType === 'url'}
                  onClick={() => setDraft({ ...draft, sourceType: 'url' })}
                >
                  <Globe size={16} aria-hidden="true" />
                  URL
                </button>
              </div>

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

            <label className="op-field">
              <span>{draft.sourceType === 'url' ? 'Skill URL (https://)' : 'Folder path'}</span>
              <input
                autoFocus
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

            <details className="op-advanced">
              <summary>Optional name &amp; summary</summary>
              <div className="op-grid-2">
                <label className="op-field">
                  <span>Display name</span>
                  <input
                    type="text"
                    value={draft.name}
                    onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                    placeholder="Derived from folder or SKILL.md"
                  />
                </label>
                <label className="op-field">
                  <span>Summary</span>
                  <input
                    type="text"
                    value={draft.description}
                    onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                    placeholder="When Apps should apply this skill"
                  />
                </label>
              </div>
            </details>

            <div className="op-form-foot">
              <div className="op-btn-row">
                <button type="button" className="op-btn op-btn--sm" onClick={() => setInstallOpen(false)}>
                  Cancel
                </button>
                <button type="submit" className="op-btn op-btn--primary op-btn--sm">
                  Save skill
                </button>
              </div>
            </div>
          </form>
        )}

        {skills.length > 0 && !installOpen && (
          <div className="op-toolbar">
            <label className="op-search">
              <MagnifyingGlass size={16} aria-hidden="true" />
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
                placeholder="Search skills"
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
                  <X size={14} weight="bold" aria-hidden="true" />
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
                  {entry.id === 'all' ? 'All' : entry.label}
                </button>
              ))}
            </div>
            {addSkill}
          </div>
        )}

        {installOpen ? null : skillsPending ? <PanelSkeleton label="Loading skills" /> : elsewhere && !skills.length ? (error ? null : (
          <section className="skill-empty">
            <span className="skill-empty-mark" aria-hidden="true"><BookOpen size={26} weight="duotone" /></span>
            <h2>{tooOld ? 'Skills need a newer RMA on this machine' : 'No skills on this machine'}</h2>
            <p>{tooOld ? 'Update it in Machines.' : 'A skill added to an App on it shows here.'}</p>
          </section>
        )) : !skills.length ? (
          <section className="skill-empty">
            <span className="skill-empty-mark" aria-hidden="true"><BookOpen size={26} weight="duotone" /></span>
            <h2>Add your first skill</h2>
            <p>Skills give your Apps reusable instructions for tasks like reviewing code. Add a folder with a SKILL.md file or paste an HTTPS link.</p>
            {addSkill}
          </section>
        ) : visible.length === 0 ? (
          <section className="op-empty-box">
            <p>No skills match that filter.</p>
              <button
                type="button"
                className="op-btn op-btn--sm"
                onClick={() => {
                  setQuery('')
                  setScope('all')
                }}
              >
                Clear filter
              </button>
          </section>
        ) : (
          <>
          <p className="skill-list-summary">
            {visible.length === skills.length
              ? `${enabledCount} of ${skills.length} enabled`
              : `${visible.length} of ${skills.length} shown`}
          </p>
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
                      ref={skill.id === searchTarget?.record ? searchedSkill : undefined}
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
                      {skill.scope === 'project' && (
                        <span className="op-scope-label">Project</span>
                      )}
                      <Toggle
                        checked={skill.enabled}
                        onChange={() => handleToggle(skill)}
                        label={`${skill.enabled ? 'Disable' : 'Enable'} ${skill.name}`}
                      />
                    </div>
                  </div>

                  <MotionFold open={expanded}>{expanded && (
                    <div className="op-row-detail">
                      <div className="op-meta-row">
                        <span>{skill.scope === 'project' ? 'Project' : 'Global'}</span>
                        <span className="op-mono pv">{skill.path || skill.id}</span>
                      </div>
                      {skill.body && (
                        <pre className="op-code-preview pv">{skill.body}</pre>
                      )}
                      {skill.custom && !elsewhere &&
                        (armed ? (
                          <button
                            type="button"
                            className="op-btn op-btn--danger op-btn--sm"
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
                            className="op-btn op-btn--sm op-btn--danger"
                            aria-label={`Remove ${skill.name}`}
                            title="Remove custom skill"
                            onClick={() => setArmedRemove(armRow(armedRemove, skill.id))}
                          >
                            Remove skill
                          </button>
                        ))}
                    </div>
                  )}</MotionFold>
                </li>
              )
            })}
          </ul>
          </>
        )}
      </div>
    </div>
  )
}
