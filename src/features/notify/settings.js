import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'notify', label: N_('Notifications'), group: 'preferences', phone: true },
]

export const rows = [
  row('notify-cards', 'notify', N_('Cards'), N_('Show a card in the corner when something needs you or finishes.'), ['toast', 'popup', 'alert']),
  row('notify-kinds', 'notify', N_('What to tell you about'), N_('Choose a card, a sound or both for each kind.'), ['approval', 'question', 'finished', 'failed', 'mute']),
  row('notify-quiet', 'notify', N_('Quiet hours'), N_('No sounds in these hours. Approvals and questions still ring.'), ['do not disturb', 'silent', 'night']),
  row('notify-quiet-from', 'notify', N_('Quiet from'), N_('When quiet hours begin.'), ['start', 'evening']),
  row('notify-quiet-to', 'notify', N_('Quiet until'), N_('When quiet hours end.'), ['end', 'morning']),
]

export const blurbs = { notify: N_('Cards, sounds and quiet hours for chats that need you or finish.') }

export const terms = { notify: ['notification', 'toast', 'quiet hours'] }
