import { useState } from 'react'
import { CaretRight, DeviceMobile } from '@phosphor-icons/react'
import { isMobile } from './platform.js'
import MachineModal from './MachineModal.jsx'
import CloudStateRow from './CloudStateRow.jsx'
import PairingSection from './PairingSection.jsx'
import LoadingIndicator from './LoadingIndicator.jsx'
import { useConsole } from './state/console.jsx'
import { usePrivacyMode } from './privacy.js'
import { isPhone, platformLabel, selfLabel, signedIn } from './cloud.js'
import './devices.css'
import './panels.css'
import './pairing.css'

function NoPhonesYet() {
  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row">
        <div>
          <div className="pn-name">No phones in your Cloud yet.</div>
          <div className="pn-detail">
            {isMobile
              ? 'A Cloud phone lists the chats you sync and can drive your machines.'
              : 'Install RMA on the phone and sign in with the same account. It lists the chats you sync and can drive your machines.'}
          </div>
        </div>
      </div>
    </div>
  )
}

function CheckingPhones() {
  return (
    <div className="mobile-list-state">
      <LoadingIndicator label="Loading Cloud phones" size="small" />
    </div>
  )
}

export default function MobileView() {
  const privacy = usePrivacyMode()
  const { devices, devicesAnswered, thisDevice, cloud, connection } = useConsole()
  const [openId, setOpenId] = useState(null)
  const inCloud = signedIn(cloud)
  const phones = (devices ?? []).filter(isPhone)
  const onlineCount = phones.filter((d) => d.online).length
  const open = phones.find((d) => d.id === openId) ?? null
  const stalled = !devicesAnswered && connection?.state === 'error'

  return (
    <div className="devices mobile-view">
      <div className="mobile-shell">
        <header className="dv-head mobile-head">
          <h1 className="dv-title">Mobile</h1>
          <p className="dv-meta">
            {isMobile
              ? 'Phones signed in to your Cloud account.'
              : 'Pair a phone browser or manage Cloud phones.'}
          </p>
        </header>

        <div className={isMobile ? 'mobile-sections mobile-sections--cloud-only' : 'mobile-sections'}>
          {!isMobile && <PairingSection />}

          <section className="mobile-section mobile-cloud" aria-labelledby="cloud-phones-heading">
            <header className="mobile-section-head">
              <div className="mobile-section-lead">
                <h2 id="cloud-phones-heading">Cloud phones</h2>
              </div>
              {inCloud && devicesAnswered && phones.length > 1 && (
                <span className="mobile-status">
                  <span
                    className={`dv-dot dv-dot--${onlineCount > 0 ? 'online' : 'offline'}`}
                    aria-hidden="true"
                  />
                  {onlineCount} online
                </span>
              )}
            </header>

            {!inCloud ? (
              <div className="pn-list pn-list--tight">
                <CloudStateRow one={isMobile ? 'phone' : 'computer'} />
              </div>
            ) : !devicesAnswered ? (
              stalled ? (
                <p className="mobile-inline-error mobile-inline-error--list" role="alert">
                  RMA could not list your Cloud phones.{' '}
                  {connection?.error ?? 'Try again when the connection is back.'}
                </p>
              ) : (
                <CheckingPhones />
              )
            ) : phones.length === 0 ? (
              <NoPhonesYet />
            ) : (
              <ul className="mobile-cloud-list">
                {phones.map((device) => (
                  <li key={device.id}>
                    <button
                      type="button"
                      className="mobile-device mobile-device--interactive"
                      aria-haspopup="dialog"
                      onClick={() => setOpenId(device.id)}
                      title={privacy ? undefined : device.name}
                    >
                      <DeviceMobile className="mobile-device-glyph" size={17} aria-hidden="true" />
                      <span className="mobile-device-copy">
                        <span className="mobile-device-name">
                          <span className="pv">{device.name}</span>
                          {device.id === thisDevice && (
                            <span className="dv-badge">{selfLabel(device)}</span>
                          )}
                        </span>
                        <span className="mobile-device-detail">
                          {platformLabel(device.platform)}
                          {device.app_version && (
                            <span className="mobile-device-version">{device.app_version}</span>
                          )}
                        </span>
                      </span>
                      <span className="mobile-status">
                        <span
                          className={`dv-dot dv-dot--${device.online ? 'online' : 'offline'}`}
                          aria-hidden="true"
                        />
                        {device.online ? 'Online' : 'Offline'}
                      </span>
                      <CaretRight className="mobile-device-chevron" size={13} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      </div>

      {open && <MachineModal device={open} onClose={() => setOpenId(null)} />}
    </div>
  )
}
