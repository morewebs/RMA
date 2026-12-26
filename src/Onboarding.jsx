import { useEffect, useState } from 'react'
import { ArrowRight, CaretLeft } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { loadConnection } from './api/daemon.js'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import { harnessState, installOffer, installedHarnesses } from './onboarding-steps.js'
import { isMobile } from './platform.js'
import { hasTauri } from './platform.js'
import OnboardingOrb from './OnboardingOrb.jsx'
import {
  CONNECT_OFFER_MS,
  SLOW_BOOT_MS,
  connectFormLine,
  onboardingSteps,
  readyLine,
  stepIndex,
} from './onboarding-steps.js'
import './onboarding.css'

// The connect form's starting address. A saved one is the right answer (this console has
// talked to that daemon before); otherwise the placeholder describes the shape, never a
// literal port. It used to read http://127.0.0.1:5175, which is the browser dev server's
// own port: a person following it in the one fallback shown when nothing answered
// connected to the console's dev server and was told it could not be reached.
const savedAddress = () => {
  try {
    return loadConnection()?.url ?? ''
  } catch {
    return ''
  }
}
const ADDRESS_SHAPE = 'http://127.0.0.1:<the port the service printed>'
const CONNECT_HINT = 'The background service prints its address when it starts.'

// Open RMA lets the service finish starting without another click. If it
// cannot connect, the address form is a fallback. A machine with no Apps
// installed gets the optional install offer. The waiting screen can also
// open the address form directly and dismiss it again.
export default function Onboarding({ onDone, onDismiss = null, startManual = false }) {
  const { connection, capabilities, connect } = useConsole()
  const [step, setStep] = useState(startManual ? 'setup' : 'welcome') // welcome | setup | agents | ready
  const [manual, setManual] = useState(startManual)
  // Whether the beat has offered the connect form yet, and whether the form
  // on screen was opened from that offer (nothing has failed) or by the wait
  // running out.
  const [offered, setOffered] = useState(false)
  const [chosen, setChosen] = useState(false)
  const [url, setUrl] = useState(savedAddress)
  const [token, setToken] = useState('')
  // The harness manager, opened where the person already is. It installs
  // through its own chain; the wizard only opens it and takes the answer.
  const [managing, setManaging] = useState(false)
  const [slow, setSlow] = useState(false)
  const startsItself = hasTauri && !isMobile

  const offer = installOffer(capabilities)
  const installed = installedHarnesses(capabilities)
  // After manual connection, confirm what is available before entering RMA.
  const afterSetup = () => (offer.offer ? 'agents' : 'ready')

  const begin = () => {
    if (connection.state !== 'connected') {
      setStep('setup')
      return
    }
    if (offer.offer) setStep('agents')
    else onDone()
  }

  // The quiet setup beat: advance the moment the daemon answers; offer
  // the manual form only if it truly can't (an error, or, where nothing
  // here starts it, no answer). The app starts its own and says when that
  // failed: until then a slow start is only slow.
  useEffect(() => {
    if (step !== 'setup') return
    if (connection.state === 'connected') {
      if (!manual && !offer.offer) {
        onDone()
        return
      }
      setStep(afterSetup())
      return
    }
    if (connection.state === 'error') {
      setManual(true)
      return
    }
    const offerSoon = setTimeout(() => setOffered(true), CONNECT_OFFER_MS)
    const slowBoot = setTimeout(() => (startsItself ? setSlow(true) : setManual(true)), SLOW_BOOT_MS)
    return () => {
      clearTimeout(offerSoon)
      clearTimeout(slowBoot)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, connection.state, offer.offer, manual])

  // The offer stands down by itself once something is installed - the
  // manager installs, the poll reports it, and the step that offered it has
  // nothing left to offer.
  useEffect(() => {
    if (step === 'agents' && offer.known && !offer.offer) setStep('ready')
  }, [step, offer.known, offer.offer])

  const openForm = () => {
    setChosen(true)
    setManual(true)
  }
  // Back from a form opened by choice: the beat is still waiting, and still
  // moves on by itself the moment the service answers.
  const leaveForm = () => {
    setChosen(false)
    setManual(false)
  }

  const steps = onboardingSteps({ manual, offer: offer.offer })
  const dotOn = stepIndex(steps, step)

  // The ready screen is the wizard's last page, so back means the page
  // before it in the dots' own list: the install offer while the person
  // still has one to visit, otherwise the welcome. The quiet setup beat is
  // never a target - it has no control, and a connected console would land
  // on it only to be sent straight forward again.
  const backStep = (() => {
    for (let i = steps.indexOf('ready') - 1; i >= 0; i -= 1) {
      if (steps[i] !== 'setup') return steps[i]
    }
    return null
  })()

  // Only Apps that can actually start a task wear the ready ring on the
  // sphere; installed but unsigned-in Apps stay quiet until picked.
  const readyIds = installed.filter((h) => harnessState(h) === 'Ready').map((h) => h.id)

  return (
    <div className="ob" data-step={step} data-manual={(step === 'setup' && manual) || undefined}>
      <div className="ob-shell">
        <div className="ob-visual">
          <OnboardingOrb step={step} installed={readyIds} paused={managing} />
        </div>
        <div className="ob-copy">
          <div className="ob-stage" data-step={step} key={step}>
            {step === 'welcome' && (
              <>
                <h1 className="ob-title">A home for your coding Apps.</h1>
                <p className="ob-sub">Claude Code, Codex, and the rest of your toolkit in one workspace.</p>
                <div className="ob-actions">
                  <button className="ob-cta ob-cta--outline" onClick={begin}>
                    Open RMA
                    <ArrowRight size={15} weight="bold" aria-hidden="true" />
                  </button>
                </div>
              </>
            )}

            {step === 'setup' && !manual && (
              <>
                <h1 className="ob-title">Getting RMA ready</h1>
                <p className="ob-sub">{slow ? 'Still starting. The first time can take a minute or two.' : 'This only takes a moment.'}</p>
                {/* A phone has no service of its own to point at, so the offer
                    is for a computer only, as on the waiting screen. */}
                {!isMobile && (
                  <div className="ob-offer" data-offered={offered || undefined}>
                    <button type="button" className="ob-link" onClick={openForm} disabled={!offered}>
                      Connect by address instead
                    </button>
                  </div>
                )}
              </>
            )}

            {step === 'setup' && manual && (
              <>
                <h1 className="ob-title">Connect by address</h1>
                <p className="ob-sub">{connectFormLine({ chosen })}</p>
                <div className="ob-form">
                  <label className="ob-field">
                    <span className="ob-field-label">Service address</span>
                    <input
                      className="ob-input"
                      name="daemon-address"
                      aria-label="Service address"
                      placeholder={ADDRESS_SHAPE}
                      title={CONNECT_HINT}
                      value={url}
                      onChange={(e) => setUrl(e.target.value)}
                      autoComplete="off"
                      spellCheck={false}
                    />
                  </label>
                  {/* The key is a secret: masked as it is typed or pasted, with
                      autofill off like the console's other secret fields. */}
                  <label className="ob-field">
                    <span className="ob-field-label">Access key</span>
                    <input
                      className="ob-input"
                      type="password"
                      name="daemon-key"
                      aria-label="Access key"
                      placeholder="Key (from ~/.openremote/token)"
                      value={token}
                      onChange={(e) => setToken(e.target.value)}
                      autoComplete="off"
                      spellCheck={false}
                    />
                  </label>
                  <div
                    className="ob-form-error"
                    role={connection.state === 'error' ? 'alert' : undefined}
                  >
                    {connection.state === 'error' && <>Could not reach it: {connection.error}</>}
                  </div>
                  <div className="ob-form-actions">
                    <button
                      className="ob-cta ob-cta--primary"
                      onClick={() => connect(url.trim(), token.trim())}
                      disabled={!url.trim() || !token.trim()}
                    >
                      Connect
                      <ArrowRight size={16} weight="bold" aria-hidden="true" />
                    </button>
                    {onDismiss && (
                      <button type="button" className="ob-cta" onClick={onDismiss}>
                        Back
                      </button>
                    )}
                    {chosen && !onDismiss && (
                      <button type="button" className="ob-cta" onClick={leaveForm}>
                        Back
                      </button>
                    )}
                  </div>
                </div>
              </>
            )}

            {step === 'agents' && (
              <>
                <h1 className="ob-title">Add an App</h1>
                <p className="ob-sub">{offer.line}</p>
                <div className="ob-actions">
                  <button
                    type="button"
                    className="ob-cta ob-cta--primary"
                    onClick={() => setManaging(true)}
                  >
                    Install an App
                    <ArrowRight size={16} weight="bold" aria-hidden="true" />
                  </button>
                  <button type="button" className="ob-cta" onClick={() => setStep('ready')}>
                    Skip for now
                  </button>
                </div>
              </>
            )}

            {step === 'ready' && (
              <>
                {backStep && (
                  <button type="button" className="ob-back" onClick={() => setStep(backStep)}>
                    <CaretLeft size={14} weight="bold" />
                    Back
                  </button>
                )}
                <h1 className="ob-title">You&apos;re all set</h1>
                <p className="ob-sub">{readyLine(installed, { known: capabilities != null })}</p>
                <div className="ob-actions">
                  <button className="ob-cta ob-cta--primary" onClick={onDone}>
                    Open RMA
                    <ArrowRight size={16} weight="bold" aria-hidden="true" />
                  </button>
                </div>
              </>
            )}
          </div>

          {step !== 'welcome' && steps.length > 2 && (
            <div className="ob-footer">
              <div
                className="ob-progress"
                role="progressbar"
                aria-label="Setup progress"
                aria-valuemin={1}
                aria-valuemax={steps.length}
                aria-valuenow={dotOn + 1}
              >
                {steps.map((id, index) => (
                  <span key={id} aria-hidden="true" data-reached={index <= dotOn || undefined} />
                ))}
              </div>
            </div>
          )}
        </div>
      </div>
      {managing && <HarnessManagerModal onClose={() => setManaging(false)} />}
    </div>
  )
}
