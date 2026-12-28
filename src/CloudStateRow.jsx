// The account's one row: where the sign-in stands, in the daemon's own
// state words, and its door - sign in (open the page or copy its link)
// or sign out (with its confirm). Settings > Account and
// Mobile both open with it; the poll settles everything after.

import { useState } from 'react'
import { UserCircle } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import CloudSignInLink from './CloudSignInLink.jsx'
import { useCloudSignIn } from './use-cloud-sign-in.js'
import { accountSignInEnded, cloudAnswered, signedIn, daemonReason, signOutNote } from './cloud.js'
import { isIOS } from './platform.js'
import './panels.css'
import { errorCopy } from './error-copy.js'

const signedName = (email) =>
  email ? (
    <>
      Signed in as <span className="pv">{email}</span>
    </>
  ) : (
    'Signed in'
  )

// What the row says for each state. CloudMode says the same things on
// its door; this is the quiet, in-list version.
function words(cloud, one, signingIn) {
  const email = cloud?.account?.email
  // Not asked yet: the console starts before the daemon has said anything,
  // and a signed-in person must not read "Not signed in" for that gap.
  if (!cloudAnswered(cloud)) {
    return { name: 'Checking the Cloud sign-in', detail: `Checking the account on this ${one}.` }
  }
  // Still connected, but the server no longer accepts the account sign-in.
  if (accountSignInEnded(cloud) && !signingIn) {
    return {
      name: 'Your account sign-in ended',
      detail: `This ${one} is still connected and your chats still sync. Sign in again to use Teams and change your devices.`,
    }
  }
  switch (signingIn ? 'signing_in' : cloud?.state) {
    case 'signing_in':
      return {
        name: 'Signing in',
        detail:
          one === 'phone'
            ? "The sign-in page is open. Authorize RMA and you'll come straight back here."
            : "moreweb's sign-in page is open in your browser. Come back once it says you're signed in.",
      }
    case 'connecting':
      return { name: signedName(email), detail: 'Connecting to Cloud.' }
    case 'online':
      // What the daemon knows is that its relay link is up, not that every
      // device of the account is answering: a row that said "your devices are
      // reachable" would be promising for the one machine that is asleep.
      return { name: signedName(email), detail: 'Connected to Cloud.' }
    case 'offline':
      return { name: signedName(email), detail: 'Cloud is not reachable right now.' }
    case 'relink':
      return {
        name: 'Sign in ended',
        detail:
          daemonReason(cloud) ?? `Your sign-in on this ${one} ended. Sign in to reach your devices again.`,
      }
    case 'revoked':
      return {
        name: `This ${one} was removed`,
        detail:
          'It was taken out of your Cloud, and the synced chats it kept were deleted here. Sign in to add it again.',
      }
    default:
      return {
        name: 'Not signed in',
        detail: one === 'phone'
          ? 'Sign in to read synced chats and work on your connected computers.'
          : 'Cloud connects your devices - chats sync between them end to end encrypted. Local chats never need an account.',
      }
  }
}

/** `identity` draws it as the head of Settings > Account: with the mark, and as that page's search target. */
export default function CloudStateRow({ one = 'computer', identity = false }) {
  const { signOutCloud } = useConsole()
  const signIn = useCloudSignIn()
  const { cloud, busy } = signIn
  // One started while still connected leaves this row its account and Sign out.
  // One that ended is signed in to again from here, so its steps show here.
  const ended = accountSignInEnded(cloud)
  const signingIn = cloud?.state === 'signing_in' || (ended && signIn.signingIn)
  const [signingOut, setSigningOut] = useState(false)
  const [error, setError] = useState(null)
  const [confirmSignOut, setConfirmSignOut] = useState(false)
  const inCloud = signedIn(cloud)
  const answers = words(cloud, one, signingIn)
  // While the confirm is up or the sign-out is running, the row says what the
  // button is about to do and then what it is doing, instead of continuing to
  // describe a Cloud state that is being left.
  const name = signingOut ? 'Signing out' : confirmSignOut ? 'Sign out?' : answers.name
  const detail = signingOut || confirmSignOut
    ? signOutNote(one, isIOS)
    : (signingIn && signIn.guidance) || answers.detail
  // A failed click answers with the daemon's own sentence, which is often
  // the row's detail already: the alert drops it rather than saying it twice.
  const alert = signIn.alertFor(detail, error)

  // Signing out is a click that can fail (the daemon may be restarting, the
  // request may be refused) and the row must not keep claiming the account
  // state it is trying to leave: the words above switch to "Signing out"
  // while it runs, and a rejection surfaces the way a failed sign-in does.
  const signOut = async () => {
    setConfirmSignOut(false)
    setSigningOut(true)
    setError(null)
    try {
      await signOutCloud()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setSigningOut(false)
    }
  }

  return (
    <>
      <div
        className={identity ? 'pn-row stg-identity' : 'pn-row'}
        data-stg={identity ? 'cloud-account' : undefined}
        data-cloud-confirming={confirmSignOut ? '' : undefined}
        data-cloud-online={cloud?.state === 'online' && !confirmSignOut && !signingOut ? '' : undefined}
      >
        {identity && <UserCircle size={40} weight="light" className="stg-identity-mark" aria-hidden="true" />}
        <div>
          <div className="pn-name">{name}</div>
          <div className="pn-detail">{detail}</div>
        </div>
        {signingIn ? (
          <div className="pn-actions">
            <button type="button" className="pn-btn" onClick={signIn.open} disabled={busy}>
              Open browser
            </button>
            <button type="button" className="pn-btn" onClick={signIn.copy} disabled={busy}>
              {signIn.copied ? 'Link copied' : 'Copy link'}
            </button>
            <button type="button" className="pn-btn" onClick={signIn.cancel}>
              Cancel
            </button>
          </div>
        ) : inCloud ? (
          confirmSignOut ? (
            // The safe answer comes first: the press that opened this row was on
            // the control in the first slot, so leaving "Sign out" there would put
            // a second press, an Enter or a double click on the way out of the
            // account. MachineModal's removal reads the same way.
            <div className="pn-actions">
              <button type="button" className="pn-btn" onClick={() => setConfirmSignOut(false)}>
                Cancel
              </button>
              <button type="button" className="pn-btn pn-btn--danger" onClick={signOut} disabled={busy}>
                Sign out
              </button>
            </div>
          ) : (
            <div className="pn-actions">
              {ended && (
                <button type="button" className="pn-btn" onClick={() => { setError(null); signIn.start() }}
                  data-cloud-sign-in disabled={busy || signingOut || !signIn.ready}>
                  Sign in again
                </button>
              )}
              <button
                type="button"
                className="pn-btn"
                onClick={() => setConfirmSignOut(true)}
                disabled={signingOut}
              >
                Sign out
              </button>
            </div>
          )
        ) : !cloudAnswered(cloud) ? null : (
          <button
            type="button"
            className="pn-btn"
            onClick={() => {
              setError(null)
              signIn.start()
            }}
            data-cloud-sign-in
            disabled={busy || !signIn.ready}
            // A disabled control with no reason reads as a broken app. The daemon
            // is the gate here, and the row's own line says so while it is.
            title={
              signIn.ready
                ? undefined
                : 'The console is not connected to its daemon yet, so sign-in cannot start'
            }
          >
            {signIn.again ? 'Sign in again' : 'Sign in'}
          </button>
        )}
      </div>
      {signingIn && signIn.link && <CloudSignInLink link={signIn.link} inRow />}
      {alert && (
        <p className="pn-error" role="alert">
          {alert}
        </p>
      )}
    </>
  )
}
