// The Apps of one machine with their accounts on the page itself: the same
// list, limits and Add that Apps has on this computer.

import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { ArrowsClockwise, CaretRight, DownloadSimple, Plus } from '@phosphor-icons/react'
import AppAccounts from '../AppAccounts.jsx'
import HarnessManagerModal from '../HarnessManagerModal.jsx'
import SignInModal from '../SignInModal.jsx'
import { ManagerUsage, UsageRefresh, useAppUsage } from '../UsageDetails.jsx'
import { keysStayHere } from '../app-accounts.js'
import { USAGE_APPS } from '../app-usage.js'
import { HarnessMark } from '../brand-marks.jsx'
import { errorCopy } from '../error-copy.js'
import { hasTauri, isMobile } from '../platform.js'
import { useConsole } from '../state/console.jsx'
import { useApps } from './MachineApps.jsx'
import { Row } from './parts.jsx'

const FIRST = ['claude', 'codex']

// The accounts read last, so that a machine opened again is there at once.
const keptLists = new Map()

/** The accounts of every App, read together: the page then opens once, not App by App. */
function useLists(deviceId, target, rows) {
  const { apiFor } = useConsole()
  const ids = rows?.filter((row) => row.action === 'accounts').map((row) => row.id).join(' ')
  const key = `${deviceId} ${ids}`
  const [lists, setLists] = useState(null)
  useEffect(() => {
    if (ids === undefined) return undefined
    let left = false
    const wanted = ids.split(' ').filter(Boolean)
    Promise.all(wanted.map((id) => apiFor(target).appAccounts(id).then((answer) => [id, answer], () => [id, null]))).then((answers) => {
      const next = new Map(answers.filter(([, answer]) => Array.isArray(answer?.accounts)))
      keptLists.set(key, next)
      if (!left) setLists({ key, next })
    })
    return () => { left = true }
  }, [apiFor, target, ids, key])
  return lists?.key === key ? lists.next : keptLists.get(key) ?? null
}

