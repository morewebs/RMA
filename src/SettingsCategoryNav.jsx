import { CaretLeft, CaretRight, GearSix } from '@phosphor-icons/react'

export function SettingsCategoryNav({
  directoryRef,
  categories,
  categoryIcons,
  sectionIcons = {},
  active,
  compact,
  query,
  focusNext,
  selectSection,
}) {
  return (
    <nav ref={directoryRef} className="stg-nav" aria-label="Settings sections" hidden={compact && !!query}>
      {categories.map((category) => (
        <div key={category.id} className="stg-nav-group" role="group" aria-labelledby={`stg-nav-head-${category.id}`}>
          <p className="stg-nav-heading" id={`stg-nav-head-${category.id}`}>{category.label}</p>
          {category.sections.map((section) => {
            const Icon = sectionIcons[section.id] ?? categoryIcons[category.id] ?? GearSix
            const selected = !query && !compact && active === section.id
            return (
              <button
                type="button"
                key={section.id}
                data-section={section.id}
                data-category={category.id}
                className="stg-nav-btn"
                aria-current={selected ? 'page' : undefined}
                onClick={() => {
                  if (selected) return
                  if (compact) focusNext.current = 'panel'
                  selectSection(section.id)
                }}
              >
                <Icon size={compact ? 18 : 15} className="stg-nav-icon" aria-hidden="true" />
                <span className="stg-nav-label">{section.label}</span>
                {compact && <CaretRight size={14} className="stg-nav-chevron" aria-hidden="true" />}
              </button>
            )
          })}
        </div>
      ))}
    </nav>
  )
}

export function SettingsCategoryHeader({
  compact,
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
        Settings
      </button>
    </header>
  )
}
