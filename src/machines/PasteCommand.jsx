// Joining a machine by running one command on it. The command holds a one-time
// code, so it is made by the press that copies it and not before.

import { useEffect, useEffectEvent, useRef, useState } from 'react'
import CloudSignInLink from '../CloudSignInLink.jsx'
import { consoleError, errorCopy } from '../error-copy.js'
import { useConsole } from '../state/console.jsx'
import { useCloudSignIn } from '../use-cloud-sign-in.js'
import CommandText from './CommandText.jsx'
import { windowsCommand } from './machine-line.js'
import { Row, SystemMark } from './parts.jsx'

const KINDS = [['unix', 'Linux or Mac', 'in a terminal'], ['windows', 'Windows', 'in PowerShell']]
const commandFor = (enrollment, kind) => (kind === 'windows' ? windowsCommand(enrollment.install_command) : enrollment.install_command)
const expired = (enrollment) => enrollment.expires_at > 0 && Date.now() / 1000 >= enrollment.expires_at

export default function PasteCommand({ onJoined }) {
  const { createEnrollment, devices, refreshCloud } = useConsole()
  const signIn = useCloudSignIn()
  const [kind, setKind] = useState(null)
  const [enrollment, setEnrollment] = useState(null)
  const [copied, setCopied] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const [refusedAt, setRefusedAt] = useState(null)
  const known = useRef(null)
  const signInCount = signIn.cloud?.sign_in_revision
  const needsSignIn = refusedAt !== null

  const show = async (next, made = enrollment) => {
    setKind(next)
    setCopied(false)
    setError(null)
    if (busy) return
    setBusy(true)
    try {
      let current = made
      if (!current || expired(current)) {
        known.current = new Set((devices ?? []).map((device) => device.id))
        current = await createEnrollment()
        if (typeof current?.install_command !== 'string' || !current.install_command.trim()) {
          throw consoleError('No install command came back. Try again.')
        }
        setEnrollment(current)
        setRefusedAt(null)
      }
      const command = commandFor(current, next)
      if (!command) throw consoleError('This RMA cannot make a Windows command yet. Update it first.')
      try {
        await navigator.clipboard.writeText(command)
        setCopied(true)
      } catch {
        /* the command is on the page to copy */
      }
    } catch (err) {
      setEnrollment(null)
      if (err?.code === 'cloud_sign_in_required') setRefusedAt({ count: signInCount })
      else setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  useEffect(() => {
    if (!copied) return undefined
    const timer = setTimeout(() => setCopied(false), 2500)
    return () => clearTimeout(timer)
  }, [copied])

  // A finished sign-in goes on with the command that asked for it.
  const goOn = useEffectEvent(() => { if (kind) show(kind, null) })
  useEffect(() => {
    if (refusedAt && signInCount > (refusedAt.count ?? 0)) goOn()
  }, [refusedAt, signInCount])

  const joined = enrollment
    ? (devices ?? []).find((device) => !known.current.has(device.id) && device.created_via === 'enrollment')?.id ?? null
    : null
  const tellJoined = useEffectEvent((id) => onJoined(id))
  useEffect(() => { if (joined) tellJoined(joined) }, [joined])

  // Look for it more often than the console's own poll while somebody waits.
  const waiting = Boolean(enrollment) && !joined
  const [, setBeat] = useState(0)
  useEffect(() => {
    if (!waiting) return undefined
    const timer = setInterval(() => { setBeat((n) => n + 1); refreshCloud() }, 2000)
    return () => clearInterval(timer)
  }, [waiting, refreshCloud])

  const command = enrollment && kind ? commandFor(enrollment, kind) : null
  const over = enrollment && expired(enrollment)
  const signInText = signIn.guidance ?? (signIn.signingIn
    ? 'Finish signing in in your browser. The command comes after that.'
    : 'Your moreweb sign-in has ended. Sign in again to get a command.')

  return (
    <div className="mc-paste">
      <ul className="mc-lines">
        {KINDS.map(([id, name, where]) => (
          <li key={id}>
            <Row mark={<SystemMark device={{ platform: id === 'windows' ? 'windows' : 'linux' }} />} name={name} meta={`Runs ${where}`}>
              <button type="button" className="dv-act mc-copy" disabled={busy} onClick={() => show(id)}>
                {copied && kind === id && !over ? 'Copied' : 'Copy command'}<span className="mc-sr"> for {name}</span>
              </button>
            </Row>
            {kind === id && command && !over && (
              <div className="mc-under">
                <CommandText key={command} command={command} label={`Command for ${name}`} bare />
                <p role="status">Run it {where} on that machine. It works once, within an hour. <span className="mc-waits">Waiting for it to join.</span></p>
              </div>
            )}
            {kind === id && over && <p className="mc-under" role="status">That command expired. Copy a new one.</p>}
            {kind === id && error && <p className="mc-under mc-problem" role="alert">{error}</p>}
            {kind === id && needsSignIn && (
              <div className="mc-under">
                <p role="status">{signInText}</p>
                {signIn.alertFor(signInText) && <p className="mc-problem" role="alert">{signIn.alertFor(signInText)}</p>}
                <div className="mc-actions">
                  {signIn.signingIn ? <>
                    <button type="button" className="dv-act" disabled={!signIn.ready} onClick={signIn.open}>Open browser</button>
                    <button type="button" className="dv-act" disabled={!signIn.ready} onClick={signIn.copy}>{signIn.copied ? 'Link copied' : 'Copy link'}</button>
                    <button type="button" className="dv-act" onClick={signIn.cancel}>Cancel</button>
                  </> : <button type="button" className="dv-act" disabled={!signIn.ready} onClick={signIn.start}>Sign in again</button>}
                </div>
                {signIn.link && <CloudSignInLink link={signIn.link} />}
              </div>
            )}
          </li>
        ))}
      </ul>
    </div>
  )
}
