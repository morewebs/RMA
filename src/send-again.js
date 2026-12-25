// A send that got no answer may still have arrived. Sent again as it was, it
// carries the same request id and goes the same way, so the daemon answers
// from its record instead of doing it twice.

/// What each composer sent last without hearing back.
const unanswered = new Map()

/// Keep a send whose outcome `error` leaves open; forget it otherwise.
export function noteUnanswered(key, what, way, error) {
  if (error?.requestId) unanswered.set(key, { what: JSON.stringify(what), way, requestId: error.requestId })
  else unanswered.delete(key)
}

/// `send(way, requestId)` sends `what`, everything the message is made of.
/// `requestId` is null for a new one.
export async function sendOnce(key, what, way, send) {
  const last = unanswered.get(key)
  const again = last?.what === JSON.stringify(what) ? last : null
  const by = again?.way ?? way
  try {
    const answer = await send(by, again?.requestId ?? null)
    unanswered.delete(key)
    return answer
  } catch (error) {
    noteUnanswered(key, what, by, error)
    throw error
  }
}
