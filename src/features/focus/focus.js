export function remainingSeconds(state, now = Date.now()) {
  const seconds = state?.deadline == null ? state?.remaining ?? 0 : (state.deadline - now) / 1000
  return Math.max(0, seconds)
}

export function clock(seconds) {
  const whole = Math.max(0, Math.ceil(seconds))
  const minutes = String(Math.floor(whole / 60)).padStart(2, '0')
  return `${minutes}:${String(whole % 60).padStart(2, '0')}`
}

export function phaseName(phase) {
  return phase === 'work' ? 'Work' : 'Rest'
}

export function noticeLabel(state, now = Date.now()) {
  return state?.notice && now < state.noticeUntil ? `Focus timer · ${phaseName(state.notice)}` : null
}

// The compact label and placement rule are also available to other Focus card hosts.
export function label(state, now = Date.now()) {
  if (!state?.phase) return 'Focus timer'
  return noticeLabel(state, now) ?? clock(remainingSeconds(state, now))
}

export function canSurface({ pendingApproval, pendingQuestion, expanded, view }) {
  return !pendingApproval && !pendingQuestion && (!expanded || ['overview', 'empty', 'finished', 'error'].includes(view))
}
