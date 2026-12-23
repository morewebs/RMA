// The two halves of the Apps manager. It stands where the window's title
// would, so switching never moves the machine picker beside it.

const TABS = [
  { id: 'apps', name: 'Apps' },
  { id: 'models', name: 'Models' },
]

export default function ManagerTabs({ tab, onTab }) {
  // One tab stop; the arrow keys move between the two and select at once.
  const onKeyDown = (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key]
    const at = TABS.findIndex((entry) => entry.id === tab)
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? TABS.length - 1
      : step ? (at + step + TABS.length) % TABS.length : null
    if (next === null) return
    event.preventDefault()
    onTab(TABS[next].id)
    event.currentTarget.children[next]?.focus()
  }
  return (
    <div className="mdl-tabs" role="tablist" aria-label="Apps and models" onKeyDown={onKeyDown}>
      {TABS.map((entry) => (
        <button
          key={entry.id}
          type="button"
          role="tab"
          aria-selected={tab === entry.id}
          tabIndex={tab === entry.id ? 0 : -1}
          className="mdl-tab"
          onClick={() => onTab(entry.id)}
        >{entry.name}</button>
      ))}
    </div>
  )
}
