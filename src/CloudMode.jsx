// Cloud's door: the main area while the mode switch sits on Cloud and this
// computer isn't signed in. The subject is the hero - the cloud with
// machines checking in around it, in the app's own status palette, drawn
// in once - then the words and one action. Signing in happens in the
// system browser, opened or copied from here; the poll notices when it's done.

import { ArrowSquareOut, Check, Copy, House } from '@phosphor-icons/react'
import CloudSignInLink from './CloudSignInLink.jsx'
import { useCloudSignIn } from './use-cloud-sign-in.js'
import { daemonReason } from './cloud.js'
import { isMobile } from './platform.js'
import './cloudmode.css'

// One machine checking in: a small card with its status dot - green for
// online, hollow for not-yet. The same vocabulary the machine cards use.
function MachineNode({ x, y, online, delay }) {
  return (
    <g className="cm-node" style={{ '--cm-delay': `${delay}ms` }}>
      <rect x={x} y={y} width={26} height={19} rx={5} />
      <circle className={online ? 'cm-ndot on' : 'cm-ndot'} cx={x + 8} cy={y + 9.5} r={2.4} />
      <line x1={x + 14} y1={y + 9.5} x2={x + 21} y2={y + 9.5} />
    </g>
  )
}

// What the screen says for each sign-in state. A phone is Cloud only, so
// its door speaks for the whole app and never offers Local.
function words(cloud) {
  if (isMobile) return phoneWords(cloud)
  switch (cloud?.state) {
    case 'signing_in':
      return {
        title: 'Finish in your browser',
        body: "moreweb's sign-in page is open in your browser. Come back here once it says you're signed in.",
      }
    case 'relink': {
      const reason = daemonReason(cloud)
      if (reason) return { title: 'Sign in again', body: reason }
      return {
        title: 'Sign in again',
        body: 'Your sign-in on this computer ended. Sign in to reach your other devices again.',
      }
    }
    case 'revoked':
      return {
        title: 'This computer was removed',
        body: "It was taken out of your Cloud, and the synced chats it kept for your other devices were deleted here. Its Local chats are untouched. Sign in to add it again.",
      }
    default:
      return {
        title: 'Connect your computers',
        body: 'Run a chat on one of your computers and control it from another device. Chats sync with end-to-end encryption; moreweb never sees or keeps them.',
      }
  }
}

function phoneWords(cloud) {
  switch (cloud?.state) {
    case 'signing_in':
      return {
        title: 'Finish signing in',
        body: "moreweb's sign-in page is open. Authorize RMA there and you'll come straight back here.",
      }
    case 'relink': {
      const reason = daemonReason(cloud)
      if (reason) return { title: 'Sign in again', body: reason }
      return {
        title: 'Sign in again',
        body: 'Your sign-in on this phone ended. Sign in to reach your computers again.',
      }
    }
    case 'revoked':
      return {
        title: 'This phone was removed',
        body: 'It was taken out of your Cloud, and the synced chats it kept were deleted. Sign in to add it again.',
      }
    default:
      return {
        title: 'Your coding agents, in your pocket',
        body: 'Agents run on your computers. Chats sync encrypted. moreweb never sees or keeps them.',
      }
  }
}

export default function CloudMode({ onBackToLocal }) {
  const signIn = useCloudSignIn()
  const { cloud, signingIn, busy } = signIn
  const { title, body: stateBody } = words(cloud)
  const body = signIn.guidance ?? stateBody
  // A failed click answers with the daemon's own sentence, which is often
  // the body already: the alert drops it rather than saying it twice.
  const alert = signIn.alertFor(body)

  return (
    <div className="cloudmode">
      <div className="cm-panel">
        <svg
          className="cm-hero"
          viewBox="0 0 260 170"
          role="img"
          aria-label="A cloud with machines checking in around it"
        >
          {/* the connectors: each machine reaching the cloud */}
          <line className="cm-link" style={{ '--cm-delay': '300ms' }} x1="34" y1="46" x2="86" y2="72" />
          <line className="cm-link" style={{ '--cm-delay': '420ms' }} x1="224" y1="38" x2="176" y2="66" />
          <line className="cm-link" style={{ '--cm-delay': '540ms' }} x1="18" y1="132" x2="82" y2="102" />
          <line className="cm-link" style={{ '--cm-delay': '660ms' }} x1="238" y1="126" x2="180" y2="100" />

          {/* the cloud itself - lucide's own cloud path, drawn in */}
          <path
            className="cm-cloud"
            d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z"
            transform="translate(68 34) scale(5.2)"
          />

          <MachineNode x={8} y={36} online delay={300} />
          <MachineNode x={212} y={28} online delay={420} />
          <MachineNode x={4} y={124} delay={540} />
          <MachineNode x={226} y={118} delay={660} />
        </svg>

        <h1 className="cm-title">{title}</h1>
        <p className="cm-body">{body}</p>
        {alert && (
          <p className="cm-error" role="alert">
            {alert}
          </p>
        )}

        {signIn.link && <CloudSignInLink link={signIn.link} />}

        <div className="cm-actions">
          {signingIn ? (
            <div className="cm-signin">
              <div className="cm-action-row">
                <button type="button" className="cm-back primary" onClick={signIn.open} disabled={busy}>
                  <ArrowSquareOut size={16} aria-hidden="true" />
                  Open browser
                </button>
                <button type="button" className="cm-back secondary" onClick={signIn.copy} disabled={busy}>
                  {signIn.copied ? <Check size={16} aria-hidden="true" /> : <Copy size={16} aria-hidden="true" />}
                  {signIn.copied ? 'Link copied' : 'Copy link'}
                </button>
              </div>
              <button type="button" className="cm-cancel" onClick={signIn.cancel}>
                Cancel
              </button>
            </div>
          ) : (
            <>
              <div className="cm-door">
                <button
                  type="button"
                  className="cm-back primary"
                  onClick={signIn.start}
                  disabled={busy || !signIn.ready}
                >
                  {signIn.again ? 'Sign in again' : 'Sign in'}
                </button>
              </div>
              {onBackToLocal && (
                <button type="button" className="cm-back" onClick={onBackToLocal}>
                  <House size={13} />
                  Back to Local
                </button>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  )
}
