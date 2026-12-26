// The two ways a computer joins the account, for every place that explains
// them: Add a machine, and the web console before it has one.
import { ArrowSquareOut, Desktop, Terminal } from '@phosphor-icons/react'
import './machine-paths.css'

const DOWNLOAD = 'https://rma.sh/#download'

export default function MachinePaths({ onSetupLinux }) {
  return (
    <ul className="machine-paths">
      <li>
        <Desktop size={22} aria-hidden="true" />
        <div>
          <h3>Windows or Mac</h3>
          <p>On that computer, install RMA and sign in with this moreweb account. Then choose <strong>Machines → Start hosting</strong>.</p>
          <a href={DOWNLOAD} target="_blank" rel="noreferrer">Download RMA <ArrowSquareOut size={15} aria-hidden="true" /></a>
        </div>
      </li>
      <li>
        <Terminal size={22} aria-hidden="true" />
        <div>
          <h3>Linux</h3>
          <p>Get a one-time command that links a Linux computer or server to this account.</p>
          <button type="button" onClick={onSetupLinux}>Get Linux setup command</button>
        </div>
      </li>
    </ul>
  )
}
