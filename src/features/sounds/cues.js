// The console's sound cues by name, and which event plays which. Pure data:
// the voices are in synth.js, the player in engine.js. docs/sounds.md is the
// contract for code that plays one.

import { N_ } from '../../i18n/index.js'

// A file of the user's own is named after its cue: `finished.wav`. These are
// the limits the folder's reader and the player both hold.
export const CUE_EXTENSIONS = ['wav', 'mp3', 'ogg', 'oga', 'm4a', 'aac', 'flac', 'aiff', 'aif', 'caf']
export const MAX_CUE_BYTES = 8 * 1024 * 1024
export const MAX_CUE_NAME = 32

// Lowercase words joined by hyphens: nothing that could leave the folder.
export const validCueName = (name) =>
  typeof name === 'string' && name.length <= MAX_CUE_NAME && /^[a-z]+(-[a-z]+)*$/.test(name)

const cue = (name, group, label, extra) => Object.freeze({ name, group, label, ...extra })

// `listed` cues have a switch in Settings. A feature lists its cues when it
// starts playing them. `macDefault` cues are off until switched on, except on
// macOS.
const chat = (name, label, listed = false) => cue(name, 'chats', label, { listed })

export const CUES = Object.freeze([
  chat('approval', N_('Approval request'), true),
  chat('question', N_('Question'), true),
  chat('finished', N_('Finished'), true),
  chat('failed', N_('Failed'), true),
  chat('limited', N_('Rate limited'), true),
  chat('started', N_('Started'), true),
  chat('answered', N_('Answer sent'), true),
  chat('dismissed', N_('Request dismissed'), true),
  chat('unmuted', N_('Sound turned on'), true),
  chat('message', N_('Message')),

  cue('peek', 'island', N_('Island appears'), { listed: true }),
  cue('open', 'island', N_('Island opens')),
  cue('close', 'island', N_('Island closes')),
  cue('blip', 'island', N_('Selection')),
  cue('tick', 'island', N_('Progress step')),
  cue('chime', 'island', N_('Upload complete')),
  cue('send', 'island', N_('Sent')),
  cue('pop', 'island', N_('Pop'), { listed: true }),

  cue('companion-hover', 'companion', N_('Companion notices you'), { listed: true }),
  cue('companion-love', 'companion', N_('Companion is fond'), { listed: true }),
  cue('companion-poke', 'companion', N_('Companion poked'), { listed: true }),
  cue('companion-annoyed', 'companion', N_('Companion annoyed'), { listed: true }),
  cue('companion-dizzy', 'companion', N_('Companion dizzy'), { listed: true }),
  cue('companion-wave', 'companion', N_('Companion waves')),
  cue('companion-greeting', 'companion', N_('Launch greeting')),

  cue('capture-start', 'capture', N_('Capture starts')),
  cue('capture-ready', 'capture', N_('Capture ready')),
  cue('capture-pasted', 'capture', N_('Capture pasted')),
  cue('capture-copied', 'capture', N_('Capture copied')),
  cue('capture-shutter', 'capture', N_('Shutter')),
  cue('context-attached', 'capture', N_('Window attached')),

  cue('assistant-heard', 'voice', N_('Assistant heard you')),
  cue('voice-dictate-start', 'voice', N_('Dictation starts'), { macDefault: true }),
])

const BY_NAME = new Map(CUES.map((entry) => [entry.name, entry]))

export const cueNames = () => CUES.map((entry) => entry.name)
export const cueByName = (name) => BY_NAME.get(name) ?? null

// Other words for a cue, so a caller may ask in its own terms. A switch and a
// user's file belong to the cue's own name.
export const CUE_ALIASES = Object.freeze({
  work: 'started',
  finish: 'finished',
  error: 'failed',
  rate: 'limited',
  approve: 'answered',
  rma_request: 'approval',
  rma_question: 'question',
  rma_finished: 'finished',
  rma_failed: 'failed',
})

export function resolveCueName(name) {
  if (BY_NAME.has(name)) return name
  return Object.hasOwn(CUE_ALIASES, name) ? CUE_ALIASES[name] : null
}

// What happens in a chat, and its cue. A request that moves to the front of
// the line is a new `approval` or `question`. Silent updates (steps, badges)
// have no entry.
export const EVENT_CUES = Object.freeze({
  'session-start': 'started',
  approval: 'approval',
  question: 'question',
  limited: 'limited',
  finished: 'finished',
  failed: 'failed',
  allowed: 'answered',
  answered: 'answered',
  denied: 'dismissed',
  'handed-back': 'dismissed',
  unmuted: 'unmuted',
})

// A finish or a failure in a chat the person is looking at makes no sound.
// Requests are never quietened by this.
const SEEN = new Set(['finished', 'failed'])

export function cueForEvent(event, { looking = false } = {}) {
  if (!Object.hasOwn(EVENT_CUES, event) || (looking && SEEN.has(event))) return null
  return EVENT_CUES[event]
}
