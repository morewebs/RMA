// The drop card: where a file goes, its arrival, and what to do with it.

import { Check, File as FileIcon } from '@phosphor-icons/react'
import { t } from '../../../i18n/index.js'
import { slotName } from '../model.js'
import Face from './Face.jsx'

const KINDS = () => [t('PDF'), t('Images'), t('Code'), t('Docs')]

function Zone({ targets, over, prefs, bots, onPick }) {
  return (
    <div className="isl-drop">
      <button type="button" className="isl-zone" onClick={onPick}>
        <span className="isl-zone-title">{t('Drop files here')}</span>
        <span className="isl-chips">{KINDS().map((kind) => <span key={kind}>{kind}</span>)}</span>
        <span className="isl-hint">{t('Or click to choose one')}</span>
      </button>
      {targets.length > 0 && (
        <div className="isl-into">
          <span className="isl-hint">{t('Or into a chat')}</span>
          {targets.map((slot) => (
            <div key={slot.id} className={`isl-target${over === slot.chat.id ? ' is-over' : ''}`}
              data-drop-chat={slot.chat.id} title={slotName(slot.id, bots)}>
              <Face slot={slot} prefs={prefs} bots={bots} size={13} />
              <span className="pv">{slot.chat.title}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

function Taking({ file, slot, prefs, bots }) {
  const percent = Math.round(file.progress * 100)
  const done = percent >= 100
  return (
    <div className="isl-taking">
      <span className="isl-swallow" aria-hidden="true">
        <FileIcon />
        {slot && <Face slot={slot} prefs={prefs} bots={bots} size={40} />}
      </span>
      <div className="isl-progress">
        <div className="isl-progress-words">
          {done && <Check aria-hidden="true" />}
          <span className="pv">{done ? file.name : t('Adding {name}', { name: file.name })}</span>
          {!done && <span className="isl-percent">{percent}%</span>}
        </div>
        <div className="isl-track" role="progressbar" aria-label={t('Adding the file')} aria-valuemin={0}
          aria-valuemax={100} aria-valuenow={percent}>
          <div style={{ inlineSize: `${percent}%` }} />
        </div>
      </div>
    </div>
  )
}

function Choose({ file, onAsk, onEmail, onCancel }) {
  return (
    <div className="isl-choose">
      <div className="isl-choose-title pv">{t('{name} is ready.', { name: file.name })}</div>
      <div className="isl-sub">{t('What do you want to do with it?')}</div>
      <div className="isl-new-row">
        <button type="button" className="isl-text-button isl-primary" onClick={onAsk}>{t('Ask about it')}</button>
        {onEmail && <button type="button" className="isl-text-button" onClick={onEmail}>{t('Email it')}</button>}
        <button type="button" className="isl-text-button" onClick={onCancel}>{t('Cancel')}</button>
      </div>
    </div>
  )
}

export default function Drop({ drop, targets, slot, prefs, bots, onAsk, onEmail }) {
  const zone = <Zone targets={targets} over={drop.over} prefs={prefs} bots={bots} onPick={drop.pick} />
  // A drag over the island has the zone, whatever else was up.
  if (drop.dragging) return zone
  if (drop.note) return <div className="isl-empty"><p className="isl-error" role="alert">{drop.note}</p></div>
  if (drop.file?.phase === 'taking') return <Taking file={drop.file} slot={slot} prefs={prefs} bots={bots} />
  if (drop.file) {
    return <Choose file={drop.file} onAsk={() => onAsk(drop.file)} onEmail={onEmail && (() => onEmail(drop.file))}
      onCancel={drop.cancel} />
  }
  return zone
}
