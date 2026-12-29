// The two steps of installing over SSH: which machines, and how each one goes.

import { useRef, useState } from 'react'
import { Desktop } from '@phosphor-icons/react'
import { errorCopy } from '../error-copy.js'
import { harnessLabel } from '../harness-names.js'
import { useConsole } from '../state/console.jsx'
import MachineApps from './MachineApps.jsx'
import PasteCommand from './PasteCommand.jsx'
import { Row } from './parts.jsx'
import { readAddress, runLine } from './setup-words.js'

const APPS_KEY = 'openremote-machine-apps'

export function lastApps() {
  try {
    const kept = JSON.parse(localStorage.getItem(APPS_KEY) ?? 'null')
    return Array.isArray(kept) ? kept.filter((id) => typeof id === 'string') : null
  } catch {
    return null
  }
}
function keepApps(ids) {
  try {
    localStorage.setItem(APPS_KEY, JSON.stringify(ids))
  } catch {
    /* it holds for this window */
  }
}

/** An address by hand. Adding it connects to nothing yet. */
export function AddressField({ onAdd, autoFocus = false }) {
  const [value, setValue] = useState('')
  const [bad, setBad] = useState(false)
  return (
    <form className="mc-address" onSubmit={(event) => {
      event.preventDefault()
      const address = readAddress(value)
      setBad(!address)
      if (!address) return
      setValue('')
      onAdd(address)
    }}>
      <input
        aria-label="SSH address"
        aria-invalid={bad || undefined}
        placeholder="user@host"
        value={value}
        autoFocus={autoFocus}
        autoCapitalize="none"
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => { setValue(event.target.value); setBad(false) }}
      />
      <button type="submit" className="dv-act" disabled={!value.trim()}>Add</button>
      {bad && <p className="mc-problem" role="alert">Type it like user@192.168.1.20 or a host name.</p>}
    </form>
  )
}

/** `hosts` are `{ name, address }`, `added` the names that are machines already, and `ticked` those chosen so far. */
export function HostList({ hosts, added, reading, problem, ticked, onTick, onAdd, onBack, onInstall }) {
  const { capabilities } = useConsole()
  const [filter, setFilter] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const offered = (capabilities?.harnesses ?? []).filter((app) => app.id !== 'acp')
  const [apps, setApps] = useState(() => new Set(lastApps() ?? offered.filter((app) => app.available).map((app) => app.id).filter((id) => ['claude', 'codex'].includes(id))))
  // Nothing is drawn that the list would then push away.
  const waiting = reading && hosts.length === 0
  const waited = useRef(waiting)
  const words = filter.trim().toLowerCase()
  const shown = words ? hosts.filter((host) => `${host.name} ${host.address}`.toLowerCase().includes(words)) : hosts
  const chosen = hosts.filter((host) => ticked.has(host.name))

  const install = async () => {
    setBusy(true)
    setError(null)
    const ids = offered.map((app) => app.id).filter((id) => apps.has(id))
    keepApps(ids)
    try {
      await onInstall(chosen.map((host) => host.name), ids)
    } catch (err) {
      setError(errorCopy(err))
      setBusy(false)
    }
  }
  return (
    <>
      <div className="mc-dialog-body">
        {waiting && <p className="mc-quiet mc-late">Reading your SSH config</p>}
        {!waiting && <div data-arrives={waited.current ? '' : undefined}>
        {problem && <p className="mc-problem" role="alert">{problem}</p>}
        {!reading && !problem && hosts.length === 0 && <p className="mc-quiet">Your SSH config names no hosts. Type an address instead.</p>}
        {hosts.length > 8 && <input className="mc-filter" type="search" autoFocus aria-label="Find a host" placeholder="Find a host" value={filter} onChange={(event) => setFilter(event.target.value)} />}
        {hosts.length > 0 && (
          <ul className="mc-lines mc-hosts" aria-label="SSH hosts">
            {shown.map((host) => (
              <li key={host.name}>
                <label className="mc-line mc-open">
                  <input type="checkbox" checked={ticked.has(host.name)} onChange={() => onTick(host.name)} />
                  <span className="mc-line-name pv">{host.name}</span>
                  <span className="mc-line-note pv">{host.address === host.name ? '' : host.address}</span>
                  {added.has(host.name.toLowerCase()) && <span className="mc-line-note">Already added</span>}
                </label>
              </li>
            ))}
            {words && shown.length === 0 && <li className="mc-quiet">No host matches.</li>}
          </ul>
        )}
        <AddressField onAdd={onAdd} />
        {offered.length > 0 && (
          <fieldset className="mc-apps">
            <legend>Apps to install with it</legend>
            {offered.map((app) => (
              <label key={app.id}>
                <input type="checkbox" checked={apps.has(app.id)} onChange={() => setApps((before) => {
                  const next = new Set(before)
                  if (!next.delete(app.id)) next.add(app.id)
                  return next
                })} />
                {harnessLabel(app)}
              </label>
            ))}
          </fieldset>
        )}
        </div>}
      </div>
      <footer className="mc-dialog-foot">
        {error && <p className="mc-problem" role="alert">{error}</p>}
        <button type="button" className="dv-act mc-foot-back" onClick={onBack}>Back</button>
        <button type="button" className="mc-main" disabled={busy || chosen.length === 0} onClick={install}>
          {chosen.length === 0 ? 'Choose a machine' : chosen.length === 1 ? `Install on ${chosen[0].name}` : `Install on ${chosen.length} machines`}
        </button>
      </footer>
    </>
  )
}

