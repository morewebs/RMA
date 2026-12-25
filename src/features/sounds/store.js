// The sound preferences: the master switch, the volume, the per-cue switches
// and the names of the person's own files (the files are in files.js), under their own localStorage key so every window of the console
// reads the same ones at the moment it plays.

import { cueByName, resolveCueName } from './cues.js'

export const SOUNDS_KEY = 'openremote-sounds'
export const DEFAULT_VOLUME = 0.12
export const MAX_VOLUME = 0.2

export const clampVolume = (value) =>
  Number.isFinite(value) ? Math.min(MAX_VOLUME, Math.max(0, value)) : DEFAULT_VOLUME
export const percentFromVolume = (volume) => Math.round((clampVolume(volume) / MAX_VOLUME) * 100)
export const volumeFromPercent = (percent) => clampVolume(Math.round(Number(percent) * MAX_VOLUME * 10) / 1000)

// Whether a cue's own switch is on. The master switch is separate.
export function isCueOn(prefs, name, { mac = false } = {}) {
  if (Object.hasOwn(prefs.cues, name)) return prefs.cues[name]
  return cueByName(name)?.macDefault ? mac : true
}

function parse(raw) {
  let stored = null
  try {
    stored = JSON.parse(raw ?? 'null')
  } catch {
    stored = null
  }
  const cues = {}
  for (const [name, on] of Object.entries(stored?.cues ?? {})) {
    if (typeof on === 'boolean' && cueByName(name)) cues[name] = on
  }
  const files = {}
  for (const [name, file] of Object.entries(stored?.files ?? {})) {
    if (cueByName(name) && typeof file?.name === 'string') files[name] = Object.freeze({ name: file.name, at: Number(file.at) || 0 })
  }
  return Object.freeze({
    on: stored?.on !== false,
    volume: clampVolume(stored?.volume ?? DEFAULT_VOLUME),
    cues: Object.freeze(cues),
    files: Object.freeze(files),
  })
}

export function createSoundStore({ storage, events = null }) {
  const listeners = new Set()
  let seen
  let value = null

  // The same object until the stored text changes, as React's external store
  // hook needs.
  function read() {
    let raw = null
    try {
      raw = storage?.getItem(SOUNDS_KEY) ?? null
    } catch {
      raw = null
    }
    if (!value || raw !== seen) {
      seen = raw
      value = parse(raw)
    }
    return value
  }

  const tell = () => { for (const listener of [...listeners]) listener() }

  // False when storage refused, so a switch never shows what was not kept.
  function write(partial) {
    try {
      if (!storage) return false
      storage.setItem(SOUNDS_KEY, JSON.stringify({ ...read(), ...partial }))
    } catch {
      return false
    }
    tell()
    return true
  }

  function setCue(name, on) {
    const cue = resolveCueName(name)
    return cue ? write({ cues: { ...read().cues, [cue]: on === true } }) : false
  }

  /** `file` is `{ name, at }`: `at` tells two choices of one name apart. Null goes back to RMA's own sound. */
  function setFile(name, file) {
    const { [name]: _was, ...files } = read().files
    return write({ files: file ? { ...files, [name]: file } : files })
  }

  // Changes made here, and by another window.
  events?.addEventListener('storage', (event) => { if (event.key === SOUNDS_KEY || event.key === null) tell() })

  function subscribe(listener) {
    listeners.add(listener)
    return () => listeners.delete(listener)
  }

  return { read, write, setCue, setFile, subscribe }
}
