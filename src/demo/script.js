// The sample chats: a fixed story told in a loop, with made up data. Pure and
// sealed off: it is handed its timers and reaches no network, file or storage.

export const ANSWER_MS = 8000
export const BETWEEN_MS = 2000
export const DEFAULT_REPORTER = 'Verbose'
export const REPORTERS = Object.freeze(['Verbose', 'Dot', 'JSON'])
export const PLAN_USED = Object.freeze([42, 37])
export const RECAP = Object.freeze({ turns: 14, minutes: 96, lines: 412 })

export const APPROVAL = Object.freeze({
  id: 'sample-approval',
  pending: true,
  toolName: 'Bash',
  input: Object.freeze({ command: 'npm test' }),
  options: Object.freeze([Object.freeze({ id: 'allow', label: 'Allow' }), Object.freeze({ id: 'deny', label: 'Deny' })]),
})

const FINISH = {
  Verbose: 'All 23 tests passed. The reporter now prints each test by name.',
  Dot: 'All 23 tests passed. The reporter now prints one dot per test.',
  JSON: 'All 23 tests passed. The reporter now writes its results as JSON.',
}

export const CHAT_QUESTION = 'What did you change in LoginForm?'
const CHAT_ANSWER = 'The form now waits for the session check before it redirects, so a signed in person no longer sees it flash.'

const EMPTY = Object.freeze({ sessions: [], steps: [], ask: null, chat: null, recap: false })

const step = (text) => (state) => ({ ...state, steps: [...state.steps, text] })

// Each beat changes the picture, then holds it for `ms`. An `ask` beat ends at
// an answer or after ANSWER_MS, whichever comes first.
const BEATS = [
  { ms: 0, apply: (state) => ({ ...state, sessions: [{ id: 'a', app: 'claude', title: 'Fix the sign-in redirect' }] }) },
  { ms: 2000, apply: step('Reading auth/middleware.ts') },
  { ms: 2000, apply: step('auth/middleware.ts +12 -3') },
  { ms: 2000, apply: step('Running npm test, 23 tests') },
  { ms: 1500, apply: (state) => ({ ...state, sessions: [...state.sessions, { id: 'b', app: 'codex', title: 'Update the docs' }] }) },
  { ask: 'approval', fallback: 'allow' },
  { ask: 'question', fallback: DEFAULT_REPORTER },
  { ms: 2500, apply: (state, answers) => step(FINISH[answers.question])(state) },
  { ms: 2000, apply: (state) => ({ ...state, chat: { question: CHAT_QUESTION, answer: CHAT_ANSWER } }) },
  { ms: 5000, apply: (state) => ({ ...state, recap: true }) },
]

/**
 * `waiting()` says whether a real request is waiting: the sample approval is
 * skipped then, so it never competes with a real one. Returns `answer` and
 * `stop`.
 */
export function playSample({ onState, waiting = () => false, setTimer = setTimeout, clearTimer = clearTimeout }) {
  let timer = null
  let state = EMPTY
  let index = 0
  let answers = {}
  let stopped = false

  const show = (next) => {
    state = next
    onState(state)
  }
  const later = (fn, ms) => { timer = setTimer(fn, ms) }

  function run() {
    if (stopped) return
    if (index >= BEATS.length) {
      index = 0
      answers = {}
      show(EMPTY)
      later(run, BETWEEN_MS)
      return
    }
    const beat = BEATS[index]
    index += 1
    if (beat.ask) {
      if (beat.ask === 'approval' && waiting()) return run()
      show({ ...state, ask: beat.ask })
      later(() => settle(beat.ask, beat.fallback), ANSWER_MS)
      return
    }
    show(beat.apply(state, answers))
    if (beat.ms) later(run, beat.ms)
    else run()
  }

  function settle(ask, value) {
    answers[ask] = value
    show({ ...state, ask: null })
    run()
  }

  run()
  return {
    answer(value) {
      const ask = state.ask
      if (stopped || !ask) return
      clearTimer(timer)
      settle(ask, value)
    },
    stop() {
      stopped = true
      clearTimer(timer)
    },
  }
}
