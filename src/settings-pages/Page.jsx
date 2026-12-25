import { useShell } from './shell.js'

/** One Settings page: its title and lead, then the Machine picker if a Machine keeps its settings. */
export default function Page({ id, title, lead = null, machine = false, hidden = false, children }) {
  const { off, machineControl } = useShell()
  return (
    <section
      className="stg-section"
      id={`stg-${id}`}
      aria-labelledby={`stg-title-${id}`}
      data-stg={id}
      hidden={hidden || off(id)}
    >
      <header className="stg-head">
        <h2 className="stg-title" id={`stg-title-${id}`}>{title}</h2>
        {lead && <p className="stg-lead">{lead}</p>}
      </header>
      {machine && machineControl}
      {children}
    </section>
  )
}

/** The line under a page's rows for a setting that was not kept. */
export function PageNote({ children }) {
  return children ? <p className="pn-error" role="status">{children}</p> : null
}
