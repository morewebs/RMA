// The console's one sound player. Features import from here:
// play('approval'), and docs/sounds.md has the rest. A phone plays no console
// cues: its own notifications carry sound.

import { isMobile } from '../../platform.js'
import { createSoundEngine } from './engine.js'
import { soundFolder } from './folder.js'
import { createSoundStore } from './store.js'

const win = typeof window === 'undefined' ? null : window

const storage = (() => {
  try {
    return win?.localStorage ?? null
  } catch {
    return null
  }
})()

const Context = isMobile ? null : (win?.AudioContext ?? win?.webkitAudioContext ?? null)

export const soundsAvailable = Boolean(Context)
export const soundStore = createSoundStore({ storage, events: win })

const engine = createSoundEngine({
  store: soundStore,
  createContext: Context ? () => new Context() : null,
  mac: /Mac/i.test(win?.navigator?.platform ?? ''),
})

if (soundFolder.available) {
  engine.setResolver(soundFolder.read)
  soundFolder.listen(engine.reload).catch(() => {})
}

export const playCue = engine.play
export const soundsPrimed = engine.primed
export const fadeOutCue = engine.fadeOut
export const toggleSounds = engine.toggle
export const setCueResolver = engine.setResolver
export const reloadCues = engine.reload

export function installSoundUnlock() {
  if (soundsAvailable) engine.installUnlock(win)
}
