// A group of its own with two tabs, desktop only.
import { row } from '../../../../src/features/settings-registry.js'

export const groups = [
  { id: 'sample-group', label: 'Sample group', detail: 'A group a feature adds', icon: 'Bell' },
]

export const sections = [
  { id: 'sample-group', label: 'Sample tab', group: 'sample-group', phone: false, web: false },
  { id: 'sample-group-more', label: 'More samples', group: 'sample-group', phone: false },
]

export const rows = [
  row('sample-group-switch', 'sample-group', 'Sample switch', 'Turns the sample on.', []),
]

export const blurbs = {
  'sample-group': 'The first tab of a group a feature adds.',
  'sample-group-more': 'The second tab, on the web console too.',
}
