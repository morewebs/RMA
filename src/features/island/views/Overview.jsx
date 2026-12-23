import { ArrowUpRight } from '@phosphor-icons/react'
import { t, tn } from '../../../i18n/index.js'
import { slotColour } from '../colours.js'
import { slotName } from '../model.js'
import { turnDetail } from '../slots.js'
import { isOutside, outsideDetail } from '../outside.js'
import { Counts } from './Changes.jsx'
import Face from './Face.jsx'

const stateWord = (state) => ({
  working: t('Working'),
  waiting: t('Needs you'),
  finished: t('Finished'),
  failed: t('Failed'),
}[state] ?? t('Nothing running'))

function Card({ slot, prefs, bots, turn, changes, onOpen, onChanges }) {
  const app = slotName(slot.id, bots)
  const bot = slot.id.startsWith('bot:')
  const { chat } = slot
  const mine = chat && turn?.chatId === chat.id
  const outside = isOutside(chat)
  const detail = !mine ? null : outside ? outsideDetail(turn.items, slot.state === 'working') : turnDetail(turn.chat, chat.status)
  // A turn long over is told by its last words.
  const ended = slot.state === 'idle' ? detail?.final : null
  const line = (slot.state === 'working' && detail?.line) || ended || stateWord(slot.state)
  return (
    <section className="isl-card" aria-label={app}>
      <div className="isl-card-head">
        <span className="isl-colour" style={{ background: slotColour(slot.id, prefs.slotColours) }} aria-hidden="true" />
        <span className={`isl-name${chat || bot ? ' pv' : ''}`}>{chat ? chat.title : app}</span>
        {chat && (
          <button type="button" className="isl-text-button" onClick={(event) => onOpen(chat.id, event.shiftKey)}>
            {t('Open')}<ArrowUpRight aria-hidden="true" />
          </button>
        )}
      </div>
      {chat && (
        <div className="isl-sub">
          <span className={bot ? 'pv' : undefined}>{app}</span>
          {outside && <> - {t('Outside RMA')}</>}
          {chat.machine && <> - <span className="pv">{chat.machine}</span></>}
        </div>
      )}
      <div className={`isl-step is-${slot.state} pv`}>{line}</div>
      <div className="isl-final">
        {detail?.steps > 0 && <span className="isl-count">{t('Step {step} of {steps}', { step: detail.step, steps: detail.steps })}</span>}
        {changes?.files > 0 && (
          <button type="button" className="isl-changed" onClick={onChanges}
            aria-label={t('Show the changes')} title={t('Show the changes')}>
            {tn('{count} file changed', '{count} files changed', changes.files)}<Counts added={changes.added} removed={changes.removed} />
          </button>
        )}
        {detail?.final && !ended && <span className="isl-said pv">{detail.final}</span>}
      </div>
    </section>
  )
}

function Others({ others, prefs, bots, onPress }) {
  return (
    <div className="isl-others">
      {others.map((other) => {
        const name = slotName(other.id, bots)
        // A Bot's name is the user's own; a coding App's is not.
        const hidden = other.id.startsWith('bot:') && document.documentElement.hasAttribute('data-privacy')
        const label = `${name}, ${stateWord(other.state)}`
        return (
          <button key={other.id} type="button" className="isl-other" onClick={(event) => onPress(other, event.shiftKey)}
            aria-label={label} title={hidden ? undefined : label}>
            <Face slot={other} prefs={prefs} bots={bots} size={24} />
            <span className={`isl-other-name${other.id.startsWith('bot:') ? ' pv' : ''}`}>{name}</span>
          </button>
        )
      })}
    </div>
  )
}

export default function Overview({ slot, others, prefs, bots, turn, changes, onPress, onOpen, onChanges, card }) {
  return (
    <div className="isl-overview">
      {card || (slot && <Card slot={slot} prefs={prefs} bots={bots} turn={turn} changes={changes} onOpen={onOpen} onChanges={onChanges} />)}
      {others.length > 0 && <Others others={others} prefs={prefs} bots={bots} onPress={onPress} />}
    </div>
  )
}

export function Empty({ slots, prefs, bots, text, onPress, onNewChat }) {
  return (
    <div className="isl-empty">
      <span>{text}</span>
      <div className="isl-empty-row">
        <Others others={slots} prefs={prefs} bots={bots} onPress={onPress} />
        <button type="button" className="isl-text-button" onClick={onNewChat}>{t('New chat')}</button>
      </div>
    </div>
  )
}
