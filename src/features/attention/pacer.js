// Steps can arrive many at once. The now line shows one per transition and
// queues a few, skipping the older ones, so it never races or falls behind.
// Nothing runs while nothing arrives. Pure apart from the injected timers.

export const STEP_MS = 380
export const MAX_QUEUE = 4

export function createPacer({
  show,
  setTimer = (fn, ms) => setTimeout(fn, ms),
  clearTimer = (id) => clearTimeout(id),
} = {}) {
  let queue = []
  let timer = null
  let seen = -Infinity

  function next() {
    timer = null
    const step = queue.shift()
    if (!step) return
    show(step)
    timer = setTimer(next, STEP_MS)
  }

  return {
    /** Take the steps not seen yet. `seq` only grows, past any cap on the list. */
    push(steps) {
      // A shorter transcript numbers its steps again.
      if (steps.length && steps.at(-1).seq < seen) {
        queue = []
        seen = -Infinity
      }
      const fresh = steps.filter((step) => step.seq > seen)
      if (!fresh.length) return
      seen = fresh.at(-1).seq
      queue = [...queue, ...fresh].slice(-MAX_QUEUE)
      if (timer == null) next()
    },
    /** Finished, or put away: the line holds still. */
    stop() {
      if (timer != null) clearTimer(timer)
      timer = null
      queue = []
    },
  }
}
