import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'sounds', label: N_('Sounds'), group: 'sounds', phone: false },
]

export const rows = [
  row('sounds-on', 'sounds', N_('Play sounds'), N_('Short sounds for chats and the island. Off silences them all.'), ['mute', 'unmute', 'silence', 'audio', 'notification', 'cue']),
  row('sounds-volume', 'sounds', N_('Volume'), N_('How loud they play.'), ['loudness', 'quiet', 'cue volume']),
  row('sounds-cues', 'sounds', N_('Each sound'), N_('Hear it, switch it on or off, or play a file of your own instead.'), ['your own sounds', 'custom', 'change sound', 'approval', 'question', 'finished', 'failed', 'island', 'chime', 'wav', 'mp3']),
]

export const blurbs = { sounds: N_('Which sounds play, how loud, and your own files in place of them.') }

export const terms = { sounds: ['sound', 'audio', 'mute'] }
