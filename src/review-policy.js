// When a phone may ask for a store review. Nothing asks yet: the in-store
// review sheet needs a native plugin. Desktop and GitHub builds never ask.

export const MOMENTS_NEEDED = 5
export const MIN_AGE_MS = 3 * 24 * 60 * 60 * 1000
export const ASK_DELAY_MS = 2500

export const newReviewState = () => ({ moments: 0, firstAt: null, askedVersion: null })

/** A moment is a decision answered from this phone. */
export const countMoment = (state, now) => ({ ...state, moments: state.moments + 1, firstAt: state.firstAt ?? now })

export function shouldAsk({ moments, firstAt, askedVersion }, { version, now, fromStore }) {
  if (!fromStore || askedVersion === version || firstAt == null) return false
  return moments >= MOMENTS_NEEDED && now - firstAt >= MIN_AGE_MS
}

/** The count starts again after asking. */
export const afterAsking = (version) => ({ ...newReviewState(), askedVersion: version })
