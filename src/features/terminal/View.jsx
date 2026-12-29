// The Terminal page: the shells of the machine its heading names.

import { useContext, useMemo, useSyncExternalStore } from 'react'
import { usePhoneLayout } from '../../phone-layout.js'
import { PageMachineContext } from '../../page-machine.js'
import MachinePicker from '../../MachinePicker.jsx'
import { PageMachinePicker } from '../../PageMachine.jsx'
import { isMobile } from '../../platform.js'
import { useConsole } from '../../state/console.jsx'
import { onWanted, wantedTerminal } from './open-terminal.js'
import TerminalPanel from './TerminalPanel.jsx'

export default function TerminalView({ web = false }) {
  const { api: own, apiFor, devices, thisDevice, scopedMachine, machineId } = useConsole()
  const page = useContext(PageMachineContext)
  const phone = usePhoneLayout()
  // Null is the computer this console is connected to.
  const other = page?.scoped ? page.chosen.id : null
  const api = useMemo(() => (other ? apiFor(other) : own), [other, apiFor, own])
  const mine = scopedMachine ?? machineId ?? thisDevice ?? null
  const id = other ?? mine
  const device = (devices ?? []).find((each) => each.id === id)
  const here = !web && !isMobile && !other
  const machine = { id: here ? null : id, key: id ?? 'here', name: here ? 'this computer' : device?.name ?? page?.chosen.name ?? 'This machine', online: here || (device ? Boolean(device.online) : true) }
  const wanted = useSyncExternalStore(onWanted, wantedTerminal)
  const request = wanted && (wanted.machine ?? mine ?? 'here') === machine.key ? wanted : null
  return (
    <TerminalPanel key={machine.key} api={api} machine={machine} place={machine.key} phone={phone} request={request}
      picker={page && (phone ? <MachinePicker className="pm-pick" picker="terminal-machine" machines={page.machines} machine={id} onMachine={page.onMachine} /> : <PageMachinePicker />)} />
  )
}
