// A clock the tests move by hand: the island's rules take their timers as
// arguments, so none of them waits in a test.

export function fakeClock() {
  let at = 0
  let next = 0
  const due = new Map()
  return {
    now: () => at,
    setTimeout(fn, ms) {
      next += 1
      due.set(next, { at: at + ms, fn })
      return next
    },
    clearTimeout: (id) => { due.delete(id) },
    pending: () => due.size,
    advance(ms) {
      const end = at + ms
      for (;;) {
        let first = null
        for (const [id, timer] of due) {
          if (timer.at <= end && (!first || timer.at < first[1].at)) first = [id, timer]
        }
        if (!first) break
        due.delete(first[0])
        at = first[1].at
        first[1].fn()
      }
      at = end
    },
  }
}
