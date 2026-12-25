// The console's one sound player. Features import from here:
// play('approval'), and docs/sounds.md has the rest. A phone plays no console
// cues: its own notifications carry sound.

import { isMobile } from '../../platform.js'
import { MAX_CUE_BYTES, MAX_CUE_SECONDS } from './cues.js'
import { createSoundEngine } from './engine.js'
import { createSoundFiles } from './files.js'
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

const files = createSoundFiles(win?.indexedDB)
engine.setResolver((name) => (soundStore.read().files[name] ? files.read(name) : null))

// A file chosen here or in another window plays from the next cue on.
let known = soundStore.read().files
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)
soundStore.subscribe(() => {
  const { files: next } = soundStore.read()
  if (same(known, next)) return
  known = next
  engine.reload()
})

/** Plays the person's own file for a cue. Resolves to 'kept', or why it was not. */
export async function chooseCueFile(name, file) {
  if (file.size > MAX_CUE_BYTES) return 'large'
  let bytes
  try {
    bytes = await file.arrayBuffer()
  } catch {
    return 'unreadable'
  }
  // Measuring takes the bytes with it, so it gets a copy.
  const seconds = await engine.measure(bytes.slice(0))
  if (!seconds) return 'unplayable'
  if (seconds > MAX_CUE_SECONDS) return 'long'
  try {
    await files.write(name, bytes)
  } catch {
    return 'unsaved'
  }
  return soundStore.setFile(name, { name: file.name, at: Date.now() }) ? 'kept' : 'unsaved'
}

/** Back to RMA's own sound. False when that could not be saved. */
export function resetCueFile(name) {
  if (!soundStore.setFile(name, null)) return false
  // Nothing plays it any more, so a file left behind is only space.
  files.remove(name).catch(() => {})
  return true
}

export const playCue = engine.play
export const soundsPrimed = engine.primed
export const fadeOutCue = engine.fadeOut
export const toggleSounds = engine.toggle

export function installSoundUnlock() {
  if (soundsAvailable) engine.installUnlock(win)
}
