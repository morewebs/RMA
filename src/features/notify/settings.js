import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'notify', label: N_('Notifications'), group: 'notifications', phone: true },
  // Quiet hours only silence sounds, and a phone plays none from here.
  { id: 'notify-quiet', label: N_('Quiet hours'), group: 'notifications', phone: false },
]

export const rows = [
  row('notify-cards', 'notify', N_('Cards'), N_('Show a card in the corner when something needs you or finishes.'), ['toast', 'popup', 'alert']),
  row('notify-kinds', 'notify', N_('What to tell you about'), N_('Choose how you hear about each kind.'), ['approval', 'question', 'finished', 'failed', 'mute']),
  row('notify-quiet-on', 'notify-quiet', N_('Use quiet hours'), N_('No sounds in these hours. Approvals and questions still ring.'), ['do not disturb', 'silent', 'night']),
  row('notify-quiet-from', 'notify-quiet', N_('Quiet from'), N_('When quiet hours begin.'), ['start', 'evening']),
  row('notify-quiet-to', 'notify-quiet', N_('Quiet until'), N_('When quiet hours end.'), ['end', 'morning']),
]

export const blurbs = {
  notify: N_('What RMA tells you about chats that need you or finish.'),
  'notify-quiet': N_('Hours when only approvals and questions make a sound.'),
}

export const terms = { notify: ['notification', 'toast'], 'notify-quiet': ['do not disturb', 'silent'] }
