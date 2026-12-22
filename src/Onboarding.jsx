import { useEffect, useState } from 'react'
import { CaretLeft } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { loadConnection } from './api/daemon.js'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import { harnessName } from './harness-names.js'
import { HarnessMark } from './brand-marks.jsx'
import { isMobile } from './platform.js'
import {
  CONNECT_OFFER_MS,
  SLOW_BOOT_MS,
  connectFormLine,
  harnessState,
  installOffer,
  installedHarnesses,
  onboardingSteps,
  readyLine,
  stepIndex,
} from './onboarding-steps.js'
import { MAX_NAME, NAME_KEY, OFFERED_KEY, STEP_KEY, cleanName } from './onboarding-story.js'
import PracticeStep from './PracticeStep.jsx'
import { sampleChats } from './demo/store.js'
import { t } from './i18n/index.js'
import './onboarding.css'

// Every harness the daemon can drive, in their own spellings - the
// welcome names them all rather than one.
const ALL_HARNESSES = new Intl.ListFormat('en', { type: 'conjunction' }).format(
  ['claude', 'codex', 'grok', 'pi', 'opencode', 'agy', 'kilo'].map(harnessName),
)

const stored = (key) => {
  try {
    return localStorage.getItem(key) ?? ''
  } catch {
    return ''
  }
}
const store = (key, value) => {
  try {
    if (value) localStorage.setItem(key, value)
    else localStorage.removeItem(key)
  } catch {
    /* storage unavailable */
  }
}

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

