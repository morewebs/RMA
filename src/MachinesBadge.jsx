// How many devices joined the account and have not been looked at, on the way
// into Machines. A plain number: it is news, not something that needs you.

import { useContext } from 'react'
import { ConsoleContext } from './state/console.jsx'
import { useNewDevices } from './new-devices.js'
import './update-badge.css'

export default function MachinesBadge() {
  // The sidebar's tiles are also drawn on their own, with no console around.
  const count = useNewDevices(useContext(ConsoleContext) ?? {}).fresh.length
  if (!count) return null
  const label = `${count} new ${count === 1 ? 'device' : 'devices'}`
  return (
    <span className="pg-update-badge" title={label}>
      <span aria-hidden="true">{count > 99 ? '99+' : count}</span>
      <span className="pg-update-badge-label">, {label}</span>
    </span>
  )
}
