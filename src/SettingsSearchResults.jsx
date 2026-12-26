import { settingLocation } from './settings-search.js'

export default function SettingsSearchResults({
  query,
  results,
  shown,
  groups,
  onClear,
  openResult,
}) {
  return (
    <div
      className="stg-results-view"
      role="region"
      aria-label="Search results"
      hidden={!query}
      onKeyDown={(e) => {
        // A query's Esc clears the search even after the arrow keys
        // moved focus into the results; it never closes the window.
        if (e.key === 'Escape' && query) {
          e.preventDefault()
          e.stopPropagation()
          onClear()
        }
      }}
    >
      <header className="stg-head">
        <h2 className="stg-title">Search results</h2>
        <p className="stg-lead" aria-live="polite">
          {results.length
            ? `${results.length} ${results.length === 1 ? 'setting matches' : 'settings match'} "${query.trim()}".`
            : ''}
        </p>
      </header>
      {results.length === 0 ? (
        <div className="stg-empty">
          <p className="stg-empty-name">Nothing matches "{query.trim()}".</p>
          <p className="stg-empty-detail">
            Try a section name, or a word like "motion", "shortcut", or "privacy".
          </p>
        </div>
      ) : (
        <>
          <div className="stg-result-list">
            {shown.map((entry) => (
              <button
                key={entry.key}
                type="button"
                className="stg-result"
                onClick={() => openResult(entry)}
              >
                <span className="stg-result-main">
                  {/* Behind privacy mode, like every other place those strings appear:
                      an archived chat's title or a folder path was blurred in the list
                      one tab over and readable here the moment a search was typed. */}
                  <span className="stg-result-name pv">{entry.label}</span>
                  <span className="stg-result-detail pv">{entry.detail}</span>
                </span>
                <span className="stg-result-where">{settingLocation(entry.section, groups)}</span>
              </button>
            ))}
          </div>
          {results.length > shown.length && (
            <p className="stg-more">
              Showing the first {shown.length}. Refine the search to narrow it.
            </p>
          )}
        </>
      )}
    </div>
  )
}
