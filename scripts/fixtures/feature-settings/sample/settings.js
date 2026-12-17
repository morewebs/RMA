// Settings only: a tab in an existing group, drawn under the Machine picker,
// on every console.
import { row } from '../../../../src/features/settings-registry.js'

export const sections = [
  { id: 'sample', label: 'Sample cues', group: 'preferences', phone: true, machine: true },
]

export const rows = [
  row('sample-volume', 'sample', 'Cue volume', 'How loud a sample cue plays.', ['loudness', 'audio']),
  row('sample-quiet', 'sample', 'Quiet hours', 'No sample cue plays between these times.', ['mute', 'night']),
]

export const blurbs = {
  sample: 'What the sample feature plays.',
}

export const terms = {
  sample: ['fixture', 'chime'],
}
