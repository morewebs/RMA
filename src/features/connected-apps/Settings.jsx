import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { errorCopy } from '../../error-copy.js'
import { createRemovalLock } from '../../removal-lock.js'
import { armRow, clearRow, rowIsArmed } from '../../row-confirm.js'
import { useArmedRow } from '../../use-armed-row.js'
import '../../panels.css'
import { connectedApps, standing } from './apps.js'
import './connected-apps.css'

const EMPTY = 'No app has asked yet. One shows up here the first time it uses RMA.'

function ConnectedApps() {
  const { rows, pending, several, failed, old } = useSyncExternalStore(connectedApps.subscribe, connectedApps.snapshot)
  const root = useRef(null)
  const [armed, setArmed] = useState(null)
  const [removing, setRemoving] = useState(null)
  const [error, setError] = useState(null)
  const lock = useRef(null)
  const watch = useArmedRow(armed, setArmed)

  // Settings keeps every tab mounted, so the list is read when it shows.
  useEffect(() => {
    const observer = new IntersectionObserver((entries) => {
      if (entries.at(-1).isIntersecting) void connectedApps.refresh({ all: true })
    })
    observer.observe(root.current)
    return () => observer.disconnect()
  }, [])

  const remove = async (row) => {
    lock.current ??= createRemovalLock()
    if (!lock.current.claim(row.key)) return
    setError(null)
    setArmed(clearRow())
    setRemoving(row.key)
    try {
      await connectedApps.remove(row)
    } catch (failure) {
      setError(errorCopy(failure))
    } finally {
      lock.current.release()
      setRemoving(null)
    }
  }

  return (
    <div className="cna-page" ref={root} data-stg="connected-apps-list">
      {rows.length === 0
        ? <p className="cna-line" role="status">{pending ? 'Looking for connected apps…' : failed.length ? '' : EMPTY}</p>
        : (
          <ul className="cna-list">
            {rows.map((row) => {
              const { app, key } = row
              return (
                <li key={key} className="cna-app">
                  <div className="cna-what">
                    <div className="pn-name">{app.name}</div>
                    <div className="pn-detail">{standing(row, several).join(' · ')}</div>
                  </div>
                  <div className="pn-actions">
                    <button type="button" className={app.state === 'waiting' ? 'pn-btn cna-open cna-primary' : 'pn-btn cna-open'} disabled={removing === key}
                      aria-label={`${app.state === 'waiting' ? 'Review' : 'Change'} ${app.name}`} onClick={() => connectedApps.ask(key)}>
                      {app.state === 'waiting' ? 'Review' : 'Change'}
                    </button>
                    {rowIsArmed(armed, key) ? (
                      <button type="button" className="pn-btn pn-btn--danger cna-remove" ref={watch.buttonRef} onBlur={watch.onBlur}
                        aria-label={`Remove ${app.name}. It has to ask again.`} onClick={() => remove(row)}>Remove it</button>
                    ) : (
                      <button type="button" className="pn-btn cna-remove" disabled={removing != null}
                        aria-label={`Remove ${app.name}`} onClick={() => setArmed((now) => armRow(now, key))}>{removing === key ? 'Removing…' : 'Remove'}</button>
                    )}
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      {failed.map((one, index) => <p key={index} className="cna-line">{several && one.name ? `${one.name}: ` : ''}{errorCopy(one.error)}</p>)}
      {old.map((name, index) => <p key={index} className="cna-line">{name ?? 'This computer'} needs a newer RMA to show its apps.</p>)}
      <p className="cna-note" role="alert">{error}</p>
    </div>
  )
}

export default { 'connected-apps': ConnectedApps }