export default function MachineAccounts({ device, online, web, here = false, phone = false, onSettled }) {
  const { apiFor, thisDevice, installHarness, updateHarness } = useConsole()
  const { target, rows, view, error, reload } = useApps(device.id, online)
  const lists = useLists(device.id, target, rows)
  const [revision, setRevision] = useState(0)
  const [busy, setBusy] = useState(null)
  const [failed, setFailed] = useState(null)
  const [signIn, setSignIn] = useState(null)
  const [managing, setManaging] = useState(null)
  // Every App that can still be installed, once somebody asked for more.
  const [every, setEvery] = useState(false)
  const root = useRef(null)

  const installed = rows?.filter((row) => row.installed) ?? []
  const offered = rows?.filter((row) => !row.installed && (row.installing || row.action.startsWith('install'))) ?? []
  const missing = every ? offered : offered.filter((row) => row.installing || busy === row.id || (!installed.length && FIRST.includes(row.id)))
  const usage = useAppUsage(apiFor, target, { enabled: online && installed.some((row) => USAGE_APPS.includes(row.id)), revision, keep: true })
  const ready = Boolean(error || (rows && lists))
  useEffect(() => { if (ready) onSettled?.() }, [ready, onSettled])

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
  const update = async (row) => {
    setBusy(row.id)
    setFailed(null)
    try {
      await updateHarness(view.machine.id, row.id, { deviceId: target })
    } catch (err) {
      setFailed({ id: row.id, text: errorCopy(err) })
    } finally {
      setBusy(null)
      reload()
    }
  }
  const beginSignIn = (id) => (account, { newAccount, method } = {}) => setSignIn({ id, account, newAccount, method })
  const signingIn = signIn && view?.harnesses?.find((app) => app.id === signIn.id)

  if (!online) return <p className="mc-quiet mc-part">Its Apps show here when it is back.</p>
  if (!ready) return <p className="mc-quiet mc-late mc-part">Reading its Apps</p>
  return (
    <>
      {error && <p className="mc-problem mc-part" role="alert">{error}</p>}
      {installed.map((row) => {
        const showUsage = USAGE_APPS.includes(row.id) && (row.action === 'accounts' || (row.ready && !row.usingApiKey))
        const heading = (
          <h2 className="mc-app-title">
            <button type="button" onClick={() => setManaging(row.id)} title={`${row.name} settings`}>
              <HarnessMark harness={row.id} size={20} />{row.name}<CaretRight size={14} aria-hidden="true" />
            </button>
          </h2>
        )
        return (
          <div className="mc-part mc-accounts" data-app={row.id} key={row.id}>
            {row.action === 'accounts' ? (
              <AppAccounts
                row={row}
                deviceId={target}
                apiFor={apiFor}
                heading={heading}
                known={lists?.get(row.id)}
                revision={revision}
                usage={showUsage ? usage : null}
                onSignIn={beginSignIn(row.id)}
                keysHere={keysStayHere({ web, phone: isMobile, deviceId: target, thisDevice })}
                here={hasTauri && !isMobile && !web && (target == null || target === thisDevice)}
                onChecked={reload}
                methods={view?.harnesses?.find((app) => app.id === row.id)?.sign_in_methods}
              />
            ) : (
              <section aria-label={row.name}>
                <div className="dv-apps-account-head">
                  {heading}
                  {showUsage && <UsageRefresh usage={usage} app={row.id} className="dv-apps-icon-button" />}
                  {row.canSignIn && <button type="button" className="dv-act" onClick={() => beginSignIn(row.id)(null)}>Sign in</button>}
                </div>
                <p className="mc-quiet">{row.statusLabel}</p>
                {showUsage && <ManagerUsage usage={usage} app={row.id} />}
              </section>
            )}
            {(row.updateAvailable || row.updating) && (
              <Row mark={<ArrowsClockwise size={17} />} name={row.latestVersion ? `Update to ${row.latestVersion}` : 'Update available'}
                tone={failed?.id === row.id ? 'bad' : undefined}
                meta={failed?.id === row.id ? <span role="alert">{failed.text}</span> : row.updating || busy === row.id ? 'Updating' : row.version && `It has ${row.version}`}>
                {!row.updating && busy !== row.id && <button type="button" className="dv-act" disabled={Boolean(busy)} onClick={() => update(row)}>Update<span className="mc-sr"> {row.name}</span></button>}
              </Row>
            )}
          </div>
        )
      })}
      {installed.some((row) => row.action === 'accounts') && (
        <p className="mc-quiet mc-part">These sign-ins stay on {here ? 'this computer' : <span className="pv">{device.name}</span>}. They are separate from your RMA login.</p>
      )}
      <section className="mc-part" aria-label="More Apps" ref={root}>
        <div data-arrives={every ? '' : undefined}>{missing.map((row) => (
          <Row key={row.id} mark={<HarnessMark harness={row.id} size={18} />} name={row.name}
            tone={failed?.id === row.id ? 'bad' : undefined}
            meta={failed?.id === row.id ? failed.text : row.installing || busy === row.id ? 'Installing' : 'Not installed'}>
            {!row.installing && busy !== row.id && <button type="button" className="dv-act" disabled={Boolean(busy)} onClick={() => install(row)}><DownloadSimple size={15} />Install</button>}
          </Row>
        ))}</div>
        {!every && offered.length > missing.length && <Row mark={<Plus size={17} />} name="Add an App" meta="Install another coding App on this machine" onOpen={() => setEvery(true)} />}
      </section>
      {signIn && (
        <SignInModal
          harnessId={signIn.id}
          deviceId={target}
          machineName={target ? device.name : undefined}
          accountId={signIn.account?.id}
          accountLabel={signIn.account?.label}
          authKind={signIn.account?.auth_kind}
          identityKnown={signIn.account?.identity_known}
          newAccount={signIn.newAccount}
          method={signIn.method}
          app={signingIn}
          signInMethods={signingIn?.sign_in_methods}
          web={web}
          onDone={() => {
            flushSync(() => setSignIn(null))
            // The form that led here is gone, so the keyboard goes on at this App.
            const part = root.current?.closest('.machines, .mc-phone-page')?.querySelector(`[data-app="${CSS.escape(signIn.id)}"]`)
            const next = part?.querySelector('.dv-apps-account-head > .dv-act') ?? part?.querySelector('.mc-app-title button')
            next?.focus({ preventScroll: true })
            setRevision((n) => n + 1)
            reload()
          }}
        />
      )}
      {managing && (
        <HarnessManagerModal
          initialDeviceId={target}
          initialHarnessId={managing}
          web={web}
          stacked={phone}
          onClose={() => { setManaging(null); setRevision((n) => n + 1); reload() }}
        />
      )}
    </>
  )
}
