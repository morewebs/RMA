import AccountSignIn from '../AccountSignIn.jsx'
import CloudLegalSettings from '../CloudLegalSettings.jsx'
import CloudStateRow from '../CloudStateRow.jsx'
import { cloudAnswered, kindLabel, platformLabel, signedIn } from '../cloud.js'
import { isMobile } from '../platform.js'
import { SettingsGroup } from '../settings-controls.jsx'
import { list, text } from '../shape.js'
import { useConsole } from '../state/console.jsx'
import Page from './Page.jsx'
import { usePageReport, useShell } from './shell.js'

export default function Account({ onOpenTeams = null, onOpenMachines = null }) {
  const { web, embedded, open, visit } = useShell()
  const { cloud, connection, devices, devicesAnswered, thisDevice } = useConsole()
  const one = web ? 'browser' : isMobile ? 'phone' : 'computer'
  const inCloud = signedIn(cloud)
  const registered = list(devices).filter((device) => device?.id)
  // The registry knows the version; Cloud also knows this device before the
  // registry answers, so the identity does not have to wait for both polls.
  const me = registered.find((device) => device.id === thisDevice) ?? cloud?.device
  const version = text(me?.app_version)
  const online = registered.filter((device) => device.online).length
  usePageReport('cloud', { absent: [!me && !inCloud && 'cloud-devices', !onOpenTeams && 'cloud-teams'] })
  return (
    <Page
      id="cloud"
      title="Account"
      lead={`Your moreweb account, and ${web ? "this browser's" : isMobile ? "this phone's" : "this computer's"} place in it.`}
      // The web console has an Account page of its own.
      hidden={embedded}
    >
      <div className="pn-list pn-list--tight">
        {/* A new visit drops a half-made "Sign out?". */}
        {inCloud || web || !cloudAnswered(cloud) ? <CloudStateRow key={visit} one={one} identity /> : <AccountSignIn />}
        {onOpenTeams && (
          <div className="pn-row" data-stg="cloud-teams">
            <div>
              <div className="pn-name">Teams</div>
              <div className="pn-detail">Join a team or manage members and invitations.</div>
            </div>
            <button type="button" className="pn-btn" onClick={onOpenTeams}>Open Teams</button>
          </div>
        )}
        <div className="pn-row">
          <div>
            <div className="pn-name">App sign-ins</div>
            <div className="pn-detail">The accounts your Apps use are kept with each App.</div>
          </div>
          <button type="button" className="pn-btn" onClick={() => open('harnesses')}>Open Apps</button>
        </div>
      </div>
      {(me || inCloud) && (
        <SettingsGroup title="Devices" data-stg="cloud-devices">
          {me && (
            <div className="pn-row">
              <div>
                <div className="pn-name">This {one}</div>
                <div className="pn-detail">
                  <span className="pv">{text(me.name) || 'Unnamed device'}</span>
                  {[platformLabel(me.platform), kindLabel(me), version && `Version ${version}`].filter(Boolean).map((fact) => ` · ${fact}`)}
                </div>
              </div>
            </div>
          )}
          {inCloud && (
            <div className="pn-row">
              <div>
                <div className="pn-name">Your devices</div>
                <div className="pn-detail" role="status">
                  {devicesAnswered
                    ? `${registered.length} registered, ${online} online`
                    : connection.state === 'error' ? 'Could not load devices.' : 'Checking your devices…'}
                </div>
              </div>
              {onOpenMachines && <button type="button" className="pn-btn" onClick={onOpenMachines}>Open Machines</button>}
            </div>
          )}
        </SettingsGroup>
      )}
      <SettingsGroup title="Privacy & terms">
        <CloudLegalSettings />
      </SettingsGroup>
    </Page>
  )
}
