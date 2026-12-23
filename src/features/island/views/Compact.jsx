import { compactWords } from '../folded.js'
import Face from './Face.jsx'

export default function Compact({ chats, slot, others, prefs, bots, clock, gauge }) {
  const words = compactWords(chats, clock)
  return (
    <div className={`isl-compact${gauge ? ' has-gauge' : ''}${others.length ? ' has-grid' : ''}`}>
      {slot && <Face slot={slot} prefs={prefs} bots={bots} size={18} />}
      <span className="isl-line">{words.label}</span>
      {words.clock && <span className="isl-clock">{words.clock}</span>}
      {others.length > 0 && (
        <span className="isl-grid" aria-hidden="true">
          {others.map((other) => <Face key={other.id} slot={other} prefs={prefs} bots={bots} size={13} />)}
        </span>
      )}
    </div>
  )
}
