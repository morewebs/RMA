// Plays cues through WebAudio. Cues overlap, the context sleeps when nothing
// has played for a moment, and a user's own file replaces a cue when a
// resolver hands one over. Everything it touches is passed in, so it runs
// under node.

import { MAX_CUE_BYTES, resolveCueName } from './cues.js'
import { isCueOn } from './store.js'
import { renderCue } from './synth.js'

// A running AudioContext keeps an audio thread awake, so it is suspended this
// long after the last cue ends.
export const IDLE_MS = 1500
// A fourth copy of one cue stops the oldest, so a burst cannot pile up.
export const MAX_VOICES_PER_CUE = 3
// A context that takes longer than this to wake was waiting for the person's
// first click or key; a cue played that late would be noise.
export const MAX_WAKE_MS = 1000

const GESTURES = ['pointerdown', 'keydown', 'touchend']

export function createSoundEngine({
  store,
  createContext,
  mac = false,
  now = () => Date.now(),
  setTimer = (fn, ms) => setTimeout(fn, ms),
  clearTimer = (id) => clearTimeout(id),
}) {
  let ctx = null
  let master = null
  let resolver = null
  let buffers = new Map()
  const voices = new Map()
  let idle = null
  let pending = 0
  let sleeping = false
  // Whether this window's audio has ever been let through.
  let primed = false

  const running = () => {
    primed ||= ctx.state === 'running'
    return ctx.state === 'running'
  }

  function context() {
    if (ctx || !createContext) return ctx
    try {
      ctx = createContext()
      master = ctx.createGain()
      master.connect(ctx.destination)
    } catch {
      ctx = null
    }
    return ctx
  }

  const stayAwake = () => {
    if (idle !== null) clearTimer(idle)
    idle = null
  }

  function rest() {
    stayAwake()
    if (pending || [...voices.values()].some((set) => set.size)) return
    idle = setTimer(() => {
      idle = null
      if (ctx?.state !== 'running') return
      sleeping = true
      Promise.resolve(ctx.suspend()).catch(() => {}).finally(() => { sleeping = false })
    }, IDLE_MS)
  }

  async function wake() {
    if (ctx.state === 'running' && !sleeping) return true
    const asked = now()
    try {
      await ctx.resume()
    } catch {
      return false
    }
    return running() && now() - asked <= MAX_WAKE_MS
  }

  // The user's file if it is usable, else RMA's own voice.
  async function load(name) {
    if (resolver) {
      try {
        const bytes = await resolver(name)
        if (bytes?.byteLength > 0 && bytes.byteLength <= MAX_CUE_BYTES) return await ctx.decodeAudioData(bytes)
      } catch {
        // Unreadable, or not a format this webview decodes.
      }
    }
    const samples = renderCue(name, ctx.sampleRate)
    const buffer = ctx.createBuffer(1, samples.length, ctx.sampleRate)
    buffer.copyToChannel(samples, 0)
    return buffer
  }

  function bufferFor(name) {
    if (!buffers.has(name)) buffers.set(name, load(name))
    return buffers.get(name)
  }

  const allowed = (name, preview) => {
    const prefs = store.read()
    return prefs.on && prefs.volume > 0 && (preview || isCueOn(prefs, name, { mac }))
  }

  function start(name, buffer) {
    master.gain.value = store.read().volume
    const source = ctx.createBufferSource()
    const gain = ctx.createGain()
    source.buffer = buffer
    source.connect(gain)
    gain.connect(master)
    const playing = voices.get(name) ?? new Set()
    voices.set(name, playing)
    if (playing.size >= MAX_VOICES_PER_CUE) {
      const oldest = playing.values().next().value
      playing.delete(oldest)
      oldest.source.stop()
    }
    const voice = { source, gain }
    playing.add(voice)
    source.onended = () => {
      playing.delete(voice)
      gain.disconnect()
      rest()
    }
    source.start()
  }

  // Resolves true when a voice started. `preview` is the Settings button: it
  // plays a cue whose own switch is off, never past the master switch.
  async function play(cueName, { preview = false } = {}) {
    const name = resolveCueName(cueName)
    if (!name || !allowed(name, preview) || !context()) return false
    stayAwake()
    pending++
    try {
      if (!(await wake())) return false
      const buffer = await bufferFor(name)
      // Muted while it was loading.
      if (!allowed(name, preview)) return false
      stayAwake()
      start(name, buffer)
      return true
    } catch {
      return false
    } finally {
      pending--
      rest()
    }
  }

  function fadeOut(cueName, seconds) {
    const playing = voices.get(resolveCueName(cueName))
    if (!playing || !ctx) return
    const at = ctx.currentTime
    for (const { source, gain } of playing) {
      gain.gain.cancelScheduledValues(at)
      gain.gain.setValueAtTime(gain.gain.value, at)
      gain.gain.linearRampToValueAtTime(0, at + seconds)
      source.stop(at + seconds)
    }
  }

  // Call from a click or a key press. Nothing is created while sounds are off.
  async function unlock() {
    if (!store.read().on || !context()) return false
    try {
      await ctx.resume()
    } catch {
      return false
    }
    rest()
    return running()
  }

  // Unlocks on the first gesture the browser accepts.
  function installUnlock(target) {
    const remove = () => GESTURES.forEach((type) => target.removeEventListener(type, onGesture, true))
    const onGesture = async () => { if (await unlock()) remove() }
    GESTURES.forEach((type) => target.addEventListener(type, onGesture, true))
    return remove
  }

  // The master switch, for a button or a shortcut. Turning sound back on says
  // so. Resolves to the switch as it now stands.
  async function toggle() {
    const on = !store.read().on
    if (!store.write({ on })) return !on
    if (on) await play('unmuted')
    return on
  }

  // How many seconds a file plays for, or null when this webview cannot play it.
  async function measure(bytes) {
    if (!context()) return null
    try {
      return (await ctx.decodeAudioData(bytes)).duration
    } catch {
      return null
    }
  }

  function reload() {
    buffers = new Map()
  }

  // (name) => ArrayBuffer | null, or a promise of one; null removes it.
  function setResolver(fn) {
    resolver = fn
    reload()
  }

  return { play, fadeOut, unlock, installUnlock, toggle, measure, reload, setResolver, primed: () => primed }
}
