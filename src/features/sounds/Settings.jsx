import { useRef, useState, useSyncExternalStore } from 'react'
import { ArrowCounterClockwise, Play, UploadSimple } from '@phosphor-icons/react'
import { t } from '../../i18n/index.js'
import Toggle from '../../Toggle.jsx'
import { SettingsGroup } from '../../settings-controls.jsx'
import { useBuiltInOwned } from '../built-in-host.jsx'
import { CUES } from './cues.js'
import { rows } from './settings.js'
import { chooseCueFile, playCue, resetCueFile, soundStore, soundsAvailable, toggleSounds } from './sounds.js'
import { isCueOn, percentFromVolume, volumeFromPercent } from './store.js'
import './sounds.css'

const [onRow, volumeRow] = rows
const listed = CUES.filter((cue) => cue.listed)
const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform)
// The web console has no island.
const groups = () => [
  { id: 'chats', title: t('Chats') },
  ...(globalThis.__OPENREMOTE_WEB__ ? [] : [{ id: 'island', title: t('Island') }]),
  { id: 'other', title: t('Other') },
]

const REFUSED = {
  large: () => t('That file is over 8 MB. Choose a smaller one.'),
  long: () => t('That sound is over 30 seconds. Choose a shorter one.'),
  unplayable: () => t('RMA can’t play that file. Try a WAV, MP3 or OGG.'),
  unreadable: () => t('That file could not be read.'),
  unsaved: () => t('That sound could not be saved on this device.'),
}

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
  const { cueShown } = useBuiltInOwned()
  // What went wrong, under the row it went wrong in.
  const [problem, setProblem] = useState(null)
  const picker = useRef(null)
  const choosing = useRef(null)
  const percent = percentFromVolume(prefs.volume)
  const audible = soundsAvailable && prefs.on && prefs.volume > 0

  const say = (at, text) => setProblem(text ? { at, text } : null)
  const kept = (at, saved) => say(at, saved ? '' : t('This setting could not be saved.'))
  const preview = async (name) => say(name, (await playCue(name, { preview: true })) ? '' : t('This sound could not play.'))
  const choose = (name) => {
    choosing.current = name
    picker.current.click()
  }
  const chosen = async (event) => {
    const [file] = event.currentTarget.files
    // The same file can be picked again.
    event.currentTarget.value = ''
    const name = choosing.current
    if (!file || !name) return
    const answer = await chooseCueFile(name, file)
    if (answer !== 'kept') say(name, REFUSED[answer]())
    else if (audible) await preview(name)
    else say(name, '')
  }
  const trouble = (at) => problem?.at === at && <div className="pn-detail snd-problem" role="alert">{problem.text}</div>

  return (
    <div className="snd">
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="sounds-on">
          <div>
            <Words row={onRow} />
            {trouble('on')}
          </div>
          <Toggle label={t(onRow.label)} checked={prefs.on} onChange={async () => {
            const was = prefs.on
            kept('on', (await toggleSounds()) !== was)
          }} />
        </div>
        <div className="pn-row" data-stg="sounds-volume">
          <div>
            <Words row={volumeRow} />
            {trouble('volume')}
          </div>
          <div className={prefs.on ? 'snd-volume' : 'snd-volume snd-muted'}>
            <input type="range" min={0} max={100} step={1} value={percent} aria-label={t(volumeRow.label)}
              aria-valuetext={`${percent}%`}
              onChange={(event) => kept('volume', soundStore.write({ volume: volumeFromPercent(event.currentTarget.value) }))}
              // Let go of the slider and hear how loud that is.
              onPointerUp={() => { if (audible) playCue('finished', { preview: true }) }} />
            <output className="snd-percent">{percent}%</output>
          </div>
        </div>
      </div>
      <div data-stg="sounds-cues">
        {groups().map((group) => (
          <SettingsGroup key={group.id} title={group.title}>
            {listed.filter((cue) => cue.group === group.id && cueShown(cue.name)).map((cue) => {
              const name = t(cue.label)
              const own = prefs.files[cue.name]
              const on = isCueOn(prefs, cue.name, { mac })
              return (
                <div className="pn-row snd-cue" key={cue.name}>
                  <div>
                    <div className="pn-name">{name}</div>
                    {own && <div className="pn-detail snd-file pv" title={own.name}>{own.name}</div>}
                    {trouble(cue.name)}
                  </div>
                  <div className="snd-actions">
                    {own && (
                      <button type="button" className="snd-button" title={t('Back to RMA’s sound')}
                        aria-label={t('Back to RMA’s sound: {name}', { name })} onClick={() => kept(cue.name, resetCueFile(cue.name))}>
                        <ArrowCounterClockwise aria-hidden="true" />
                      </button>
                    )}
                    <button type="button" className="snd-button" disabled={!soundsAvailable} title={t('Choose your own sound')}
                      aria-label={t('Choose your own sound: {name}', { name })} onClick={() => choose(cue.name)}>
                      <UploadSimple aria-hidden="true" />
                    </button>
                    <button type="button" className="snd-button" disabled={!audible} title={audible ? t('Play') : t('Sounds are off')}
                      aria-label={t('Play: {name}', { name })} onClick={() => preview(cue.name)}>
                      <Play aria-hidden="true" />
                    </button>
                    <Toggle label={name} checked={on} disabled={!prefs.on}
                      onChange={() => kept(cue.name, soundStore.setCue(cue.name, !on))} />
                  </div>
                </div>
              )
            })}
          </SettingsGroup>
        ))}
      </div>
      <input ref={picker} type="file" accept="audio/*" hidden onChange={chosen} />
    </div>
  )
}

export default { sounds: SoundSettings }
