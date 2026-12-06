// Twelve curated starter templates mirroring `openremote-bots::templates`.
// Filterable by category or keyword, with 1-click draft creation.

import { useMemo, useState } from 'react'
import { Clock, MagnifyingGlass, Plus, UploadSimple, X } from '@phosphor-icons/react'
import {
  STARTER_TEMPLATES,
  TEMPLATE_CATEGORIES,
  categoryLabel,
  connectorLabel,
  filterTemplates,
} from './bots.js'

export default function BotTemplateGallery({
  templates = STARTER_TEMPLATES,
  onUseTemplate,
  onCreateBlank = null,
  onOpenImport = null,
  onClose = null,
}) {
  const [category, setCategory] = useState('all')
  const [query, setQuery] = useState('')

  const visible = useMemo(
    () => filterTemplates(templates, { category, query }),
    [templates, category, query],
  )

  return (
    <section className="bt-gallery" aria-label="Bot starter templates">
      <header className="bt-gallery-head">
        <div>
          <h2>Starter templates</h2>
          <p>
            Pick a curated starting point with SOUL.md duties, initial memory notes, and safe
            Ask-for-approval defaults.
          </p>
        </div>
        <div className="bt-gallery-actions">
          {onOpenImport && (
            <button type="button" className="bt-btn" onClick={onOpenImport}>
              <UploadSimple size={14} aria-hidden="true" />
              Import folder
            </button>
          )}
          {onCreateBlank && (
            <button type="button" className="bt-btn" onClick={onCreateBlank}>
              <Plus size={14} weight="bold" aria-hidden="true" />
              Blank bot
            </button>
          )}
          {onClose && (
            <button
              type="button"
              className="bt-icon-btn"
              onClick={onClose}
              aria-label="Close templates"
              title="Close templates"
            >
              <X size={14} weight="bold" />
            </button>
          )}
        </div>
      </header>

      <div className="bt-gallery-bar">
        <label className="bt-search">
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
            placeholder="Filter 12 templates..."
            aria-label="Filter starter templates"
            spellCheck={false}
          />
          {query && (
            <button
              type="button"
              className="bt-search-clear"
              onClick={() => setQuery('')}
              aria-label="Clear template filter"
            >
              <X size={12} weight="bold" />
            </button>
          )}
        </label>

        <div className="bt-cat-strip" role="group" aria-label="Template categories">
          {TEMPLATE_CATEGORIES.map((cat) => {
            const active = category === cat
            return (
              <button
                key={cat}
                type="button"
                className={`bt-cat-pill${active ? ' is-on' : ''}`}
                aria-pressed={active}
                onClick={() => setCategory(cat)}
              >
                {categoryLabel(cat)}
              </button>
            )
          })}
        </div>
      </div>

      {visible.length === 0 ? (
        <p className="bt-empty-line">
          No starter templates match that filter. Clear the search or start from a blank bot.
        </p>
      ) : (
        <div className="bt-tpl-grid">
          {visible.map((template) => (
            <article key={template.id} className="bt-tpl-card">
              <div className="bt-tpl-top">
                <span className="bt-avatar" aria-hidden="true">
                  {template.avatar}
                </span>
                <div className="bt-tpl-ident">
                  <h3>{template.name}</h3>
                  <span className="bt-handle">@{template.default_handle}</span>
                </div>
                <span className="bt-chip">{categoryLabel(template.category)}</span>
              </div>

              <p className="bt-tpl-summary">{template.summary}</p>

              <div className="bt-tpl-meta">
                {(template.recommended_connectors ?? []).map((kind) => (
                  <span key={kind} className="bt-chip">
                    {connectorLabel(kind)}
                  </span>
                ))}
                {template.default_look_around_cron && (
                  <span className="bt-chip bt-chip--mono" title="Suggested read-only Look-around cron">
                    <Clock size={10} aria-hidden="true" />
                    {template.default_look_around_cron}
                  </span>
                )}
              </div>

              <div className="bt-tpl-foot">
                <span className="bt-tpl-perm">Ask for approval</span>
                <button
                  type="button"
                  className="bt-btn bt-btn--primary"
                  onClick={() => onUseTemplate(template)}
                >
                  <Plus size={13} weight="bold" aria-hidden="true" />
                  Create draft
                </button>
              </div>
            </article>
          ))}
        </div>
      )}
    </section>
  )
}
