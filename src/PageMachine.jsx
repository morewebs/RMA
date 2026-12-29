// Skills, Plugins, Memory and Automations belong to one machine. With more
// than one in the account, each page's heading names the machine it is about
// and lets the person change it; the page itself then talks to that machine.

import { useContext, useMemo, useState } from 'react'
import MachinePicker from './MachinePicker.jsx'
import { RemoteMachineProvider } from './MobileMachineScope.jsx'
import { PageMachineContext } from './page-machine.js'
import './page-machine.css'

// Each page's own frame, so a machine that is away keeps the heading in place.
const FRAMES = {
  memory: { page: 'bs-page-view', column: 'bs-page', head: 'bs-page-head', title: 'Memory' },
  automations: { page: 'automations', column: 'am-workspace', head: 'am-head', title: 'Automations' },
}

/**
 * `machines` as `machinePickerItems` lists them; `machine` is the chosen id,
 * null for this computer. `scoped` is false in a console that is already
 * connected to the chosen machine: there the heading only names it.
 */
export function PageMachine({ machines, machine, onMachine, scoped = true, children }) {
  const value = useMemo(
    () => (machines.length > 1 ? {
      machines, onMachine, scoped, chosen: machines.find((each) => each.id === machine) ?? machines[0],
    } : null),
    [machines, machine, onMachine, scoped],
  )
  return <PageMachineContext.Provider value={value}>{children}</PageMachineContext.Provider>
}

export function PageMachinePicker({ start = false }) {
  const page = useContext(PageMachineContext)
  if (!page) return null
  return <MachinePicker className={`pm-pick${start ? ' pm-pick--start' : ''}`} picker="page-machine" machines={page.machines} machine={page.chosen.id} onMachine={page.onMachine} />
}

export function MachineAway({ name }) {
  return (
    <div className="pm-away">
      <p><span className="pv">{name}</span> is offline.</p>
      <p>This page opens by itself when it is back.</p>
    </div>
  )
}

function Away({ machine, frame }) {
  const note = <MachineAway name={machine.name} />
  const { page, column, head, title } = FRAMES[frame] ?? {}
  if (!page) return note
  return (
    <div className={page}>
      <div className={column}>
        <header className={head}>
          <div><h1>{title}</h1></div>
          <PageMachinePicker />
        </header>
        {note}
      </div>
    </div>
  )
}

// A machine that drops out while its page is open keeps the page: a form may
// be half filled in. The heading says it is offline.
function OtherMachine({ machine, frame, scoped, withPlugins, children }) {
  const [met, setMet] = useState(machine.online)
  if (machine.online && !met) setMet(true)
  if (!met) return <Away machine={machine} frame={frame} />
  if (!scoped) return children
  return <RemoteMachineProvider targetId={machine.id} withPlugins={withPlugins}>{children}</RemoteMachineProvider>
}

/** What belongs to the machine: everything the page reads and changes. */
export function PageMachineContent({ frame = null, withPlugins = false, children }) {
  const page = useContext(PageMachineContext)
  if (!page?.chosen.id) return children
  return <OtherMachine key={page.chosen.id} machine={page.chosen} scoped={page.scoped} frame={frame} withPlugins={withPlugins}>{children}</OtherMachine>
}
