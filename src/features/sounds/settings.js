import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'sounds', label: N_('Sounds'), group: 'preferences', phone: false },
]

export const rows = [
  row('sounds-on', 'sounds', N_('Sound cues'), N_('Play short sounds. Off silences every cue.'), ['mute', 'audio', 'notification']),
  row('sounds-volume', 'sounds', N_('Cue volume'), N_('How loud a cue plays.'), ['loudness', 'quiet']),
  row('sounds-cues', 'sounds', N_('Cues'), N_('Hear each cue and switch it on or off.'), ['approval', 'question', 'finished', 'failed', 'rate limit', 'chime']),
  row('sounds-own', 'sounds', N_('Your own sounds'), N_('Replace a cue with an audio file of your own.'), ['custom', 'folder', 'wav', 'mp3']),
]

export const blurbs = { sounds: N_('Sound cues, their volume and which ones play.') }

export const terms = { sounds: ['sound', 'audio', 'mute'] }
