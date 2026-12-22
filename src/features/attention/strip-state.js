// What a surface over other apps shows: hidden, a compact bar, or a card.
// Pure; no window draws from it yet.
//
// A request opens its card even when the person is away, and stays until it
// is answered. Later folds it without answering: the request keeps waiting
// and the bar stays. A finish or failure never covers a request.

export const AWAY_MINUTES = 3

export const initialStrip = Object.freeze({
  requests: [], folded: false, done: null, running: 0, away: false,
})

export function awayMinutes(value) {
  const whole = Math.floor(Number(value))
  return Number.isFinite(whole) ? Math.min(120, Math.max(1, whole)) : AWAY_MINUTES
}

export function stripReducer(state, action) {
  switch (action.type) {
    case 'requests': {
      const shown = state.requests[0]
      const next = action.requests
      // A new request on the card unfolds it; the same one keeps its fold.
      const folded = state.folded && next[0] !== undefined && next[0] === shown
      return { ...state, requests: next, folded, done: next.length ? null : state.done }
    }
    case 'running':
      return { ...state, running: action.count }
    case 'done':
      return state.requests.length ? state : { ...state, done: action.card }
    case 'dismiss':
      return { ...state, done: null }
    // Closing a card that waits only ever folds it.
    case 'later':
    case 'close':
      return state.requests.length ? { ...state, folded: true } : { ...state, done: null }
    // The bar, the next-request shortcut and the tray all bring it back.
    case 'open':
      return { ...state, folded: false }
    case 'idle':
      return { ...state, away: action.ms >= awayMinutes(action.minutes) * 60_000 }
    case 'input':
      return { ...state, away: false }
    default:
      return state
  }
}

export function stripMode(state) {
  if (state.requests.length) return state.folded ? 'compact' : 'card'
  if (state.done) return 'card'
  return state.running > 0 && !state.away ? 'compact' : 'hidden'
}
