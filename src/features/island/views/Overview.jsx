import { ArrowUpRight } from '@phosphor-icons/react'
import { t } from '../../../i18n/index.js'
import { slotColour } from '../colours.js'
import { slotName } from '../model.js'
import { turnDetail } from '../slots.js'
import Face from './Face.jsx'

const stateWord = (state) => ({
  working: t('Working'),
  waiting: t('Needs you'),
  finished: t('Finished'),
  failed: t('Failed'),
}[state] ?? t('Nothing running'))

function Card({ slot, prefs, bots, turn, onOpen }) {
  const app = slotName(slot.id, bots)
  const { chat } = slot
  const detail = chat && turn?.chatId === chat.id ? turnDetail(turn.chat, chat.status) : null
  const line = (slot.state === 'working' && detail?.line) || stateWord(slot.state)
  return (
    <section className="isl-card" aria-label={app}>
      <div className="isl-card-head">
        <span className="isl-colour" style={{ background: slotColour(slot.id, prefs.slotColours) }} aria-hidden="true" />
        <span className={`isl-name${chat ? ' pv' : ''}`}>{chat ? chat.title : app}</span>
        {chat && (
          <button type="button" className="isl-text-button" onClick={(event) => onOpen(chat.id, event.shiftKey)}>
            {t('Open')}<ArrowUpRight aria-hidden="true" />
          </button>
        )}
      </div>
      {chat && <div className="isl-sub">{[app, chat.machine].filter(Boolean).join(' - ')}</div>}
      <div className={`isl-step is-${slot.state} pv`}>{line}</div>
      <div className="isl-final">
        {detail?.steps > 0 && <span className="isl-count">{t('Step {step} of {steps}', { step: detail.step, steps: detail.steps })}</span>}
        {detail?.final && <span className="isl-said pv">{detail.final}</span>}
      </div>
    </section>
  )
}

function Others({ others, prefs, bots, onPress }) {
  return (
    <div className="isl-others">
      {others.map((other) => {
        const name = slotName(other.id, bots)
        return (
          <button key={other.id} type="button" className="isl-other" onClick={(event) => onPress(other, event.shiftKey)}
            aria-label={`${name}, ${stateWord(other.state)}`} title={`${name}, ${stateWord(other.state)}`}>
            <Face slot={other} prefs={prefs} bots={bots} size={24} />
            <span className="isl-other-name">{name}</span>
          </button>
        )
      })}
    </div>
  )
}

export default function Overview({ slot, others, prefs, bots, turn, onPress, onOpen }) {
  return (
    <div className="isl-overview">
      {slot && <Card slot={slot} prefs={prefs} bots={bots} turn={turn} onOpen={onOpen} />}
      {others.length > 0 && <Others others={others} prefs={prefs} bots={bots} onPress={onPress} />}
    </div>
  )
}

export function Empty({ slots, prefs, bots, text, onPress }) {
  return (
    <div className="isl-empty">
      <span>{text}</span>
      <Others others={slots} prefs={prefs} bots={bots} onPress={onPress} />
    </div>
  )
}
