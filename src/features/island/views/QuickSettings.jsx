// The gear's card: the few settings worth changing without leaving the island.

import { useEffect, useState, useSyncExternalStore } from 'react'
import { ArrowUpRight } from '@phosphor-icons/react'
import { t } from '../../../i18n/index.js'
import Toggle from '../../../Toggle.jsx'
import { percentFromVolume, volumeFromPercent } from '../../sounds/store.js'
import { soundStore, soundsAvailable } from '../../sounds/sounds.js'
import { FOLD_CHOICES, quickModel } from '../quick.js'

export default function QuickSettings({ autoFoldSeconds, connected, readCloud, onAutoFold, onOpenSettings }) {
  const sound = useSyncExternalStore(soundStore.subscribe, soundStore.read)
  const [cloud, setCloud] = useState(null)
  useEffect(() => {
    let gone = false
    readCloud().then((state) => { if (!gone) setCloud(state) }, () => {})
    return () => { gone = true }
  }, [readCloud])
  const model = quickModel({ autoFoldSeconds, sound, connected, cloud })
  return (
    <div className="isl-quick">
      {soundsAvailable && (
        <div className="isl-quick-row">
          <span className="isl-quick-name">{t('Sound')}</span>
          <Toggle label={t('Sound')} checked={sound.on} onChange={() => soundStore.write({ on: !sound.on })} />
          <input type="range" min={0} max={100} step={1} className={`isl-range${model.dim ? ' is-dim' : ''}`}
            aria-label={t('Volume')} value={percentFromVolume(sound.volume)}
            onChange={(event) => soundStore.write({ volume: volumeFromPercent(event.currentTarget.value) })} />
        </div>
      )}
      <div className="isl-quick-row">
        <span className="isl-quick-name">{t('Auto-fold')} - {t('{seconds} s', { seconds: autoFoldSeconds })}</span>
        <div className="isl-seg" role="radiogroup" aria-label={t('Auto-fold after')}>
          {FOLD_CHOICES.map((seconds) => (
            <button key={seconds} type="button" role="radio" aria-checked={model.selected === seconds}
              onClick={() => onAutoFold(seconds)}>
              {t('{seconds} s', { seconds })}
            </button>
          ))}
        </div>
      </div>
      <div className="isl-quick-row">
        {model.badges.map((badge) => (
          <span key={badge.id} className="isl-status">
            <span className={`isl-status-dot is-${badge.tone}`} aria-hidden="true" />{badge.label}
          </span>
        ))}
        <button type="button" className="isl-text-button isl-end" onClick={onOpenSettings}>
          {t('Open Settings')}<ArrowUpRight aria-hidden="true" />
        </button>
      </div>
    </div>
  )
}
