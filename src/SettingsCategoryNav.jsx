import { CaretLeft, CaretRight } from '@phosphor-icons/react'

const compactLabels = {
  'new-tasks': 'Defaults', archived: 'Archived',
  startup: 'Startup', keyboard: 'Shortcuts',
  models: 'Endpoints', agents: 'Agents', 'mcp-servers': 'MCP', plugins: 'Plugins',
}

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
            {compact && <CaretRight size={14} className="rtl-flip stg-nav-chevron" aria-hidden="true" />}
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
  const hasSections = currentCategory.sections.length > 1
  return (
    <>
      {compact && (
        <header className="stg-directory-head">
          <button
            type="button"
            className="stg-back stg-directory-back"
            onClick={backToDirectory}
            aria-label={`${currentCategory.label}, back to settings categories`}
          >
            <CaretLeft className="rtl-flip" size={18} aria-hidden="true" />
            {hasSections ? currentCategory.label : 'Settings'}
          </button>
        </header>
      )}
      {hasSections && (
        <div className="stg-category">
          {!compact && <p className="stg-category-title">{currentCategory.label}</p>}
          <nav className="stg-subnav" aria-label={currentCategory.label}>
            {currentCategory.sections.map(({ id, label }) => (
              <button
                key={id}
                type="button"
                className="stg-subnav-btn"
                aria-label={compact ? label : undefined}
                aria-current={active === id ? 'page' : undefined}
                onClick={() => selectSection(id)}
              >
                {compact ? compactLabels[id] ?? label : label}
              </button>
            ))}
          </nav>
        </div>
      )}
    </>
  )
}
