import { useEffect, useId, useRef, useState } from 'react'
import { ArrowLeft } from '@phosphor-icons/react'
import { siApple, siGithub } from 'simple-icons'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { SplashMark } from './Splash.jsx'
import './web/web-signin.css'
import './mobile-cloud-sign-in.css'

function GoogleMark() {
  return (
    <svg viewBox="0 0 48 48" width="18" height="18" aria-hidden="true">
      <path fill="#4285F4" d="M43.6 24.5c0-1.4-.1-2.8-.4-4.1H24v7.8h11a9.4 9.4 0 0 1-4.1 6.2v5h6.6c3.8-3.5 6.1-8.6 6.1-14.9Z" />
      <path fill="#34A853" d="M24 44c5.5 0 10.1-1.8 13.5-4.9l-6.6-5a12.3 12.3 0 0 1-18.2-6.5H6v5.2A20.4 20.4 0 0 0 24 44Z" />
      <path fill="#FBBC05" d="M12.7 27.6a12 12 0 0 1 0-7.2v-5.2H6a20 20 0 0 0 0 17.6l6.7-5.2Z" />
      <path fill="#EA4335" d="M24 11.9c3 0 5.6 1 7.7 3l5.8-5.8A19.5 19.5 0 0 0 24 4 20.4 20.4 0 0 0 6 15.2l6.7 5.2A12 12 0 0 1 24 11.9Z" />
    </svg>
  )
}

function ProviderMark({ icon }) {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
      <path fill="currentColor" d={icon.path} />
    </svg>
  )
}

export default function MobileCloudSignIn({ requestCode, verifyCode, openProvider, onFinish }) {
  const panelRef = useRef(null)
  const input = useRef(null)
  const active = useRef(false)
  const titleId = useId()
  const fieldId = useId()
  const messageId = useId()
  const [email, setEmail] = useState('')
  const [code, setCode] = useState('')
  const [challenge, setChallenge] = useState(null)
  const [retryAt, setRetryAt] = useState(0)
  const [now, setNow] = useState(0)
  const [busy, setBusy] = useState(null)
  const [error, setError] = useState(null)
  const close = () => { if (!active.current) onFinish() }
  useDialog(panelRef, close)

  useEffect(() => {
    if (!retryAt) return
    const tick = setInterval(() => {
      const current = Date.now()
      setNow(current)
      if (current >= retryAt) clearInterval(tick)
    }, 1000)
    return () => clearInterval(tick)
  }, [retryAt])

  const enterCode = Boolean(challenge)
  const remaining = Math.max(0, Math.ceil((retryAt - now) / 1000))
  const run = async (action, work) => {
    if (active.current) return
    active.current = true
    setBusy(action)
    setError(null)
    try {
      await work()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      active.current = false
      setBusy(null)
    }
  }

  const send = () => run('send', async () => {
    const next = await requestCode(email.trim())
    const current = Date.now()
    setRetryAt(current + (Number(next.retry_after) || 60) * 1000)
    setNow(current)
    setCode('')
    setChallenge(next.id)
  })

  const submit = (event) => {
    event.preventDefault()
    if (!enterCode) return send()
    if (!/^\d{6}$/.test(code)) return
    return run('verify', async () => {
      await verifyCode(challenge, code)
      onFinish({ completed: true, opened: true })
    })
  }

  const open = (provider) => run('provider', async () => onFinish(await openProvider(provider)))

  return (
    <main ref={panelRef} tabIndex={-1} className="web-signin mobile-cloud-signin" aria-labelledby={titleId}>
      <nav className="mobile-cloud-signin-nav" aria-label="Sign-in navigation">
        <button type="button" className="mobile-cloud-signin-link" disabled={Boolean(busy)} onClick={close}>
          <ArrowLeft size={18} aria-hidden="true" /> Back
        </button>
      </nav>
      <div className="web-signin-content">
        <div className="mobile-cloud-signin-content web-signin-panel">
          <header>
            <div className="web-signin-brand">
              <SplashMark className="web-signin-mark" />
              <span>RMA</span>
            </div>
            <h1 id={titleId}>Sign in to RMA</h1>
            <p>Connect to your computers with your moreweb account.</p>
          </header>
          <form onSubmit={submit}>
            <label htmlFor={fieldId}>{enterCode ? 'Email code' : 'Email address'}</label>
            <input ref={input} id={fieldId} name={enterCode ? 'code' : 'email'}
              type={enterCode ? 'text' : 'email'} autoComplete={enterCode ? 'one-time-code' : 'email'}
              inputMode={enterCode ? 'numeric' : 'email'} autoCapitalize="none" spellCheck={false}
              maxLength={enterCode ? 6 : 254} required readOnly={Boolean(busy)}
              placeholder={enterCode ? '6-digit code' : 'you@example.com'}
              value={enterCode ? code : email} aria-describedby={messageId}
              onChange={(event) => enterCode ? setCode(event.target.value.replace(/\D/g, '')) : setEmail(event.target.value)} />
            <button type="submit" className="web-signin-primary" disabled={Boolean(busy) || (enterCode && code.length !== 6)}>
              {busy === 'send' ? 'Sending code…' : busy === 'verify' ? 'Signing in…' : enterCode ? 'Sign in' : 'Send email code'}
            </button>
            <p id={messageId} className="mobile-cloud-signin-message" data-error={Boolean(error)} aria-live="polite">
              {error || (enterCode ? 'If this address is verified, a six-digit code is on its way. Check spam too.' : 'Use the verified email on your moreweb account.')}
            </p>
          </form>
          {enterCode ? (
            <div className="mobile-cloud-signin-actions">
              <button type="button" className="mobile-cloud-signin-link" disabled={Boolean(busy)} onClick={() => {
                setChallenge(null)
                setCode('')
                setError(null)
                input.current?.focus()
              }}>Change email</button>
              <button type="button" className="mobile-cloud-signin-link" disabled={Boolean(busy) || remaining > 0} onClick={send}>
                {remaining ? 'Resend in ' + remaining + 's' : 'Resend code'}
              </button>
            </div>
          ) : <div className="mobile-cloud-signin-actions is-divider">or continue with</div>}
          <div className="mobile-cloud-signin-providers">
            <button type="button" className="web-signin-secondary mobile-cloud-signin-apple" disabled={Boolean(busy)} onClick={() => open('apple')}>
              <ProviderMark icon={siApple} /> Sign in with Apple
            </button>
            <button type="button" className="web-signin-secondary" disabled={Boolean(busy)} onClick={() => open('google')}>
              <GoogleMark /> Google
            </button>
            <button type="button" className="web-signin-secondary" disabled={Boolean(busy)} onClick={() => open('github')}>
              <ProviderMark icon={siGithub} /> GitHub
            </button>
          </div>
          <button type="button" className="mobile-cloud-signin-link mobile-cloud-signin-more" disabled={Boolean(busy)} onClick={() => open()}>
            More sign-in options
          </button>
        </div>
      </div>
    </main>
  )
}
