import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'island', label: N_('Island'), group: 'preferences', phone: false, web: false },
]

export const rows = [
  row('island-on', 'island', N_('Show the island'), N_('A small window at the top of the screen that shows which chats are working or waiting for you.'), ['overlay', 'always on top', 'top bar']),
  row('island-hover', 'island', N_('Open on hover'), N_('Resting the pointer on the compact island opens it.'), ['mouse', 'pointer']),
  row('island-hide', 'island', N_('Hide when folded'), N_('Nothing stays on screen. Point at the very top edge to bring the island back.'), ['invisible', 'wake']),
  row('island-fold-away', 'island', N_('Fold away after'), N_('Minutes before the compact island folds, once the pointer leaves it.'), ['minutes', 'hide']),
  row('island-auto-fold', 'island', N_('Auto-fold after'), N_('Seconds after the pointer leaves the open island, from 5 to 120.'), ['seconds', 'close']),
]

export const blurbs = { island: N_('A small window at the top of the screen for your chats.') }

export const terms = { island: ['overlay', 'always on top'] }
