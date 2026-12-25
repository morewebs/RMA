import { useLayoutEffect } from 'react'
import { CaretLeft, CaretRight, GearSix } from '@phosphor-icons/react'

/** Scrolls a rail by as little as shows its open page's button, and nothing around it. */
export function showOpenPage(nav) {
  const open = nav?.querySelector('[aria-current]')
  if (!open || nav.scrollHeight <= nav.clientHeight) return
  const view = nav.getBoundingClientRect()
  const button = open.getBoundingClientRect()
  if (button.top < view.top) nav.scrollTop -= view.top - button.top + 28
  else if (button.bottom > view.bottom) nav.scrollTop += button.bottom - view.bottom + 12
}

/** The tabs in runs under one heading: `[{ rail, categories }]`. */
export function railGroups(categories) {
  const groups = []
  for (const category of categories) {
    if (!groups.length || (category.rail && category.rail !== groups.at(-1).rail)) groups.push({ rail: category.rail, categories: [] })
    groups.at(-1).categories.push(category)
  }
  return groups
}

export function SettingsCategoryNav({
  directoryRef,
  categories,
  categoryIcons,
  active,
  compact,
  query,
  focusNext,
  selectSection,
  notes = {},
}) {
  // The rail can be longer than the window: a page opened by a link or a
  // search still shows where it is.
  useLayoutEffect(() => {
    if (!compact) showOpenPage(directoryRef.current)
  }, [active, compact, query, directoryRef])
  return (
    <nav ref={directoryRef} className="stg-nav" aria-label="Settings sections" hidden={compact && !!query}>
      {railGroups(categories).map(({ rail, categories: tabs }) => (
        <div key={rail} className="stg-nav-group" role="group" aria-label={rail}>
          <div className="stg-nav-heading" aria-hidden="true">{rail}</div>
          <div className="stg-nav-tabs">
      {tabs.map((category) => {
        const Icon = categoryIcons[category.id] ?? GearSix
        const selected = !query && !compact && active === category.id
        return (
          <button
            type="button"
            key={category.id}
            data-section={category.sections[0].id}
            data-category={category.id}
            className="stg-nav-btn"
            aria-current={selected ? 'page' : undefined}
            onClick={() => {
              if (compact) focusNext.current = 'panel'
              selectSection(category.sections[0].id)
            }}
          >
            <Icon size={compact ? 20 : 17} weight={selected ? 'fill' : 'regular'} className="stg-nav-icon" aria-hidden="true" />
            <span className="stg-nav-label">{category.label}</span>
            {notes[category.id] && (
              <span className="stg-nav-note" data-tone={notes[category.id].tone}>{notes[category.id].text}</span>
            )}
            {compact && <CaretRight size={14} className="stg-nav-chevron" aria-hidden="true" />}
          </button>
        )
      })}
          </div>
        </div>
      ))}
    </nav>
  )
}

export function SettingsCategoryHeader({
  compact,
  label,
  backToDirectory,
}) {
  if (!compact) return null
  return (
    <header className="stg-directory-head">
      <button
        type="button"
        className="stg-back stg-directory-back"
        onClick={backToDirectory}
        aria-label="Back to settings"
      >
        <CaretLeft size={18} aria-hidden="true" />
        {label}
      </button>
    </header>
  )
}
