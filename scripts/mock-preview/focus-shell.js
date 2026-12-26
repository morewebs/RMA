// The desktop shell's Focus timer (src-tauri/src/features/focus.rs) for the
// preview, served in place of src/features/focus/focus-ipc.js. Like the shell,
// it outlives a reload of the page. Lengths are minutes, as in the app; set
// localStorage 'mock-focus-minute' to a number of milliseconds to hurry one.

const KEY = 'mock-focus'
const FIRST = { enabled: false, workMinutes: 25, restMinutes: 5, phase: null, paused: false, deadline: null, remaining: 0, notice: null, noticeUntil: null, noticeId: null, revision: 0 }
const minute = () => Number(localStorage.getItem('mock-focus-minute')) || 60_000
const listeners = new Set()
let timer

const read = () => ({ ...FIRST, ...JSON.parse(localStorage.getItem(KEY) ?? 'null') })
const length = (state, phase) => (phase === 'work' ? state.workMinutes : state.restMinutes) * minute()

function write(next) {
  const state = { ...next, revision: read().revision + 1 }
  localStorage.setItem(KEY, JSON.stringify(state))
  arm(state)
  for (const listener of listeners) listener(state)
  return state
}

const enter = (state, phase, now = Date.now()) => ({
  ...state, phase, paused: false, deadline: now + length(state, phase), remaining: length(state, phase) / 1000,
  notice: phase, noticeUntil: now + 8000, noticeId: state.revision + 1,
})
const idle = (state) => ({ ...state, phase: null, paused: false, deadline: null, remaining: 0, notice: null, noticeUntil: null, noticeId: null })

function settle() {
  const state = read()
  if (state.deadline == null || Date.now() < state.deadline) { arm(state); return state }
  return write(enter(state, state.phase === 'work' ? 'rest' : 'work'))
}

function arm(state) {
  clearTimeout(timer)
  if (state.deadline != null) timer = setTimeout(settle, Math.max(0, state.deadline - Date.now()) + 50)
}

export const focusAvailable = true

export const focusCommands = {
  read: async () => settle(),
  start: async () => { const state = read(); return state.enabled ? write(enter(state, 'work')) : state },
  pause: async () => { const state = settle(); return write({ ...state, paused: true, remaining: (state.deadline - Date.now()) / 1000, deadline: null }) },
  resume: async () => { const state = read(); return write({ ...state, paused: false, deadline: Date.now() + state.remaining * 1000 }) },
  stop: async () => write(idle(read())),
  set: async ({ enabled, workMinutes, restMinutes }) => {
    const state = { ...settle(), enabled, workMinutes, restMinutes }
    return write(enabled ? state : idle(state))
  },
}

export function watchFocus(onState) {
  let revision = -1
  const receive = (state) => { if (state.revision > revision) { revision = state.revision; onState(state) } }
  listeners.add(receive)
  receive(settle())
  return () => listeners.delete(receive)
}
