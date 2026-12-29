import { useRef, useState } from 'react'
import { ArrowClockwise, CaretRight, FolderSimple, GithubLogo, GitBranch, Link } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import FolderPickerModal from './FolderPickerModal.jsx'
import { canPickFolder, pickFolder } from './pick-folder.js'
import { fetchedLabel, marketplaceName } from './plugins.js'
import { errorCopy } from './error-copy.js'
import { useDialog } from './dialog-focus.js'
import { useBack } from './use-back.js'
import Toggle from './Toggle.jsx'

const sourceIcons = { github: GithubLogo, git: GitBranch, directory: FolderSimple }

function sourceText(source) {
  if (!source) return ''
  if (source.kind === 'github') return `github.com/${source.repo}${source.ref ? `#${source.ref}` : ''}`
  if (source.kind === 'git') return `${source.url}${source.ref ? `#${source.ref}` : ''}`
  if (source.kind === 'directory') return source.path
  if (source.kind === 'url') return source.url
  return ''
}

function MarketplaceDialog({ remove, value, setValue, onClose }) {
  const { addMarketplace, removeMarketplace, apiFor, scopedMachine = null } = useConsole()
  const [pickingFolder, setPickingFolder] = useState(false)
  const panelRef = useRef(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const close = () => { if (!busy) onClose() }
  useDialog(panelRef, close)
  useBack(true, close)
  const title = remove ? `Remove ${remove}?` : 'Add marketplace'

  async function submit(event) {
    event.preventDefault()
    if (busy || (!remove && !value.trim())) return
    setBusy(true)
    setError(null)
    try {
      if (remove) await removeMarketplace(remove)
      else {
        await addMarketplace(value.trim())
        setValue('')
      }
      onClose()
    } catch (err) {
      setError(errorCopy(err))
      setBusy(false)
    }
  }

  async function browse() {
    // This computer's own dialog cannot show another machine's folders.
    if (scopedMachine) return setPickingFolder(true)
    const path = await pickFolder('Choose the marketplace folder')
    if (path) setValue(path)
  }

  return (
    <div className="dv-modal-backdrop" onMouseDown={e => { if (e.target === e.currentTarget) close() }}>
      <form className="dv-modal dv-modal--form pg-mkt-dialog" ref={panelRef} role="dialog"
        aria-modal="true" aria-label={title} tabIndex={-1} onSubmit={submit}>
        <h2 className="dv-modal-title">{title}</h2>
        {remove ? (
          <p className="dv-modal-hint">Installed plugins will keep working, but they’ll stop receiving updates from this marketplace.</p>
        ) : (
          <>
            <p className="dv-modal-hint">Use a Claude Code marketplace. One built in a similar layout works too.</p>
            <label htmlFor="pg-market-source">GitHub repository, Git URL, folder or marketplace.json link</label>
            <div className="pg-add-row">
              <input id="pg-market-source" className="pg-add-input" data-dialog-initial
                value={value} disabled={busy} onChange={e => setValue(e.target.value)}
                placeholder="owner/repo" spellCheck={false} autoComplete="off" />
              {(canPickFolder || scopedMachine) && <button type="button" className="pn-btn" disabled={busy} onClick={browse}>Browse</button>}
            </div>
          </>
        )}
        {error && <p className="pn-error" role="alert">{error}</p>}
        <footer className="pg-mkt-actions">
          <button type="button" className="pn-btn" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className={remove ? 'pn-btn pn-btn--danger' : 'dv-act primary'}
            disabled={busy || (!remove && !value.trim())}>
            {remove ? (busy ? 'Removing…' : 'Remove marketplace') : (busy ? 'Fetching…' : 'Add marketplace')}
          </button>
        </footer>
      </form>
      {pickingFolder && (
        <FolderPickerModal api={apiFor(null)} where="this machine" start={null}
          onChoose={(folder) => { setValue(folder); setPickingFolder(false) }} onClose={() => setPickingFolder(false)} />
      )}
    </div>
  )
}

export default function PluginMarketplaces({ adding, onClose }) {
  const { marketplaces, refreshMarketplace, setMarketplaceEnabled } = useConsole()
  const [value, setValue] = useState('')
  const [busy, setBusy] = useState(null)
  const [remove, setRemove] = useState(null)
  const [error, setError] = useState(null)

  async function run(name, action) {
    setBusy(name)
    setError(null)
    try {
      await action()
    } catch (err) {
      setError({ name, message: errorCopy(err) })
    } finally {
      setBusy(null)
    }
  }

  return (
    <div className="pg-marketplaces-view">
      {!marketplaces?.length ? (
        <div className="pg-mkt-empty">
          <h2>No marketplace has been added yet.</h2>
          <p>Everything under Plugins works without one. Add a marketplace to browse plugins in Discover and get updates.</p>
        </div>
      ) : (
        <>
          <p className="pg-mkt-hint">Choose which marketplaces appear in Discover.</p>
          <ul className="pg-mkt-list" aria-label="Plugin marketplaces">
            {marketplaces.map(m => {
              const Icon = sourceIcons[m.source?.kind] ?? Link
              const source = sourceText(m.source)
              return (
                <li key={m.name}>
                  <details>
                    <summary>
                      <Icon size={22} aria-hidden="true" />
                      <span className="pg-mkt-copy">
                        <strong>{marketplaceName(m.name)}</strong>
                        <span className="pg-mkt-meta">
                          {m.refreshed_at && !m.error && <span>{m.plugin_count} {m.plugin_count === 1 ? 'plugin' : 'plugins'}</span>}
                          <span role="status">{busy === m.name ? 'Updating…' : fetchedLabel(m)}</span>
                        </span>
                      </span>
                      <CaretRight size={14} aria-hidden="true" />
                    </summary>
                    <div className="pg-mkt-detail">
                      {m.description || (m.owner && `By ${m.owner}`)}
                      {source && <div className="pg-source pv">{source}</div>}
                      {m.removable && <button type="button" className="pn-btn pn-btn--danger"
                        disabled={busy !== null} onClick={() => setRemove(m.name)}>Remove marketplace</button>}
                    </div>
                  </details>
                  <div className="pg-mkt-actions">
                    <button className="pg-mkt-refresh" type="button" title="Refresh marketplace"
                      aria-label={`Refresh ${marketplaceName(m.name)}`} disabled={busy !== null}
                      onClick={() => run(m.name, () => refreshMarketplace(m.name))}>
                      <ArrowClockwise size={18} aria-hidden="true" />
                    </button>
                    <Toggle label={`Show ${marketplaceName(m.name)} in Discover`} checked={m.enabled}
                      pending={busy !== null} onChange={() => run(m.name, () => setMarketplaceEnabled(m.name, !m.enabled))} />
                  </div>
                  {(error?.name === m.name || m.error) && (
                    <div className="pg-failed" role="alert">{error?.name === m.name ? error.message : m.error}</div>
                  )}
                </li>
              )
            })}
          </ul>
        </>
      )}
      {(adding || remove) && <MarketplaceDialog remove={remove} value={value} setValue={setValue}
        onClose={() => { setRemove(null); onClose() }} />}
    </div>
  )
}
