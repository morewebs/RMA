// What changes a device's place in the account: whether other devices may run
// chats on it, and removing it. Removing a device takes it out of the Cloud:
// the chats it ran stay on it until they are deleted there, and its Local chats
// stay. Leaving Cloud from this computer deletes the synced copies held here,
// and the confirm says how many.

import { useState } from 'react'
import CloudSignInLink from './CloudSignInLink.jsx'
import { isPhone, selfLabel } from './cloud.js'
import { errorCopy } from './error-copy.js'
import { onEscape } from './machines/keep-focus.js'
import { useConsole } from './state/console.jsx'
import { useCloudSignIn } from './use-cloud-sign-in.js'

/** Whether another device can be told to run chats, or to stop. */
export const changesKind = (device, thisDevice) => device.created_via !== 'enrollment' && device.id !== thisDevice
  && !isPhone(device) && device.kind !== 'web' && device.platform !== 'web'

/** `only` is the one thing asked for, 'remove' or 'kind', and `onClose` leaves it undone. */
export default function DeviceActions({ device, onRemoved, className = 'dv-act', only = null, onClose = null }) {
  const { sessions, thisDevice, setDeviceKind, removeDevice } = useConsole()
  const [confirmRemove, setConfirmRemove] = useState(only === 'remove')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  // The account's sign-in can end while this computer stays connected. Holds
  // the count of finished sign-ins at the refusal: the next one settles it.
  const [refusedAt, setRefusedAt] = useState(null)
  const signIn = useCloudSignIn()
  const signInCount = signIn.cloud?.sign_in_revision
  const needsSignIn = refusedAt !== null && refusedAt.count === signInCount
  const signInText = signIn.guidance ?? (signIn.signingIn
    ? 'Finish signing in to your moreweb account in your browser.'
    : `Your moreweb sign-in on this ${isPhone(signIn.cloud?.device) ? 'phone' : 'computer'} has ended. Sign in again to change your devices.`)
  const signInAlert = needsSignIn ? signIn.alertFor(signInText) : null
  const isMe = device.id === thisDevice
  // Leaving Cloud here deletes all synced copies, even those that run elsewhere.
  // Removing another device only concerns that device's chats.
  let affectedChats = 0
  if (confirmRemove) {
    for (const { executor } of sessions ?? []) {
      if (isMe ? executor : executor === device.id) affectedChats++
    }
  }
  const chatCount = (n) => `${n} synced ${n === 1 ? 'chat' : 'chats'}`

  const act = async (action) => {
    setBusy(true)
    setError(null)
    setRefusedAt(null)
    try {
      await action()
    } catch (err) {
      if (err?.code === 'cloud_sign_in_required') setRefusedAt({ count: signInCount })
      else setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  const canChangeKind = changesKind(device, thisDevice)
  const keep = () => (only ? onClose?.() : setConfirmRemove(false))

  return (
    <>
      {needsSignIn ? (signIn.signingIn ? (
        <>
          <button type="button" className={className} onClick={signIn.open} disabled={!signIn.ready} aria-disabled={signIn.busy || undefined}>Open browser</button>
          <button type="button" className={className} onClick={signIn.copy} disabled={!signIn.ready} aria-disabled={signIn.busy || undefined}>{signIn.copied ? 'Link copied' : 'Copy link'}</button>
          <button type="button" className={className} onClick={signIn.cancel}>Cancel</button>
        </>
      ) : (
        <button type="button" className={className} onClick={signIn.start} disabled={!signIn.ready} aria-disabled={signIn.busy || undefined}>Sign in again</button>
      )) : <>
        {canChangeKind && !confirmRemove && (
          <button
            type="button"
            className={className}
            disabled={busy}
            onClick={() => act(async () => {
              await setDeviceKind(device.id, device.kind === 'machine' ? 'desktop' : 'machine')
              if (only) onClose?.()
            })}
          >
            {device.kind === 'machine' ? 'Stop running chats for other devices' : 'Make it a machine'}
          </button>
        )}
        {confirmRemove ? (
          <span className="dv-question" role="group" aria-label="Remove" onKeyDown={onEscape(keep)}>
            {/* The safe answer first: the eye, the cursor and the Tab order
                all reach "Keep" before the press that leaves. */}
            <button type="button" className={className} autoFocus data-dialog-initial="" onClick={keep}>Keep</button>
            <button
              type="button"
              className={className}
              data-danger=""
              disabled={busy}
              onClick={() => act(async () => {
                await removeDevice(device.id)
                onRemoved?.()
              })}
            >
              {isMe ? 'Leave Cloud' : 'Remove'}
            </button>
          </span>
        ) : only ? (
          <button type="button" className={className} onClick={keep}>Cancel</button>
        ) : (
          <button type="button" className={className} onClick={() => setConfirmRemove(true)}>
            {isMe ? `Remove ${selfLabel(device).toLowerCase()}` : 'Remove'}
          </button>
        )}
      </>}
      {error && <p className="dv-actions-note dv-error" role="alert">{error}</p>}
      {needsSignIn && <p className="dv-actions-note" role="status">{signInText}</p>}
      {signInAlert && <p className="dv-actions-note dv-error" role="alert">{signInAlert}</p>}
      {needsSignIn && signIn.link && <CloudSignInLink link={signIn.link} />}
      {confirmRemove && !needsSignIn && (
        <p className="dv-actions-note">
          {isMe && isPhone(device)
            ? `This phone leaves your Cloud and deletes its ${chatCount(affectedChats)} here. Its Local chats stay.`
            : isMe
              ? `This computer leaves your Cloud and deletes its ${chatCount(affectedChats)} here. Its Local chats stay.`
              : affectedChats === 0
                ? <><span className="pv">{device.name}</span> leaves your Cloud. Its copies of synced chats stay on it until they are deleted there. Its Local chats stay.</>
                : <><span className="pv">{device.name}</span> leaves your Cloud. Its {chatCount(affectedChats)} stay on it until they are deleted there, and they stay listed in Cloud chats. Its Local chats stay.</>}
        </p>
      )}
    </>
  )
}
