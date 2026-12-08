import { CaretLeft, CaretRight } from '@phosphor-icons/react'

export function SettingsCategoryNav({
  directoryRef,
  categories,
  categoryIcons,
  currentCategory,
  compact,
  isMobile,
  query,
  focusNext,
  selectSection,
}) {
  return (
    <nav ref={directoryRef} className="stg-nav" aria-label="Settings categories" hidden={compact && !!query}>
      {categories.map((category) => {
        const Icon = categoryIcons[category.id]
        const selected = !query && !compact && currentCategory.id === category.id
        return (
          <button
            type="button"
            key={category.id}
            data-category={category.id}
            className="stg-nav-btn"
            aria-current={selected ? 'true' : undefined}
            onClick={() => {
              if (selected) return
              if (compact) focusNext.current = 'panel'
              selectSection(category.sections[0].id)
            }}
          >
            <Icon size={compact ? 21 : 18} className="stg-nav-icon" aria-hidden="true" />
            <span className="stg-nav-text">
              <span className="stg-nav-label">{category.label}</span>
              {compact && (
                <span className="stg-nav-detail">
                  {isMobile ? category.phoneDetail ?? category.detail : category.detail}
                </span>
              )}
            </span>
            {compact && <CaretRight size={14} className="stg-nav-chevron" aria-hidden="true" />}
          </button>
        )
      })}
    </nav>
  )
}

export function SettingsCategoryHeader({
  compact,
  currentCategory,
  active,
  backToDirectory,
  selectSection,
}) {
  return (
    <>
      {compact && (
        <button
          type="button"
          className="stg-back stg-directory-back"
          onClick={backToDirectory}
          aria-label="Back to settings categories"
        >
          <CaretLeft size={18} aria-hidden="true" />
          Settings
        </button>
      )}
      {currentCategory.sections.length > 1 && (
        <div className="stg-category">
          <p className="stg-category-title">{currentCategory.label}</p>
          <nav className="stg-subnav" aria-label={currentCategory.label}>
            {currentCategory.sections.map(({ id, label }) => (
              <button
                key={id}
                type="button"
                className="stg-subnav-btn"
                aria-current={active === id ? 'page' : undefined}
                onClick={() => selectSection(id)}
              >
                {label}
              </button>
            ))}
          </nav>
        </div>
      )}
    </>
  )
}
