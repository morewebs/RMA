import { row } from '../../../../src/features/settings-registry.js'

export const sections = [{ id: 'sample', label: 'Sample', group: 'preferences', phone: true }]
export const rows = [row('sample-volume', 'sample', 'Sample volume', 'How loud the sample is.', ['loudness'])]
export const blurbs = { sample: 'What the sample does.' }
