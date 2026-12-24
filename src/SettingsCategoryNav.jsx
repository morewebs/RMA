import { CaretLeft, CaretRight, GearSix } from '@phosphor-icons/react'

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
  return (
    <nav ref={directoryRef} className="stg-nav" aria-label="Settings sections" hidden={compact && !!query}>
      {categories.map((category) => {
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
            <Icon size={compact ? 18 : 15} className="stg-nav-icon" aria-hidden="true" />
            <span className="stg-nav-label">{category.label}</span>
            {notes[category.id] && (
              <span className="stg-nav-note" data-tone={notes[category.id].tone}>{notes[category.id].text}</span>
            )}
            {compact && <CaretRight size={14} className="stg-nav-chevron" aria-hidden="true" />}
          </button>
        )
      })}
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
