// When the queued events of the watched chats are folded into their records.
//
// A stream can deliver a replay of hundreds of events in one tick (a chat
// reopened, a reconnect, a fast App), and every event used to copy the chat
// and its whole timeline. Queueing the events and folding the batch against
// one copy is the same fold in the same order, published once per frame.
//
// A window that cannot be seen has no frames: a hidden or minimised webview
// never runs one, so the events of every watched chat piled up until it was
// shown again, deltas included, and were then folded all at once. A timer
// beside the frame folds them anyway; whichever comes first folds and takes
// the other off. Where there is no frame clock at all (a test, a headless
// harness) a short timer stands in for the frame.

export const FOLD_FALLBACK_MS = 500

const defaultFrame =
  typeof requestAnimationFrame === 'function' ? requestAnimationFrame : (fn) => setTimeout(fn, 16)
const defaultCancelFrame =
  typeof cancelAnimationFrame === 'function' ? cancelAnimationFrame : (id) => clearTimeout(id)

/// Run `fold` on the next frame, or after `fallbackMs` when no frame comes,
/// once. Returns the function that cancels it.
export function scheduleFold(
  fold,
  {
    frame = defaultFrame,
    cancelFrame = defaultCancelFrame,
    setTimer = (fn, ms) => setTimeout(fn, ms),
    clearTimer = (id) => clearTimeout(id),
    fallbackMs = FOLD_FALLBACK_MS,
  } = {},
) {
  let done = false
  let frameId = null
  let timerId = null
  const settle = () => {
    done = true
    if (frameId != null) cancelFrame(frameId)
    if (timerId != null) clearTimer(timerId)
  }
  const run = () => {
    if (done) return
    settle()
    fold()
  }
  frameId = frame(run)
  timerId = setTimer(run, fallbackMs)
  return () => {
    if (!done) settle()
  }
}
