// What Cloud owes the user right where they work: a device that joined their
// account, said once (Machines keeps it, new-devices.js), and this computer
// being made a machine from another device, with the way to undo it.

import { useEffect, useRef, useState } from 'react'
import { useConsole } from './state/console.jsx'
import { madeMachineElsewhere, signedIn } from './cloud.js'
import { errorCopy } from './error-copy.js'
import { deviceNews, joinedWords, useNewDevices } from './new-devices.js'
import { toastStore } from './toasts.js'
import './notices.css'

const JOINED = 'devices-joined'

function load(key) {
  try {
    return JSON.parse(localStorage.getItem(key) ?? 'null')
  } catch {
    return null
  }
}

function save(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value))
  } catch {
    /* storage unavailable */
  }
}

export default function CloudNotices({ onReview }) {
  const { cloud, devices, thisDevice, setDeviceKind } = useConsole()
  const { account, fresh } = useNewDevices({ cloud, devices, thisDevice })
  const kindKey = `openremote-last-kind:${thisDevice}`
  const [lastKind, setLastKind] = useState(null)
  const [error, setError] = useState(null)
  const review = useRef(onReview)
  review.current = onReview
  const ready = signedIn(cloud) && account && thisDevice && (devices ?? []).length > 0
  const me = (devices ?? []).find((d) => d.id === thisDevice)

  const settleKind = (kind) => {
    save(kindKey, kind)
    setLastKind(kind)
  }

  useEffect(() => {
    if (!ready) return
    deviceNews.start(account, devices)
    let kind = load(kindKey)
    if (!kind && me) {
      kind = me.kind
      save(kindKey, kind)
    }
    setLastKind(kind)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ready, account, kindKey])

  // Any sign-in adds a device, so a join is the user's check on their own
  // account. It stays until it is read, and it is said once.
  useEffect(() => {
    if (!fresh.length) {
      toastStore.dismissKey(JOINED)
      return
    }
    const news = new Set(deviceNews.tell(account, fresh.map(({ id }) => id)))
    if (!news.size) return
    toastStore.push({
      key: JOINED, sticky: true, ...joinedWords(fresh.filter(({ id }) => news.has(id))),
      actions: [{ label: 'Review', run: () => review.current?.() }],
    })
  }, [account, fresh])

  // A kind change that is not news (made here, or reverted) is remembered
  // in an effect, never in the render body: a render can be thrown away
  // (StrictMode double-run, a concurrent update landing mid-render), and
  // a storage write from a render nobody committed to must not stand as
  // the last word. The baseline effect above establishes `lastKind`
  // first; until it has, there is nothing to reconcile against. The
  // `lastKind` dep re-runs this once the baseline lands, so the two never
  // race past each other.
  useEffect(() => {
    if (!me || lastKind == null || me.kind === lastKind) return
    if (madeMachineElsewhere(me.kind, lastKind, load(`openremote-kind-set-here:${thisDevice}`))) return
    // Changed here, or back: nothing to say, just remember it.
    settleKind(me.kind)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [me?.kind, lastKind])

  if (!ready) return null

  const madeMachine = me && madeMachineElsewhere(me.kind, lastKind, load(`openremote-kind-set-here:${thisDevice}`))
  if (!madeMachine && !error) return null

  return (
    <div className="cn-stack" role="status">
      {madeMachine && (
        <div className="cn-row">
          <span className="cn-text">
            This computer was made a machine: your other devices can run chats here while RMA is open.
          </span>
          <button
            type="button"
            className="cn-btn"
            onClick={async () => {
              setError(null)
              try {
                await setDeviceKind(thisDevice, 'desktop')
                settleKind('desktop')
              } catch (err) {
                setError(errorCopy(err))
              }
            }}
          >
            Undo
          </button>
          <button type="button" className="cn-btn" onClick={() => settleKind('machine')}>
            OK
          </button>
        </div>
      )}
      {error && (
        <div className="cn-row">
          <span className="cn-text">{error}</span>
          <button type="button" className="cn-btn" onClick={() => setError(null)}>
            OK
          </button>
        </div>
      )}
    </div>
  )
}