// The happy path is the welcome, then the ready screen, and the user never
// sees connection plumbing: the daemon comes up with the app. A quiet setup
// beat shows only while it boots (a moment), and the manual connect form is
// a fallback for when auto-connection genuinely fails (browser mode, a
// daemon that never answered). A few seconds into the beat it offers the way
// to that form in a slot that was there all along, for someone who has
// nothing to wait for. A machine with no harness installed gets one
// more step between them: the offer to install an agent, which opens the
// harness manager on top of the wizard and comes straight back. It is an
// offer, not a gate - Skip for now lands on the ready screen, which says how
// to add one later. `startManual` opens straight on the connect form, for the
// waiting screen's "connect by address" link, and `onDismiss` closes it again
// for someone who opened it to look. A first run also rehearses an approval
// before the ready screen; `resumeAt` picks a half finished one up where it
// stopped.
export default function Onboarding({ onDone, onDismiss = null, startManual = false, resumeAt = null }) {
  const { connection, capabilities, connect } = useConsole()
  // welcome | setup | agents | practice | ready
  const [resume] = useState(() => (resumeAt === 'welcome' ? null : resumeAt))
  const [step, setStep] = useState(resume ? 'setup' : startManual ? 'setup' : 'welcome')
  const [name, setName] = useState(() => stored(NAME_KEY))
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

  const offer = installOffer(capabilities)
  const installed = installedHarnesses(capabilities)
  // The step after the connection: the install offer when the machine has no
  // harness at all, otherwise the ready screen. One function, so the button
  // and the quiet beat that follows the daemon's answer cannot disagree.
  // The connect form reached from a running console is only a door, so it
  // rehearses nothing.
  const afterSetup = () => resume ?? (offer.offer ? 'agents' : startManual ? 'ready' : 'practice')
  const afterAgents = startManual ? 'ready' : 'practice'

  // Where a first run left halfway picks up, and that it was offered.
  useEffect(() => {
    if (!startManual && step !== 'setup') store(STEP_KEY, step)
  }, [step, startManual])
  useEffect(() => {
    if (resumeAt) store(OFFERED_KEY, '1')
  }, [resumeAt])

  const begin = () => {
    if (connection.state === 'connected') setStep(afterSetup())
    else setStep('setup')
  }

  // The quiet setup beat: advance the moment the daemon answers; offer
  // the manual form only if it truly can't (an error, or a slow boot).
  useEffect(() => {
    if (step !== 'setup') return
    if (connection.state === 'connected') {
      setStep(afterSetup())
      return
    }
    if (connection.state === 'error') {
      setManual(true)
      return
    }
    const offerSoon = setTimeout(() => setOffered(true), CONNECT_OFFER_MS)
    const slowBoot = setTimeout(() => setManual(true), SLOW_BOOT_MS)
    return () => {
      clearTimeout(offerSoon)
      clearTimeout(slowBoot)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, connection.state, offer.offer])

  // The offer stands down by itself once something is installed - the
  // manager installs, the poll reports it, and the step that offered it has
  // nothing left to offer.
  useEffect(() => {
    if (step === 'agents' && offer.known && !offer.offer) setStep(afterAgents)
  }, [step, offer.known, offer.offer, afterAgents])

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

  const steps = onboardingSteps({ manual, offer: offer.offer, practice: !startManual })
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

  return (
    <div className="ob">
      <div className="ob-panel">
        <div className="ob-stage" data-step={step} key={step}>
        {step === 'welcome' && (
          <>
            <h1 className="ob-title">One window for all your coding agents</h1>
            <p className="ob-sub">
              Run {ALL_HARNESSES} side by side. Start tasks, follow every session as it
              runs, approve what the agents do, and put routine work on a schedule.
            </p>
            {!startManual && (
              <label className="ob-name">
                <span className="pn-detail">{t('What should RMA call you?')}</span>
                <input
                  className="ob-input"
                  value={name}
                  maxLength={MAX_NAME}
                  autoComplete="off"
                  onChange={(e) => {
                    setName(e.target.value)
                    store(NAME_KEY, cleanName(e.target.value))
                  }}
                />
              </label>
            )}
            <button className="ob-cta ob-cta--outline" onClick={begin}>
              Get started
            </button>
          </>
        )}

        {step === 'setup' && !manual && (
          <>
            <h1 className="ob-title">Getting RMA ready</h1>
            <p className="ob-sub">This only takes a moment.</p>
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
            <div className="ob-harnesses">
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
              {/* The key is a secret: masked as it is typed or pasted, with
                  autofill off like the console's other secret fields. */}
              <input
                className="ob-input"
                type="password"
                name="daemon-key"
                aria-label="Access key"
                dir="ltr"
                placeholder="Key (from ~/.openremote/token)"
                value={token}
                onChange={(e) => setToken(e.target.value)}
                autoComplete="off"
                spellCheck={false}
              />
              <button
                className="ob-harness ob-cta ob-cta--primary"
                onClick={() => connect(url.trim(), token.trim())}
                disabled={!url.trim() || !token.trim()}
              >
                Connect
              </button>
              {connection.state === 'error' && (
                <p className="ob-sub">Could not reach it: {connection.error}</p>
              )}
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
          </>
        )}

        {step === 'agents' && (
          <>
            <button type="button" className="ob-back" onClick={() => setStep('welcome')}>
              <CaretLeft className="rtl-flip" size={14} weight="bold" />
              Back
            </button>
            <h1 className="ob-title">Add an App</h1>
            <p className="ob-sub">{offer.line}</p>
            <div className="ob-harnesses">
              <button
                type="button"
                className="ob-cta ob-cta--primary"
                onClick={() => setManaging(true)}
              >
                Install an App
              </button>
              <button type="button" className="ob-cta" onClick={() => setStep(afterAgents)}>
                Skip for now
              </button>
            </div>
          </>
        )}

        {step === 'practice' && (
          <>
            <button type="button" className="ob-back" onClick={() => setStep(offer.offer ? 'agents' : 'welcome')}>
              <CaretLeft className="rtl-flip" size={14} weight="bold" />
              Back
            </button>
            <PracticeStep onContinue={() => setStep('ready')} />
          </>
        )}

        {step === 'ready' && (
          <>
            {backStep && (
              <button type="button" className="ob-back" onClick={() => setStep(backStep)}>
                <CaretLeft className="rtl-flip" size={14} weight="bold" />
                Back
              </button>
            )}
            <h1 className="ob-title">You&apos;re all set{cleanName(name) ? `, ${cleanName(name)}` : ''}</h1>
            <p className="ob-sub">{readyLine(installed, { known: capabilities != null })}</p>
            <div className="ob-harnesses">
              {installed.map((h) => {
                const state = harnessState(h)
                return (
                  <div
                    className={`ob-harness${state === 'Ready' ? ' signed' : ' ob-harness--quiet'}`}
                    key={h.id}
                  >
                    <HarnessMark harness={h.id} size={16} />
                    <span className="ob-harness-name">{harnessName(h.id)}</span>
                    <span className="ob-harness-state">{state}</span>
                  </div>
                )
              })}
            </div>
            <button className="ob-cta ob-cta--primary" onClick={onDone}>
              Open RMA
            </button>
            {!isMobile && (
              <button type="button" className="ob-cta" onClick={sampleChats.start}>
                {t('Try sample chats')}
              </button>
            )}
          </>
        )}
        </div>

        <div className="ob-footer">
          <div className="ob-progress" role="progressbar" aria-label="Setup progress"
            aria-valuemin={1} aria-valuemax={steps.length} aria-valuenow={dotOn + 1}>
            {steps.map((id, index) => (
              <span key={id} aria-hidden="true" data-reached={index <= dotOn || undefined} />
            ))}
          </div>
        </div>
      </div>
      {managing && <HarnessManagerModal onClose={() => setManaging(false)} />}
    </div>
  )
}
