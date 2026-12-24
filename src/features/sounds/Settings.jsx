import { useState, useSyncExternalStore } from 'react'
import { Play } from '@phosphor-icons/react'
import { errorCopy } from '../../error-copy.js'
import { t } from '../../i18n/index.js'
import Toggle from '../../Toggle.jsx'
import { SettingsFold } from '../../settings-controls.jsx'
import { CUES, CUE_EXTENSIONS } from './cues.js'
import { soundFolder } from './folder.js'
import { rows } from './settings.js'
import { playCue, reloadCues, soundStore, soundsAvailable, toggleSounds } from './sounds.js'
import { isCueOn, percentFromVolume, volumeFromPercent } from './store.js'
import './sounds.css'

const [onRow, volumeRow, cuesRow, ownRow] = rows
const listed = CUES.filter((cue) => cue.listed)
const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform)

function Words({ row }) {
  return (
    <div>
      <div className="pn-name">{t(row.label)}</div>
      <div className="pn-detail">{t(row.detail)}</div>
    </div>
  )
}

function SoundSettings() {
  const prefs = useSyncExternalStore(soundStore.subscribe, soundStore.read, soundStore.read)
  const [notice, setNotice] = useState('')
  const percent = percentFromVolume(prefs.volume)
  const audible = soundsAvailable && prefs.on && prefs.volume > 0

  const kept = (saved) => setNotice(saved ? '' : t('This setting could not be saved.'))
  const preview = async (name) => {
    const played = await playCue(name, { preview: true })
    setNotice(played ? '' : t('This cue could not play.'))
  }
  const openFolder = () => soundFolder.open().catch((error) => setNotice(errorCopy(error)))

  return (
    <div className="snd">
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="sounds-on">
          <Words row={onRow} />
          <Toggle label={t(onRow.label)} checked={prefs.on} onChange={async () => {
            const was = prefs.on
            kept((await toggleSounds()) !== was)
          }} />
        </div>
        <div className="pn-row" data-stg="sounds-volume">
          <Words row={volumeRow} />
          <div className={prefs.on ? 'snd-volume' : 'snd-volume snd-muted'}>
            <input type="range" min={0} max={100} step={1} value={percent} aria-label={t(volumeRow.label)}
              aria-valuetext={`${percent}%`}
              onChange={(event) => kept(soundStore.write({ volume: volumeFromPercent(event.currentTarget.value) }))} />
            <output className="snd-percent">{percent}%</output>
          </div>
        </div>
        <SettingsFold title={t(cuesRow.label)} data-stg="sounds-cues"
          detail={t('{on} of {total} on.', { on: listed.filter((cue) => isCueOn(prefs, cue.name, { mac })).length, total: listed.length })}>
          {listed.map((cue) => (
            <div className="pn-row snd-cue" key={cue.name}>
              <div className="pn-name">{t(cue.label)}</div>
              <div className="snd-actions">
                <button type="button" className="snd-play" disabled={!audible}
                  aria-label={t('Play: {name}', { name: t(cue.label) })} onClick={() => preview(cue.name)}>
                  <Play aria-hidden="true" />
                </button>
                <Toggle label={t(cue.label)} checked={isCueOn(prefs, cue.name, { mac })}
                  onChange={() => kept(soundStore.setCue(cue.name, !isCueOn(prefs, cue.name, { mac })))} />
              </div>
            </div>
          ))}
        </SettingsFold>
        <div className="pn-row" data-stg="sounds-own">
          <Words row={ownRow} />
          {soundFolder.available ? (
            <div className="snd-actions">
              <button type="button" className="pn-btn" onClick={openFolder}>{t('Open sounds folder')}</button>
              <button type="button" className="pn-btn" onClick={reloadCues}>{t('Reload sounds')}</button>
            </div>
          ) : (
            <span className="pn-detail">{t('Not available yet')}</span>
          )}
        </div>
      </div>
      {soundFolder.available && (
        <p className="pn-detail">
          {t('Name a file after a cue ({names}), with one of these endings: {endings}.', {
            names: listed.map((cue) => cue.name).join(', '),
            endings: CUE_EXTENSIONS.join(', '),
          })}
        </p>
      )}
      <div className="pn-detail snd-status" role="status">{notice}</div>
    </div>
  )
}

export default { sounds: SoundSettings }
