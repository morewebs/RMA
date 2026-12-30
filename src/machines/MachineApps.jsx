import { useCallback, useEffect, useRef, useState } from 'react'
import { Plus } from '@phosphor-icons/react'
import HarnessManagerModal from '../HarnessManagerModal.jsx'
import SignInModal from '../SignInModal.jsx'
import { HarnessMark } from '../brand-marks.jsx'
import { errorCopy } from '../error-copy.js'
import { harnessRows } from '../harness-manager.js'
import { useConsole } from '../state/console.jsx'
import { useAppAccounts } from '../use-app-accounts.js'
import { appLine } from './app-words.js'
import { Row } from './parts.jsx'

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
  const installing = rows?.some((row) => row.installing || row.updating) ?? false
  useEffect(() => {
    if (!installing) return undefined
    const timer = setTimeout(() => setRevision((n) => n + 1), 2500)
    return () => clearTimeout(timer)
  }, [installing, answer])
  // An App that has not answered its machine yet, or was silent, may by now.
  const checks = rows?.map((row) => row.accounts?.check) ?? []
  const wait = !online ? null : checks.includes('pending') ? 2500 : checks.includes('unanswered') ? 10_000 : null
  useEffect(() => {
    if (!wait) return undefined
    const timer = setTimeout(() => setRevision((n) => n + 1), wait)
    return () => clearTimeout(timer)
  }, [wait, answer])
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
    <li>
      {line.signIn ? (
        <Row mark={<HarnessMark harness={row.id} size={18} />} name={row.name} meta="Not signed in">
          <button type="button" className="dv-act" onClick={() => onSignIn(row.id)}>Sign in<span className="mc-sr"> to {row.name}</span></button>
        </Row>
      ) : (
        <Row mark={<HarnessMark harness={row.id} size={18} />} name={row.name} meta={line.text || 'Installed'} action="Accounts" onOpen={() => onOpen(row.id)} />
      )}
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
  const [every, setEvery] = useState(false)
  // Only an answer that was waited for unfolds.
  const late = useRef(!rows)

  const installed = rows?.filter((row) => row.installed || row.installing) ?? []
  const possible = rows?.filter((row) => !row.installed && !row.installing && row.action.startsWith('install')) ?? []
  const offered = every ? possible : possible.filter((row) => (wanted ?? (installed.length ? [] : FIRST)).includes(row.id))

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
              <li key={row.id}>
                <Row mark={<HarnessMark harness={row.id} size={18} />} name={row.name}
                  tone={failed?.id === row.id ? 'bad' : undefined}
                  meta={failed?.id === row.id ? <span role="alert">{failed.text}</span> : working ? 'Installing' : 'Not installed'}>
                  {!working && !row.installed && (
                    <button type="button" className="dv-act" disabled={Boolean(busy)} onClick={() => install(row)}>Install<span className="mc-sr"> {row.name}</span></button>
                  )}
                </Row>
              </li>
            )
          })}
        </ul>
      )}
      {manage && possible.length > offered.length && <Row mark={<Plus size={17} />} name="Add an App" meta="Install another coding App on this machine" onOpen={() => setEvery(true)} />}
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
      {managing && (
        <HarnessManagerModal
          initialDeviceId={target}
          initialHarnessId={managing}
          web={web}
          stacked
          onClose={() => { setManaging(null); reload() }}
        />
      )}
    </>
  )
}
