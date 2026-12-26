// The sound switches Settings > Notifications draws in its Sound column.
// `onKept(saved)` hears whether storage took the change.

import { useSyncExternalStore } from 'react'
import { t } from '../../i18n/index.js'
import Toggle from '../../Toggle.jsx'
import { rows } from './settings.js'
import { soundStore, toggleSounds } from './sounds.js'
import { isCueOn } from './store.js'

const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform)
const [onRow] = rows

export const useSoundPrefs = () => useSyncExternalStore(soundStore.subscribe, soundStore.read, soundStore.read)

/** Every sound at once. */
export function SoundsSwitch({ onKept }) {
  const { on } = useSoundPrefs()
  return (
    <span data-stg="sounds-on">
      <Toggle label={t(onRow.label)} checked={on} onChange={async () => onKept((await toggleSounds()) !== on)} />
    </span>
  )
}

/** One sound. */
export function CueSwitch({ cue, label, onKept }) {
  const prefs = useSoundPrefs()
  const on = isCueOn(prefs, cue, { mac })
  return <Toggle label={label} checked={on} disabled={!prefs.on} onChange={() => onKept(soundStore.setCue(cue, !on))} />
}
