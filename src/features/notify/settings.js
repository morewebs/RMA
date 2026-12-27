import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'notify', label: N_('Notifications'), group: 'notifications', phone: true },
  // Quiet hours only silence sounds, and a phone plays none from here.
  { id: 'notify-quiet', label: N_('Quiet hours'), group: 'notifications', phone: false, last: true },
]

export const rows = [
  row('notify-cards', 'notify', N_('Cards in RMA'), N_('A card in the corner of the window.'), ['toast', 'popup', 'alert', 'banner']),
  row('notify-system', 'notify', N_('System notifications'), N_('Your system tells you when RMA is not in front.'), ['desktop notifications', 'phone notifications', 'windows notifications', 'background', 'alert', 'banner', 'lock screen', 'progress', 'test'], 'app'),
  row('notify-kinds', 'notify', N_('What to tell you about'), N_('Choose a card, a desktop notification or a sound for each.'), ['approval', 'question', 'finished', 'failed', 'mute', 'sound']),
  row('notify-quiet-on', 'notify-quiet', N_('Use quiet hours'), N_('No sounds in these hours. Approvals and questions still ring.'), ['do not disturb', 'silent', 'night']),
  row('notify-quiet-from', 'notify-quiet', N_('Quiet from'), N_('When quiet hours begin.'), ['start', 'evening']),
  row('notify-quiet-to', 'notify-quiet', N_('Quiet until'), N_('When quiet hours end.'), ['end', 'morning']),
]

export const blurbs = {
  notify: N_('What RMA tells you about, and where it shows.'),
  'notify-quiet': N_('Hours when only approvals and questions make a sound.'),
}

export const terms = { notify: ['notification', 'toast'], 'notify-quiet': ['do not disturb', 'silent'] }
