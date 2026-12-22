import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'companion', label: N_('Companion'), group: 'preferences', phone: false },
]

export const rows = [
  row('companion-looks', 'companion', N_('Looks'), N_('Rest on a look to try it on. Click to keep it.'), ['hat', 'outfit', 'seasons', 'costume']),
  row('companion-headers', 'companion', N_('Living headers'), N_('Particles and small companions at the top of tool pages.'), ['animation', 'band', 'particles']),
]

export const blurbs = { companion: N_('RMA\u2019s companion and what it wears.') }

export const terms = { companion: ['companion', 'mascot', 'character', 'look'] }
