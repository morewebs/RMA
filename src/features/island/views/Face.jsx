import BotFace from '../../../BotFace.jsx'
import { slotColour } from '../colours.js'

/** A slot's face in its island colour, with a dot for what its chat is doing. */
export default function Face({ slot, prefs, bots, size, life = '' }) {
  const key = slot.id.slice(slot.id.indexOf(':') + 1)
  const avatar = slot.id.startsWith('bot:') ? bots.find((bot) => bot.id === key)?.avatar : undefined
  return (
    <span className={`isl-slotface is-${slot.state}`} style={{ '--face': `${size}px` }}>
      <BotFace botId={key} avatar={avatar} tint={slotColour(slot.id, prefs.slotColours, avatar)}
        className={`isl-face ${life}`} />
      {['waiting', 'finished', 'failed'].includes(slot.state) && <span className="isl-badge" aria-hidden="true" />}
    </span>
  )
}
