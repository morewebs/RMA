// One device of the user's Cloud: what it is, its Apps, and what changes its
// place in the account.

import { useRef, useState } from 'react'
import { X } from '@phosphor-icons/react'
import DeviceActions from './DeviceActions.jsx'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { isPhone, kindLabel, platformLabel, selfLabel } from './cloud.js'

function seen(device) {
  if (device.online) return 'Online now'
  if (!device.last_seen_at) return 'Offline'
  const when = new Date(device.last_seen_at * 1000)
  return `Offline · last seen ${when.toLocaleString()}`
}

export default function MachineModal({ device, web = false, activeMachineId = null, onPickMachine = null, onClose }) {
  useBack(true, onClose)
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  const { thisDevice } = useConsole()
  const [managingApps, setManagingApps] = useState(false)
  const isMe = device.id === thisDevice
  const isWeb = device.kind === 'web' || device.platform === 'web'
  const isActive = Boolean(activeMachineId && device.id === activeMachineId)
  const canManageApps = !isPhone(device) && !isWeb && (isMe || device.kind === 'machine')

  return (
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
    >
      <div className="dv-modal dv-devmodal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={device.name}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title pv">{device.name}</h2>
          <button className="dv-modal-close" onClick={onClose} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>
        <p className="dv-modal-hint">
          {[platformLabel(device.platform), kindLabel(device), device.app_version]
            .filter(Boolean)
            .join(' · ')}
          {' · '}
          {isMe ? selfLabel(device) : seen(device)}
        </p>
        {device.problem === 'key_changed' && (
          <p className="dv-error">
            This device's key changed since it joined, so nothing connects to it. Remove it and add it again.
          </p>
        )}

        {onPickMachine && device.kind === 'machine' && (
          <div className="dv-label-row">
            <span>Workspace machine</span>
            {isActive ? (
              <span className="dv-modal-hint">Active in this console</span>
            ) : (
              <button
                type="button"
                className="dv-act primary"
                disabled={!device.online}
                onClick={() => {
                  onPickMachine(device.id)
                  onClose()
                }}
              >
                Use this machine
              </button>
            )}
          </div>
        )}

        {canManageApps && (
          <div className="dv-label-row">
            <span>Apps</span>
            <button type="button" className="dv-act" onClick={() => setManagingApps(true)}>Manage apps</button>
          </div>
        )}

        <div className="dv-actions">
          <DeviceActions device={device} onRemoved={onClose} />
        </div>
      </div>
      {managingApps && (
        <HarnessManagerModal
          initialDeviceId={isMe ? null : device.id}
          web={web}
          onClose={() => setManagingApps(false)}
          stacked
        />
      )}
    </div>
  )
}
