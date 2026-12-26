import { Plug } from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import BetaTag from './BetaTag.jsx'
import { quotaTone } from './acp-manager.js'
import { useAppUsage } from './UsageDetails.jsx'

// Every App on the machine at a glance: whether it is ready, what it needs,
// and the least any of its accounts has left.
function tileStatus(row, { installing, updating }) {
  if (updating === row.id || row.updating) return { text: 'Updating…' }
  if (installing === row.id || row.installing) return { text: 'Installing…' }
  if (row.updateAvailable) return { text: 'Update available', tone: 'news' }
  if (row.installed && row.signedOut && !row.usingApiKey) return { text: 'Not signed in', tone: 'needs' }
  return { text: row.installed ? row.defaultSignin ?? row.statusLabel : row.statusLabel }
}

const least = (accounts, app) => {
  const windows = accounts.filter((account) => account.app === app).flatMap((account) => account.windows)
  return windows.length ? Math.min(...windows.map((w) => w.left)) : null
}

export default function AppTiles({ rows, selectedId, custom, installing, updating, apiFor, deviceId, revision, onChoose }) {
  const usage = useAppUsage(apiFor, deviceId, { revision })
  // What is here comes first; the ones still to install follow.
  const ordered = [...rows.filter((row) => row.installed), ...rows.filter((row) => !row.installed)]
  return (
    <nav className="app-tiles" aria-label="Apps on this machine">
      {ordered.map((row) => {
        const status = tileStatus(row, { installing, updating })
        const left = row.installed ? least(usage.accounts, row.id) : null
        return (
          <button key={row.id} type="button" className="app-tile" data-absent={!row.installed || undefined}
            aria-current={row.id === selectedId ? 'true' : undefined} onClick={() => onChoose(row.id)}>
            <span className="app-tile-mark" aria-hidden="true"><HarnessMark harness={row.id} size={20} /></span>
            <span className="app-tile-copy">
              <span className="app-tile-name">{row.name}<BetaTag app={row.id} /></span>
              <span className="app-tile-line">
                <span data-tone={status.tone}>{status.text}</span>
                {left != null && <b data-tone={quotaTone(left)}>{left}% left</b>}
              </span>
            </span>
          </button>
        )
      })}
      {custom && (
        <button type="button" className="app-tile" aria-current={selectedId === '__acp__' ? 'true' : undefined}
          onClick={() => onChoose('__acp__')}>
          <span className="app-tile-mark" aria-hidden="true"><Plug size={20} /></span>
          <span className="app-tile-copy">
            <span className="app-tile-name">Add another App</span>
            <span className="app-tile-line"><span>Over ACP</span></span>
          </span>
        </button>
      )}
    </nav>
  )
}
