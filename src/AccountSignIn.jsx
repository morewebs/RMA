// Settings > Account while nobody is signed in: what an account is for, and
// the button that starts the sign-in.

import { UserCircle } from '@phosphor-icons/react'
import CloudSignInLink from './CloudSignInLink.jsx'
import { useCloudSignIn } from './use-cloud-sign-in.js'

export default function AccountSignIn() {
  const signIn = useCloudSignIn()
  const text = signIn.guidance ?? 'Sign in to reach your chats from your other devices. Local chats never need an account.'
  const alert = signIn.alertFor(text)
  return (
    <>
      <div className="pn-row stg-identity" data-stg="cloud-account">
        <UserCircle size={40} weight="light" className="stg-identity-mark" aria-hidden="true" />
        <div>
          <div className="pn-name">{signIn.signingIn ? 'Finish signing in' : 'Not signed in'}</div>
          <div className="pn-detail" role="status">{text}</div>
          {alert && <div className="pn-error" role="alert">{alert}</div>}
        </div>
        {signIn.signingIn ? (
          <div className="pn-actions">
            <button type="button" className="pn-btn" onClick={signIn.open} disabled={!signIn.ready} aria-disabled={signIn.busy || undefined}>Open browser</button>
            <button type="button" className="pn-btn" onClick={signIn.copy} disabled={!signIn.ready} aria-disabled={signIn.busy || undefined}>{signIn.copied ? 'Link copied' : 'Copy link'}</button>
            <button type="button" className="pn-btn" onClick={signIn.cancel}>Cancel</button>
          </div>
        ) : (
          <button type="button" className="pn-btn pn-btn--primary" onClick={signIn.start} disabled={!signIn.ready} aria-disabled={signIn.busy || undefined}>
            {signIn.again ? 'Sign in again' : 'Sign in'}
          </button>
        )}
      </div>
      {signIn.link && <CloudSignInLink link={signIn.link} inRow />}
    </>
  )
}
