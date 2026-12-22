// What each companion state looks and moves like. Plain data: the colour of a
// state is a name the palette resolves, never a literal here.

import { N_ } from '../i18n/index.js'

const base = {
  tint: 0, eye: 'open', badge: null, bounces: false, scans: false, breathes: false,
  zz: false, sweat: false, look: null, tilt: 0,
}

const state = (spoken, extra) => Object.freeze({ ...base, spoken, ...extra })

export const STATES = Object.freeze({
  idle: state(N_('idle')),
  running: state(N_('running'), { tint: 0.72, badge: 'dots' }),
  thinking: state(N_('thinking'), { tint: 0.72, badge: 'dots', look: [0.55, 0.55] }),
  searching: state(N_('searching'), { tint: 0.72, badge: 'dots', scans: true }),
  approval: state(N_('needs your OK'), { tint: 0.78, eye: 'wide', badge: 'bang', bounces: true }),
  question: state(N_('has a question'), { tint: 0.75, badge: 'question', tilt: 0.17 }),
  failed: state(N_('failed'), { tint: 0.78, eye: 'flat', badge: 'dot' }),
  finished: state(N_('finished'), { tint: 0.35, eye: 'happy', badge: 'dot' }),
  limited: state(N_('limited'), { tint: 0.72, eye: 'tired', badge: 'dot', sweat: true }),
  asleep: state(N_('asleep'), { tint: 0.32, eye: 'closed', breathes: true, zz: true }),
  dizzy: state(N_('dizzy'), { tint: 0.7, eye: 'spiral' }),
})

export const STATE_IDS = Object.freeze(Object.keys(STATES))

export const EMOTE_EYE = Object.freeze({
  love: 'love', surprised: 'dot', proud: 'spark', wink: 'wink',
  yawn: 'tired', happy: 'happy', annoyed: 'line',
})
