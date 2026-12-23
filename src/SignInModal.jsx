import { useEffect, useId, useRef, useState } from 'react'
import { ArrowClockwise, ArrowSquareOut, Browser, CaretDown, CaretRight, Check, Copy, Globe, Key, X } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { addressLabel, appDeviceCode, readCodexSignIn, readSignInWords } from './signin-words.js'
import { harnessName } from './harness-names.js'
import { CHATGPT_SIGNIN_HARNESSES } from './harness-manager.js'
import { HarnessMark } from './brand-marks.jsx'
import { ModelMark } from './model-marks.jsx'
import { CHATGPT_PLAN, codexSignInChoices, createNamedAppAccount, relayAppAccountSignIn } from './app-accounts.js'
import { AccountEditor, ChatGPTUsageLink } from './AppAccounts.jsx'
import { openAppSignInPage } from './app-signin.js'
import { hasTauri, isMobile, webLink } from './platform.js'
import { loadPrefs } from './settings.js'
import './signin.css'

const PLAN_WELCOME_KEY = 'openremote.chatgpt-plan-welcome'
// Grok opens its page itself and has no way to be asked not to. A second tab
// from RMA would be one too many.
const OPENS_ITS_OWN_PAGE = new Set(['grok'])

export default function SignInModal(props) {
  return <SignInFlow key={JSON.stringify([props.harnessId, props.deviceId, props.accountId])} {...props} />
}

function SignInFlow(props) {
  const [attempt, setAttempt] = useState(0)
  const [selected, setSelected] = useState(null)
  const [created, setCreated] = useState(null)
  const { thisDevice, apiFor } = useConsole()
  // Inventory refreshes can happen while the modal is open. An attempt must
  // not change method or start again on its own when the inventory updates.
  const [{ choices, browserHere }] = useState(() => {
    const browserHere = hasTauri && !isMobile && !props.web &&
      (props.deviceId == null || props.deviceId === thisDevice)
    const choices = props.harnessId !== 'codex' ? [] : codexSignInChoices(props.signInMethods, {
      browserHere,
      named: Boolean(props.accountId),
      newAccount: props.newAccount,
      authKind: props.authKind,
      allowNamedAccounts: props.allowNamedAccounts,
    })
    return { choices, browserHere }
  })
  const pinnedPlan = props.authKind === CHATGPT_PLAN
  const choose = !pinnedPlan && (choices.length > 1 || choices.includes(CHATGPT_PLAN))
  if (choose && !selected) {
    return <CodexMethodPicker {...props} choices={choices} onSelect={setSelected} />
  }
  const method = selected ?? (pinnedPlan ? CHATGPT_PLAN : choices[0])
  if (method === CHATGPT_PLAN && !pinnedPlan && !props.accountId && !created) {
    return <AccountEditor editor={{ kind: 'add' }} appName="Codex" plan
      onSave={async (label) => setCreated(await createNamedAppAccount(apiFor(props.deviceId), 'codex', label))}
      onClose={() => setSelected(null)} />
  }
  const canChooseMethod = choose && method !== CHATGPT_PLAN
  return <SignInAttempt
    key={attempt}
    {...props}
    accountId={created?.id ?? props.accountId}
    accountLabel={created?.label ?? props.accountLabel}
    method={method}
    unavailable={pinnedPlan && !choices.includes(CHATGPT_PLAN)}
    browserHere={browserHere}
    onRetry={() => {
      if (canChooseMethod) setSelected(null)
      else setAttempt((n) => n + 1)
    }}
    canChooseMethod={canChooseMethod}
  />
}

function SignInHeader({ harnessId, title, titleId, description, descriptionId, accountLabel, where, onClose }) {
  return <header className="si-head">
    <div className="si-brand" aria-hidden="true"><HarnessMark harness={harnessId} size={22} /></div>
    <div className="si-heading">
      <h2 className="si-title" id={titleId}>{title}</h2>
      <p className="si-hint" id={descriptionId} role="status">{description}</p>
      {(accountLabel || where) && <p className="si-context">{[accountLabel, where].filter(Boolean).join(' · ')}</p>}
    </div>
    <button type="button" className="si-close" onClick={onClose} aria-label="Close sign-in" title="Close sign-in">
      <X size={17} />
    </button>
  </header>
}

