// Says each new phase of the Focus timer once, through the one notification
// path. The shell owns the schedule and raises a notice when a phase begins;
// this turns that notice into a card and a cue.

import { N_, t } from '../../i18n/index.js'

// `work` and `finish` are the sound catalog's own words for these moments.
const PHASES = {
  work: { title: N_('Focus timer · Work'), cue: 'work' },
  rest: { title: N_('Focus timer · Rest'), cue: 'finish' },
}

export function createFocusAnnouncer({ notify, now = Date.now }) {
  return (state) => {
    const words = state?.notice && Object.hasOwn(PHASES, state.notice) ? PHASES[state.notice] : null
    // A notice read after its eight seconds, say on a reload, is old news.
    if (!words || !(now() < state.noticeUntil)) return
    notify('focus', {
      // The same snapshot arrives again after a pause or a new length, and the
      // bus drops a key it has heard.
      key: `focus:${state.noticeId}:${state.noticeUntil}`,
      phase: state.notice,
      title: t(words.title),
      cue: words.cue,
    })
  }
}
