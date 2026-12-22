import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'attention', label: N_('Requests and alerts'), group: 'preferences', phone: true },
]

export const rows = [
  row('attention-secrets', 'attention', N_('Files that look like secrets'),
    N_('A request that reads one is flagged, and from a phone or another computer it can only be refused.'),
    ['secret', 'env', 'password', 'key', 'credential', 'approval']),
]

export const blurbs = { attention: N_('How requests from your chats are shown and answered.') }

export const terms = { attention: ['approval', 'question', 'alert'] }
