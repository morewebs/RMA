import { useState } from 'react'
import { UserCircle } from '@phosphor-icons/react'
import AccountSignIn from '../AccountSignIn.jsx'
import CloudLegalSettings from '../CloudLegalSettings.jsx'
import { signedIn, signOutNote } from '../cloud.js'
import { isIOS, isMobile } from '../platform.js'
import { SettingsGroup } from '../settings-controls.jsx'
import { useConsole } from '../state/console.jsx'
import Page from './Page.jsx'
import { useEachVisit, useShell } from './shell.js'

export default function Account() {
  const { web, embedded } = useShell()
  const { cloud, signOutCloud } = useConsole()
  const [confirmSignOut, setConfirmSignOut] = useState(false)
  useEachVisit(() => setConfirmSignOut(false))
  const inCloud = signedIn(cloud)
  return (
    <Page
      id="cloud"
      title="Account"
      lead={`Your moreweb account, and ${web ? "this browser's" : isMobile ? "this phone's" : "this computer's"} place in it.`}
      // The web console has an Account page of its own.
      hidden={embedded}
    >
      <div className="pn-list pn-list--tight">
        {!inCloud && !web ? <AccountSignIn /> : (
          <div className="pn-row stg-identity" data-stg="cloud-account">
            <UserCircle size={40} weight="light" className="stg-identity-mark" aria-hidden="true" />
            <div>
              <div className="pn-name">
                {inCloud ? (
                  cloud.account?.email ? (
                    <>Signed in as <span className="pv">{cloud.account.email}</span></>
                  ) : (
                    'Signed in to your moreweb account'
                  )
                ) : (
                  'Not signed in'
                )}
              </div>
              <div className="pn-detail">
                {inCloud
                  ? confirmSignOut
                    ? signOutNote(web ? 'browser' : isMobile ? 'phone' : 'computer', isIOS)
                    : web
                      ? `This browser is ${cloud.device?.name ?? 'here'}.`
                      : isMobile
                        ? `This phone is ${cloud.device?.name ?? 'here'}.`
                        : `This computer is ${cloud.device?.name ?? 'here'}, ${cloud.device?.kind === 'machine' ? 'a machine your other devices can run chats on' : 'a desktop'}.`
                  : 'Local chats never need an account.'}
              </div>
            </div>
            {inCloud &&
              (confirmSignOut ? (
                <div className="pn-actions">
                  <button type="button" className="pn-btn" onClick={() => setConfirmSignOut(false)}>Cancel</button>
                  <button
                    type="button"
                    className="pn-btn"
                    onClick={async () => {
                      setConfirmSignOut(false)
                      await signOutCloud()
                    }}
                  >
                    Sign out
                  </button>
                </div>
              ) : (
                <button type="button" className="pn-btn" onClick={() => setConfirmSignOut(true)}>
                  Sign out
                </button>
              ))}
          </div>
        )}
      </div>
      <SettingsGroup title="Privacy & terms">
        <CloudLegalSettings />
      </SettingsGroup>
    </Page>
  )
}
