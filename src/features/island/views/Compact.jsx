import { t, tn } from '../../../i18n/index.js'
import Face from './Face.jsx'

function label({ connected, waiting, working }) {
  if (connected === null) return ''
  if (!connected) return t('Connecting')
  if (waiting) return tn('{count} needs you', '{count} need you', waiting)
  if (working) return tn('{count} working', '{count} working', working)
  return t('Idle')
}

export default function Compact({ chats, slot, others, prefs, bots, clock }) {
  return (
    <div className="isl-compact">
      {slot && <Face slot={slot} prefs={prefs} bots={bots} size={18} />}
      <span className="isl-line">{label(chats)}</span>
      {clock && <span className="isl-clock">{clock}</span>}
      {others.length > 0 && (
        <span className="isl-grid" aria-hidden="true">
          {others.map((other) => <Face key={other.id} slot={other} prefs={prefs} bots={bots} size={13} />)}
        </span>
      )}
    </div>
  )
}