/** One host being set up: the row of a machine, and under it what it asks. */
function RunLine({ run, onAct, onPaste = null, children = null }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const line = runLine(run)
  const act = (action, body) => async () => {
    setBusy(true)
    setError(null)
    try {
      await onAct(run.id, action, body)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="mc-run">
      <Row
        mark={<Desktop size={20} />}
        name={<span className="pv">{run.host}</span>}
        tone={line.tone}
        meta={<span role="status">{line.text}</span>}
      >
        {run.state === 'confirm_host' ? <>
          <button type="button" className="dv-act" disabled={busy} onClick={act('cancel')}>Skip</button>
          <button type="button" className="dv-act" disabled={busy} onClick={act('trust', { fingerprint: run.fingerprint })}>Yes, connect</button>
        </> : run.state === 'failed' ? <>
          <button type="button" className="dv-act" disabled={busy} onClick={act('cancel')}>Dismiss</button>
          {line.paste && onPaste && <button type="button" className="dv-act" aria-expanded={children ? true : undefined} onClick={onPaste}>Use a command</button>}
          {line.retry && <button type="button" className="dv-act" disabled={busy} onClick={act('retry')}>Try again</button>}
        </> : null}
      </Row>
      <div className="mc-run-more">
        {run.state === 'confirm_host' && <>
          <p className="mc-key">{run.fingerprint}</p>
          <p className="mc-quiet">To compare, run this on it: <span className="mc-key">ssh-keygen -lf /etc/ssh/ssh_host_{run.key_type ?? 'ed25519'}_key.pub</span></p>
        </>}
        {run.state === 'failed' && run.detail && <p className="mc-quiet">{run.detail}</p>}
        {error && <p className="mc-problem" role="alert">{error}</p>}
        {children}
      </div>
    </div>
  )
}

export function RunList({ runs, onAct }) {
  const { devices } = useConsole()
  const [pasting, setPasting] = useState(null)
  // An App chosen for this machine keeps its line when it has nothing left to ask.
  const wanted = useRef(lastApps() ?? [])
  return (
    <ul className="mc-lines mc-runs">
      {runs.map((run) => {
        const device = run.state === 'ready' ? (devices ?? []).find((row) => row.id === run.device_id) : null
        return (
          <li key={run.id}>
            <RunLine run={run} onAct={onAct} onPaste={() => setPasting((id) => (id === run.id ? null : run.id))}>
              {device ? <MachineApps device={device} online={device.online} wanted={wanted.current} />
                : pasting === run.id && run.state === 'failed' ? <PasteCommand onJoined={(id) => onAct(run.id, 'joined', { device_id: id })} /> : null}
            </RunLine>
          </li>
        )
      })}
    </ul>
  )
}
