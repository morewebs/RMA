// Every kind of thing the console can tell a person about. A kind's label is
// its row in Settings, `words` is what its card says when the sender gives no
// words of its own. Only `listed` kinds have switches in Settings: a feature
// that starts sending one sets `listed` on it.

import { N_ } from '../../i18n/index.js'

const kind = (id, label, words, cue, more = {}) => Object.freeze({
  id, label, words, cue,
  // A request waits on a person: its card stays, and it gets through quiet
  // hours.
  request: false,
  // A finish of some sort: nothing at all when already looked at.
  seenQuiets: false,
  tone: null,
  duration: 8000,
  listed: false,
  ...more,
})

export const KINDS = Object.freeze([
  kind('approval', N_('Approvals'), N_('Needs your OK'), 'approval', { request: true, tone: 'attention', listed: true }),
  kind('question', N_('Questions'), N_('Has a question'), 'question', { request: true, tone: 'attention', listed: true }),
  kind('app_access', N_('Apps that want to use RMA'), N_('Wants to use RMA'), 'approval', { request: true, tone: 'attention', listed: true }),
  kind('finished', N_('Finished turns'), N_('Finished'), 'finished', { seenQuiets: true, tone: 'green', listed: true }),
  kind('failed', N_('Failures'), N_('Stopped on an error'), 'failed', { seenQuiets: true, tone: 'red', listed: true }),
  kind('limited', N_('Rate limits'), N_('Rate limited'), 'limited', { tone: 'attention', listed: true }),
  kind('bot_done', N_('Bot results'), N_('Bot run finished'), 'finished', { seenQuiets: true, tone: 'green' }),
  kind('service', N_('Service events'), N_('Service event'), 'finished'),
  kind('update', N_('Updates'), N_('Update'), 'peek'),
  kind('whats-new', N_("What's new"), N_("What's new"), null),
  kind('focus', N_('Focus timer'), N_('Focus timer'), 'phase', { listed: true }),
  kind('recap', N_('Weekly recap'), N_('Weekly recap'), null),
])

export const kindById = (id) => KINDS.find((each) => each.id === id) ?? null

export const SERVICE_TONES = Object.freeze({
  failure: { cue: 'failed', tone: 'red' },
  review: { cue: 'question', tone: 'attention' },
  success: { cue: 'finished', tone: 'green' },
})

export function cueFor(id, payload = {}) {
  if (payload.cue !== undefined) return payload.cue
  if (id === 'service' && Object.hasOwn(SERVICE_TONES, payload.tone ?? '')) return SERVICE_TONES[payload.tone].cue
  return kindById(id)?.cue ?? null
}
