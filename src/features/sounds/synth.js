// RMA's cue voices, computed into samples: no recording ships. A note is a
// sine with a quieter partial above it (two and a half times the pitch, the
// fifth of the five arcs), a fast attack and a falling tail. Some add noise
// for a click. Pure, so a cue can also be written out as a WAV file.

const PARTIAL = 2.5
const ATTACK = 0.004
const RELEASE = 0.006
const PEAK = 0.9

// at and dur in seconds, freq in hertz; `to` glides the pitch.
const note = (freq, at, dur, extra) => ({ freq, at, dur, gain: 1, partial: 0.18, noise: 0, ...extra })
const click = (freq, extra) => note(freq, 0, 0.036, { noise: 0.25, ...extra })
const run = (freqs, step, dur, extra) => freqs.map((freq, i) => note(freq, i * step, dur, extra))

export const RECIPES = Object.freeze({
  approval: run([587.33, 783.99], 0.12, 0.2),
  question: run([523.25, 659.25], 0.12, 0.2),
  finished: run([523.25, 659.25, 783.99], 0.085, 0.2),
  failed: run([415.3, 389.38], 0.13, 0.2),
  limited: run([196, 196], 0.15, 0.11, { partial: 0.3 }),
  started: [note(880, 0, 0.07)],
  answered: [click(1320)],
  dismissed: [click(660)],
  unmuted: [note(1174.66, 0, 0.09)],
  message: run([698.46, 932.33], 0.07, 0.14, { partial: 0.1 }),

  phase: run([659.25, 880], 0.16, 0.42, { partial: 0.1 }),

  peek: [note(440, 0, 0.14, { to: 660, partial: 0.08 })],
  open: [note(330, 0, 0.16, { to: 495, gain: 0.8 })],
  close: [note(495, 0, 0.16, { to: 330, gain: 0.8 })],
  blip: [note(987.77, 0, 0.05)],
  tick: [click(1760, { noise: 0.1 })],
  chime: run([783.99, 987.77, 1174.66], 0.06, 0.26, { partial: 0.28 }),
  send: [note(520, 0, 0.2, { to: 1400, partial: 0.05, noise: 0.08 })],
  pop: [note(240, 0, 0.08, { to: 720, partial: 0.05 })],

  'companion-hover': [note(740, 0, 0.09, { to: 830, gain: 0.5 })],
  'companion-love': run([659.25, 830.61, 987.77, 1318.51], 0.06, 0.18, { gain: 0.7 }),
  'companion-poke': [note(300, 0, 0.11, { to: 150, noise: 0.18, partial: 0.3 })],
  'companion-annoyed': [note(233.08, 0, 0.14, { partial: 0.6 }), note(220, 0.13, 0.2, { partial: 0.6 })],
  'companion-dizzy': [0, 1, 2, 3, 4].map((i) => note(700 - i * 70, i * 0.2, 0.3, { to: 560 - i * 70, gain: 1 - i * 0.14 })),
  'companion-wave': run([587.33, 880, 739.99], 0.09, 0.14),
  // The launch card's five beats: grow, land, wave, content, badge.
  'companion-greeting': [
    note(261.63, 0.2, 0.55, { to: 392, gain: 0.7 }),
    note(523.25, 0.85, 0.5),
    note(659.25, 1.3, 0.55),
    note(783.99, 2.4, 0.6),
    note(880, 2.72, 0.5),
    note(1046.5, 3.15, 0.9, { partial: 0.25 }),
  ],

  'capture-start': [click(1568, { noise: 0.1 })],
  'capture-ready': [note(392, 0, 0.13, { to: 196, partial: 0.35 })],
  'capture-pasted': [note(587.33, 0, 0.18, { to: 1174.66, partial: 0.05 })],
  'capture-copied': [note(360, 0, 0.07, { to: 900, partial: 0.1 })],
  'capture-shutter': [
    note(2200, 0, 0.03, { noise: 0.9, gain: 0.8 }),
    note(1400, 0.07, 0.05, { noise: 0.9 }),
  ],
  'context-attached': run([880, 1318.51], 0.05, 0.12),

  'assistant-heard': run([698.46, 1046.5], 0.08, 0.13),
  'voice-dictate-start': [note(830.61, 0, 0.1, { to: 932.33 })],
})

export const cueSeconds = (name) => Math.max(...RECIPES[name].map((n) => n.at + n.dur))

// Mono samples in -0.9..0.9 at `rate`, or null for a name with no voice.
export function renderCue(name, rate = 48000) {
  if (!Object.hasOwn(RECIPES, name)) return null
  const out = new Float32Array(Math.ceil(cueSeconds(name) * rate))
  let loudest = 0
  // A fixed seed, so a cue is the same every time.
  let seed = 0x2545f491
  const noise = () => {
    seed ^= seed << 13
    seed ^= seed >>> 17
    seed ^= seed << 5
    return (seed >>> 0) / 0x80000000 - 1
  }
  for (const { freq, to = freq, at, dur, gain, partial, noise: hiss } of RECIPES[name]) {
    const start = Math.round(at * rate)
    const length = Math.min(Math.floor(dur * rate), out.length - start)
    let phase = 0
    for (let i = 0; i < length; i++) {
      const s = i / rate
      phase += (2 * Math.PI * (freq + (to - freq) * (i / length))) / rate
      const envelope = Math.min(1, s / ATTACK) * Math.min(1, (length - 1 - i) / (RELEASE * rate)) * Math.exp((-3.5 * s) / dur)
      const tone = Math.sin(phase) + partial * Math.sin(PARTIAL * phase) + (hiss ? hiss * noise() : 0)
      out[start + i] += gain * envelope * tone
    }
  }
  for (const v of out) loudest = Math.max(loudest, Math.abs(v))
  // Every cue reaches the same peak, scaled by its loudest note's gain.
  const level = (PEAK * Math.max(...RECIPES[name].map((n) => n.gain))) / (loudest || 1)
  for (let i = 0; i < out.length; i++) out[i] *= level
  return out
}

// The same cue as a 16-bit mono WAV, for a player that needs a file.
export function cueWav(name, rate = 48000) {
  const samples = renderCue(name, rate)
  if (!samples) return null
  const bytes = new Uint8Array(44 + samples.length * 2)
  const view = new DataView(bytes.buffer)
  const tag = (at, text) => [...text].forEach((c, i) => view.setUint8(at + i, c.charCodeAt(0)))
  tag(0, 'RIFF')
  view.setUint32(4, bytes.length - 8, true)
  tag(8, 'WAVE')
  tag(12, 'fmt ')
  view.setUint32(16, 16, true)
  view.setUint16(20, 1, true)
  view.setUint16(22, 1, true)
  view.setUint32(24, rate, true)
  view.setUint32(28, rate * 2, true)
  view.setUint16(32, 2, true)
  view.setUint16(34, 16, true)
  tag(36, 'data')
  view.setUint32(40, samples.length * 2, true)
  samples.forEach((v, i) => view.setInt16(44 + i * 2, Math.round(v * 0x7fff), true))
  return bytes
}
