import { useCallback, useEffect, useRef, useState } from 'react'
import HarnessManagerModal from '../HarnessManagerModal.jsx'
import SignInModal from '../SignInModal.jsx'
import { HarnessMark } from '../brand-marks.jsx'
import { errorCopy } from '../error-copy.js'
import { harnessRows } from '../harness-manager.js'
import { useConsole } from '../state/console.jsx'
import { useAppAccounts } from '../use-app-accounts.js'
import { appLine } from './app-words.js'

const FIRST = ['claude', 'codex']

// The last answers, so that a page opened again shows them at once.
const kept = new Map()
const keptAccounts = new Map()

export function useApps(deviceId, online) {
  const { apiFor, thisDevice } = useConsole()
  const [answer, setAnswer] = useState(() => kept.get(deviceId) ?? null)
  const [revision, setRevision] = useState(0)
  const target = deviceId === thisDevice ? null : deviceId
  useEffect(() => {
    if (!online) return undefined
    let left = false
    apiFor(target).machines().then((machines) => {
      const view = (machines ?? []).find((entry) => entry.machine?.this_machine)
      if (view) kept.set(deviceId, { view })
      if (!left) setAnswer(view ? { view } : { error: 'This machine did not return its App list.' })
    }).catch((error) => { if (!left) setAnswer({ error: errorCopy(error) }) })
    return () => { left = true }
  }, [apiFor, deviceId, target, online, revision])
  const rows = answer?.view ? harnessRows(answer.view, answer.view.installable) : null
  const installing = rows?.some((row) => row.installing) ?? false
  useEffect(() => {
    if (!installing) return undefined
    const timer = setTimeout(() => setRevision((n) => n + 1), 2500)
    return () => clearTimeout(timer)
  }, [installing, answer])
  return { target, rows, revision, view: answer?.view ?? null, error: answer?.error ?? null, reload: useCallback(() => setRevision((n) => n + 1), []) }
}

// An App that is there: what its sign-ins say, and the way to its accounts.
function InstalledApp({ row, deviceId, target, revision, onOpen, onSignIn }) {
  const { apiFor } = useConsole()
  const key = `${deviceId} ${row.id}`
  const read = useAppAccounts(apiFor, target, row.accounts?.supported ? row.id : null, { signInRevision: revision, keepListWhileRefreshing: true })
  const known = !row.accounts?.supported || read.error ? [] : read.loading ? keptAccounts.get(key) ?? null : read.accounts
  useEffect(() => { if (known) keptAccounts.set(key, known) }, [key, known])
  const line = appLine(row, known)
  return (
    <li className="mc-app">
      <button type="button" className="mc-line mc-open" onClick={() => onOpen(row.id)}>
        <span className="mc-line-name"><HarnessMark harness={row.id} size={15} />{row.name}</span>
        <span className="mc-line-note">{line.text}</span>
      </button>
      {line.signIn && <button type="button" className="mc-do" onClick={() => onSignIn(row.id)}>Sign in<span className="mc-sr"> to {row.name}</span></button>}
    </li>
  )
}

/**
 * The Apps of one machine: those it has, with the sign-in one still needs, and
 * `wanted` ones it could have. `manage` adds the way to all of them.
 */
export default function MachineApps({ device, online = true, wanted = null, manage = false, web = false }) {
  const { installHarness } = useConsole()
  const { target, rows, revision, view, error, reload } = useApps(device.id, online)
  const [busy, setBusy] = useState(null)
  const [failed, setFailed] = useState(null)
  const [signIn, setSignIn] = useState(null)
  const [managing, setManaging] = useState(null)
  // Only an answer that was waited for unfolds.
  const late = useRef(!rows)

  const installed = rows?.filter((row) => row.installed || row.installing) ?? []
  const offered = rows?.filter((row) => !row.installed && !row.installing && row.action.startsWith('install')
    && (wanted ?? (installed.length ? [] : FIRST)).includes(row.id)) ?? []

  const install = async (row) => {
    // One that needs a runtime first asks for it in the Apps window.
    if (row.action === 'install-runtime') { setManaging(row.id); return }
    setBusy(row.id)
    setFailed(null)
    try {
      await installHarness(view.machine.id, row.id, { deviceId: target })
    } catch (err) {
      setFailed({ id: row.id, text: errorCopy(err) })
    } finally {
      setBusy(null)
      reload()
    }
  }

  if (!online) return <p className="mc-quiet">Its Apps show here when it is back.</p>
  return (
    <>
      {error && <p className="mc-problem" role="alert">{error}</p>}
      {!rows && !error && <p className="mc-quiet mc-late">Reading its Apps</p>}
      {rows && (
        <ul className="mc-lines" data-arrives={late.current ? '' : undefined}>
          {[...installed, ...offered].map((row) => {
            const working = busy === row.id || row.installing
            if (row.installed && !working) {
              return <InstalledApp key={row.id} row={row} deviceId={device.id} target={target} revision={revision} onOpen={setManaging} onSignIn={setSignIn} />
            }
            return (
              <li className="mc-line" key={row.id}>
                <span className="mc-line-name"><HarnessMark harness={row.id} size={15} />{row.name}</span>
                <span className="mc-line-note" role={failed?.id === row.id ? 'alert' : undefined}>
                  {failed?.id === row.id ? failed.text
                    : working ? 'Installing' : ''}
                </span>
                {!working && !row.installed && (
                  <button type="button" className="mc-do" disabled={Boolean(busy)} onClick={() => install(row)}>Install<span className="mc-sr"> {row.name}</span></button>
                )}
              </li>
            )
          })}
        </ul>
      )}
      {manage && (rows || error) && <button type="button" className="mc-do" onClick={() => setManaging('')}>Manage Apps</button>}
      {signIn && (
        <SignInModal
          harnessId={signIn}
          deviceId={target}
          machineName={device.name}
          app={view?.harnesses?.find((app) => app.id === signIn)}
          signInMethods={view?.harnesses?.find((app) => app.id === signIn)?.sign_in_methods}
          web={web}
          onDone={() => { setSignIn(null); reload() }}
        />
      )}
      {managing !== null && (
        <HarnessManagerModal
          initialDeviceId={target}
          initialHarnessId={managing || null}
          web={web}
          stacked
          onClose={() => { setManaging(null); reload() }}
        />
      )}
    </>
  )
}