function CodexMethodPicker({ harnessId, onDone, onSelect, accountLabel, machineName, choices }) {
  const titleId = useId()
  const descriptionId = useId()
  const panelRef = useRef(null)
  useBack(true, onDone)
  useDialog(panelRef, onDone)
  return <div className="si-backdrop" onMouseDown={(e) => {
    if (e.target === e.currentTarget) onDone()
  }}>
    <div className="si-modal si-modal--codex" ref={panelRef} tabIndex={-1} role="dialog"
      aria-modal="true" aria-labelledby={titleId} aria-describedby={descriptionId}>
      <SignInHeader harnessId={harnessId} title="Sign in to Codex" titleId={titleId}
        description="Choose how to sign in with your ChatGPT account." descriptionId={descriptionId}
        accountLabel={accountLabel} where={machineName} onClose={onDone} />
      <section className="si-content si-methods" aria-label="Sign-in methods">
        {choices.includes('browser_oauth') && <button type="button" className="si-method" data-dialog-initial onClick={() => onSelect('browser_oauth')}>
          <Browser size={21} aria-hidden="true" />
          <span><strong>Continue in browser</strong><small>Use a browser on this machine.</small></span>
          <CaretRight size={14} aria-hidden="true" />
        </button>}
        {choices.includes('device_code') && <button type="button" className="si-method" data-dialog-initial={choices[0] === 'device_code' || undefined} onClick={() => onSelect('device_code')}>
          <Key size={21} aria-hidden="true" />
          <span><strong>Use a device code</strong><small>Enter a one-time code in any browser.</small></span>
          <CaretRight size={14} aria-hidden="true" />
        </button>}
        {choices.includes(CHATGPT_PLAN) && <button type="button" className="si-method" data-dialog-initial={choices[0] === CHATGPT_PLAN || undefined} onClick={() => onSelect(CHATGPT_PLAN)}>
          <ModelMark maker="openai" size={21} />
          <span><strong>Continue with ChatGPT</strong><small>Use your ChatGPT plan for eligible Codex requests.</small></span>
          <CaretRight size={14} aria-hidden="true" />
        </button>}
      </section>
      <footer className="si-footer"><div className="si-footer-actions">
        <button type="button" className="si-text-button" onClick={onDone}>Cancel</button>
      </div></footer>
    </div>
  </div>
}

