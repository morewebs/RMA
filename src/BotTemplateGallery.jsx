import { useMemo, useState } from 'react'
import { CaretRight, MagnifyingGlass, X } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import {
  STARTER_TEMPLATES,
  TEMPLATE_CATEGORIES,
  categoryLabel,
  connectorLabel,
  filterTemplates,
} from './bots.js'

const STARTER_BRIEFS = {
  'pr-reviewer': 'Find regressions and missing tests before you merge.',
  'ci-flake-investigator': 'Tell a flaky check from a real failure.',
  'morning-repo-digest': 'Catch up on merges, blockers, and broken checks.',
}

export default function BotTemplateGallery({
  templates = STARTER_TEMPLATES,
  onUseTemplate,
  compact = false,
}) {
  const [category, setCategory] = useState('all')
  const [query, setQuery] = useState('')
  const visible = useMemo(() => filterTemplates(templates, { category, query }), [templates, category, query])
  const clear = () => { setQuery(''); setCategory('all') }

  return (
    <section className="bt-gallery" aria-label="Bot starter templates">
      {!compact && (
        <div className="bt-gallery-bar">
          <label className="bt-search">
            <MagnifyingGlass size={16} aria-hidden="true" />
            <input type="search" value={query} onChange={(e) => setQuery(e.target.value)}
              placeholder="Find a template" aria-label="Filter starter templates" spellCheck={false} />
            {query && (
              <button type="button" className="bt-search-clear" onClick={() => setQuery('')}
                aria-label="Clear template filter"><X size={14} aria-hidden="true" /></button>
            )}
          </label>
          <div className="bt-cat-strip" role="group" aria-label="Template categories">
            {TEMPLATE_CATEGORIES.map((cat) => (
              <button key={cat} type="button" className={`bt-cat-pill${category === cat ? ' is-on' : ''}`}
                aria-pressed={category === cat} onClick={() => setCategory(cat)}>
                {categoryLabel(cat)}
              </button>
            ))}
          </div>
        </div>
      )}
      {visible.length === 0 ? (
        <div className="bt-empty-line-row">
          <p className="bt-empty-line">No templates match that filter.</p>
          <button type="button" className="bt-btn bt-btn--sm" onClick={clear}>Clear filter</button>
        </div>
      ) : (
        <ul className={`bt-template-list${compact ? ' is-compact' : ''}`}>
          {visible.map((template) => {
            const connectors = (template.recommended_connectors ?? []).map(connectorLabel)
            return (
              <li key={template.id}>
                <button type="button" className="bt-template" onClick={() => onUseTemplate(template)}>
                  <BotFace botId={template.id} />
                  <span className="bt-template-copy">
                    <strong>{template.name}</strong>
                    <span>{compact ? STARTER_BRIEFS[template.id] ?? template.summary : template.summary}</span>
                    {!compact && connectors.length > 0 && <small>Works with {connectors.join(', ')}</small>}
                  </span>
                  <CaretRight size={16} className="bt-template-arrow" aria-hidden="true" />
                </button>
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}
