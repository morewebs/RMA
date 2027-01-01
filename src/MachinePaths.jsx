// The two ways a computer joins the account, for every place that explains
// them: Add a machine, and the web console before it has one.
import { ArrowSquareOut, Desktop, Terminal } from '@phosphor-icons/react'
import { webLinkTarget } from './platform.js'
import './machine-paths.css'

const DOWNLOAD = 'https://rma.sh/#download'

export default function MachinePaths({ onSetupLinux }) {
  return (
    <ul className="machine-paths">
      <li>
        <Desktop size={22} aria-hidden="true" />
        <div>
          <h3>A computer you sit at</h3>
          <p>Install RMA there and sign in with this moreweb account. Then open <strong>Machines</strong> and choose <strong>Keep it available</strong>.</p>
          <a href={DOWNLOAD} target={webLinkTarget} rel="noreferrer">Download RMA <ArrowSquareOut size={15} aria-hidden="true" /></a>
        </div>
      </li>
      <li>
        <Terminal size={22} aria-hidden="true" />
        <div>
          <h3>A server</h3>
          <p>Run one command on a Linux, Mac or Windows server to install RMA and link it to this account.</p>
          <button type="button" onClick={onSetupLinux}>Get the command</button>
        </div>
      </li>
    </ul>
  )
}