function SignInAttempt({ harnessId, onDone, onRetry, method, browserHere, canChooseMethod, unavailable, deviceId = null, accountId = null, accountLabel = null, machineName = null }) {
  const { apiFor, devices, signIn, feedSignIn, stopSignIn } = useConsole()
  const titleId = useId()
  const descriptionId = useId()
  const transcriptId = useId()
  const panelRef = useRef(null)
  const relayRef = useRef(null)
  const autoOpened = useRef(false)
  const [opensPages] = useState(() => loadPrefs().open_sign_in_pages)
  const openRequest = useRef(0)
  const transcriptRef = useRef(null)
  const [view, setView] = useState(null)
  const [error, setError] = useState(null)
  const [actionError, setActionError] = useState(null)
  const [answer, setAnswer] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [stopping, setStopping] = useState(false)
  const [browser, setBrowser] = useState(null)
  const [copy, setCopy] = useState({})
  const [showWords, setShowWords] = useState(false)
  const [firstPlanSignIn] = useState(() => {
    if (method !== CHATGPT_PLAN) return false
    try { return !localStorage.getItem(PLAN_WELCOME_KEY) } catch { return true }
  })
  const copyRequest = useRef({})

  useEffect(() => {
    let cancelled = false
    // React can discard an effect before it ever paints. Don't start that
    // login, and never let a cancelled relay update a later attempt.
    Promise.resolve().then(() => {
      if (cancelled || unavailable) return
      if (method === CHATGPT_PLAN && !accountId) throw new Error('A named Codex account is required.')
      const onBeat = (beat) => { if (!cancelled) setView(beat) }
      const options = method ? { method } : {}
      const relay = accountId
        ? relayAppAccountSignIn(apiFor(deviceId), harnessId, accountId, onBeat, options)
        : signIn(harnessId, { onBeat, deviceId, ...options })
      relayRef.current = relay
      return relay.promise
    }).catch((err) => {
      if (!cancelled && !err?.cancelled) setError(errorCopy(err))
    })
    return () => {
      cancelled = true
      relayRef.current?.cancel()
      relayRef.current = null
    }
    // A login belongs to the attempt, not the current provider render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [harnessId, deviceId, accountId, method, unavailable])

  useEffect(() => {
    if (showWords) transcriptRef.current?.scrollTo({ top: transcriptRef.current.scrollHeight })
  }, [showWords, view?.lines?.length])

  const name = harnessName(harnessId)
  const plan = method === CHATGPT_PLAN
  const chatGptFlow = !accountId && CHATGPT_SIGNIN_HARNESSES.has(harnessId)
  const settled = view?.done
  useEffect(() => {
    if (firstPlanSignIn && settled?.ok) {
      try { localStorage.setItem(PLAN_WELCOME_KEY, '1') } catch { /* The welcome can still appear. */ }
    }
  }, [firstPlanSignIn, settled?.ok])
  const ended = !!(settled || error || unavailable)
  const typedMethod = harnessId === 'codex' && (method ?? view?.method)
  const read = typedMethod ? readCodexSignIn(view?.lines, typedMethod) : readSignInWords(view?.lines)
  // The page the App meant to open here. It returns by itself, with no code to paste.
  const localPage = browserHere ? webLink(view?.page) : null
  const address = ended || stopping || ((typedMethod === 'browser_oauth' || plan) && !browserHere) ? null : localPage ?? read.address
  const opensItself = OPENS_ITS_OWN_PAGE.has(harnessId) && browserHere && !localPage
  const autoAddress = opensPages && !opensItself && address && (localPage ?? read.autoAddress)
  const deviceCode = address ? (typedMethod ? read.deviceCode : appDeviceCode(read.words, !!accountId)) : null
  const where = machineName ?? devices?.find((device) => device.id === deviceId)?.name
  const expired = !settled?.ok && /timed out|expir/i.test(settled?.text ?? '')
  const stopped = settled?.text === 'stopped' || settled?.text === 'Sign-in cancelled.'
  const pasteRedirectPrompt = !localPage && !typedMethod && !ended && !accountId && !deviceCode && !!view &&
    read.words.some((line) => /\bpaste\b.*\b(?:redirect\s*url|url)\b/i.test(line))
  const needsAnswer = !localPage && !typedMethod && !ended && !accountId && !deviceCode && !!view &&
    (read.words.some((line) => /\b(?:paste|enter)\b.*\bcode\b/i.test(line)) || pasteRedirectPrompt || (harnessId === 'claude' && !!address))

  const openAddress = async (target) => {
    const request = ++openRequest.current
    setBrowser({ address: target, status: 'opening' })
    let opened = false
    try { opened = await openAppSignInPage(target) } catch { /* Leave the manual options available. */ }
    if (openRequest.current === request) {
      setBrowser({ address: target, status: opened ? 'opened' : 'blocked' })
    }
  }

  useEffect(() => {
    if (!autoAddress || autoOpened.current) return
    autoOpened.current = true
    void openAddress(autoAddress)
  }, [autoAddress])

  const copyValue = async (kind, value) => {
    const request = Symbol()
    copyRequest.current[kind] = request
    let ok = false
    try {
      await navigator.clipboard.writeText(value)
      ok = true
    } catch { /* Show the original value for manual copying. */ }
    if (copyRequest.current[kind] === request) {
      setCopy((current) => ({ ...current, [kind]: { value, ok } }))
      // The line under the address speaks for the latest press.
      if (kind === 'link') setBrowser(null)
    }
  }

  const submit = async (event) => {
    event.preventDefault()
    if (!answer.trim() || submitting) return
    setSubmitting(true)
    setActionError(null)
    try {
      await feedSignIn(harnessId, answer.trim(), deviceId)
      setAnswer('')
    } catch (err) {
      setActionError(errorCopy(err))
    } finally {
      setSubmitting(false)
    }
  }

  const stop = () => accountId || view?.run_id ? relayRef.current?.stop?.() : stopSignIn(harnessId, deviceId)
  const stopAttempt = async () => {
    setStopping(true)
    setActionError(null)
    try {
      await stop()
    } catch (err) {
      setActionError(errorCopy(err))
    } finally {
      setStopping(false)
    }
  }
  const canStop = accountId || typedMethod ? !!view?.run_id && !!view?.running : true
  const close = () => {
    // Scoped relays clean up their own run, including a start still waiting
    // for its receipt. A bare stop could cancel a different console's login.
    if (!ended && !stopping && !accountId && !typedMethod && !view?.run_id && relayRef.current) stop().catch(() => {})
    onDone()
  }

  useBack(true, close)
  useDialog(panelRef, close)

  const title = settled?.ok ? (firstPlanSignIn ? 'You’re using your ChatGPT plan' : chatGptFlow ? `Signed in to ${name} with ChatGPT` : `Signed in to ${name}`)
    : expired ? 'Sign-in link expired'
      : stopped ? 'Sign-in canceled'
        : ended ? `Couldn't sign in to ${name}` : (chatGptFlow || plan ? `Sign in to ${name} with ChatGPT` : `Sign in to ${name}`)
  let description = 'Waiting for the App to provide a sign-in link.'
  if (unavailable) description = 'Reconnect this ChatGPT plan account in RMA on the computer where it was added.'
  else if (expired) description = 'Start a new attempt to get a fresh link.'
  else if (settled?.ok && firstPlanSignIn) description = 'Eligible Codex requests use your ChatGPT plan. You can change access in ChatGPT settings.'
  else if (settled?.ok) description = 'You can return to RMA.'
  else if (stopped) description = 'You can start a new sign-in whenever you’re ready.'
  else if (ended) description = error || (typedMethod ? settled?.text : null) || 'The App ended this attempt. Try again, or check the sign-in details.'
  else if (stopping) description = 'Stopping this sign-in attempt.'
  else if (plan) description = 'Review access to your ChatGPT plan in your browser, then return here.'
  else if (typedMethod === 'browser_oauth') description = 'Finish in a browser on this machine, then return here.'
  else if (typedMethod === 'device_code') description = 'Enter the one-time code on the sign-in page.'
  else if (address && deviceCode) description = 'Enter the code below on the sign-in page.'
  else if (address && pasteRedirectPrompt) description = 'Finish signing in in your browser. If the automatic return does not complete, paste the final redirect URL here.'
  else if (address && needsAnswer) description = 'Sign in in your browser, then paste the authorization code here.'
  else if (address) description = 'Finish signing in in your browser, then return here.'
  const browserStatus = browser?.address === address ? browser?.status : null
  const linkCopy = copy.link?.value === address ? copy.link : null
  // These pages come back to a server on this computer, so another device can't finish them.
  const returnsHere = !!localPage || plan || typedMethod === 'browser_oauth'
  const browserMessage = browserStatus === 'opened' ? 'Opened in your browser.'
    : browserStatus === 'opening' ? 'Opening your browser…'
      : browserStatus === 'blocked' ? 'Couldn’t open the browser. Try again or copy the link.'
        : linkCopy?.ok ? 'Link copied. Paste it into the browser you want to use.'
          : opensItself ? `${name} opens this page itself. You can open it again or copy the link.`
            : returnsHere ? 'Open it here, or copy the link into another browser on this computer.'
              : 'Open it here, or copy the link into any browser.'
  const codeCopied = copy.code?.value === deviceCode && copy.code?.ok

  return (
    <div className="si-backdrop" onMouseDown={(e) => {
      if (e.target === e.currentTarget && ended) close()
    }}>
      <div className={typedMethod ? 'si-modal si-modal--codex' : 'si-modal'} ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby={titleId} aria-describedby={descriptionId}>
        <SignInHeader harnessId={harnessId} title={title} titleId={titleId} description={description}
          descriptionId={descriptionId} accountLabel={accountLabel} where={where} onClose={close} />

        <div className={typedMethod ? 'si-content' : 'si-content--legacy'}>
          {typedMethod && !address && !ended && !stopping && <p className="si-hint" role="status">
            {plan ? 'Preparing the ChatGPT sign-in page…' : typedMethod === 'browser_oauth' ? 'Getting the sign-in link…' : 'Waiting for a device code…'}
          </p>}
          {firstPlanSignIn && settled?.ok && <>
            <p className="si-hint">In this preview, chats stay on this computer. Coding tools and plugins are unavailable.</p>
            <ChatGPTUsageLink />
          </>}
          {address && (
            <section className="si-handoff" aria-label="Browser sign-in">
              <div className="si-destination">
                <Globe className="si-globe" size={20} aria-hidden="true" />
                <div className="si-destination-text">
                  <div className="si-host">{addressLabel(address)}</div>
                  <div className="si-browser-status" role="status">{browserMessage}</div>
                </div>
              </div>
              <div className="si-actions">
                <button type="button" className="si-button si-button--primary" onClick={() => openAddress(address)}>
                  <ArrowSquareOut size={17} aria-hidden="true" /> Open browser
                </button>
                <button type="button" className="si-button" onClick={() => copyValue('link', address)}>
                  {linkCopy?.ok ? <Check size={16} aria-hidden="true" /> : <Copy size={16} aria-hidden="true" />}
                  {linkCopy?.ok ? 'Link copied' : 'Copy link'}
                </button>
              </div>
              {linkCopy?.ok === false && (
                <label className="si-field">
                  Copy this link manually
                  <input className="si-input" readOnly value={address} onFocus={(event) => event.target.select()} />
                </label>
              )}
            </section>
          )}

          {deviceCode && (
            <div className="si-device-code">
              <div className="si-field">One-time code <code>{deviceCode}</code></div>
              <button type="button" className="si-button" onClick={() => copyValue('code', deviceCode)}>
                {codeCopied ? <Check size={16} aria-hidden="true" /> : <Copy size={16} aria-hidden="true" />}
                {codeCopied ? 'Code copied' : 'Copy code'}
              </button>
            </div>
          )}
          {copy.code?.value === deviceCode && copy.code?.ok === false &&
            <p className="si-hint" role="status">Couldn’t copy the code. Select and copy it manually.</p>}

          {needsAnswer && (
            <form className="si-answer" onSubmit={submit}>
              <label className="si-field">
                {pasteRedirectPrompt ? 'Redirect URL (optional if automatic callback finishes)' : 'Authorization code'}
                <input className="si-input" value={answer} onChange={(e) => setAnswer(e.target.value)}
                  placeholder={pasteRedirectPrompt ? 'Paste http://127.0.0.1:1455/auth/callback?...' : 'Paste your code here'}
                  spellCheck={false} autoComplete="off" disabled={stopping} />
              </label>
              <button type="submit" className="si-button" disabled={!answer.trim() || submitting || stopping}>
                {submitting ? 'Submitting…' : pasteRedirectPrompt ? 'Submit URL' : 'Submit code'}
              </button>
            </form>
          )}

          {actionError && <p className="si-hint si-hint--error" role="alert">{actionError}</p>}
          {showWords && !typedMethod && !accountId && (
            <div id={transcriptId} className="si-transcript" ref={transcriptRef} role="region" aria-label="Sign-in details" tabIndex={0}>
              {read.words.map((line, i) => <div key={i}>{line}</div>)}
              {settled && !settled.ok && settled.text && <div>{settled.text}</div>}
            </div>
          )}

        </div>
        <footer className="si-footer">
          {!typedMethod && !accountId && (read.words.length > 0 || (settled && !settled.ok)) && (
            <button type="button" className="si-text-button" aria-expanded={showWords}
              aria-controls={showWords ? transcriptId : undefined} onClick={() => setShowWords(!showWords)}>
              <CaretDown size={14} aria-hidden="true" /> Sign-in details
            </button>
          )}
          <div className="si-footer-actions">
            {ended ? settled?.ok ? (
              <button type="button" className="si-button si-button--primary" onClick={close}>{firstPlanSignIn ? 'Got it' : 'Done'}</button>
            ) : (
              <>
                <button type="button" className="si-button" onClick={close}>Close</button>
                {!unavailable && <button type="button" className="si-button si-button--primary" onClick={onRetry}>
                  {canChooseMethod ? 'Choose sign-in method' : <><ArrowClockwise size={16} aria-hidden="true" /> Try again</>}
                </button>}
              </>
            ) : canStop && (
              <button type="button" className="si-text-button" onClick={stopAttempt} disabled={stopping}>
                {stopping ? 'Stopping…' : 'Cancel sign-in'}
              </button>
            )}
          </div>
        </footer>
      </div>
    </div>
  )
}
