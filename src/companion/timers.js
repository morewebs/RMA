// A clock and timers a test advances by hand.

export function fakeTimers(start = 0) {
  let now = start
  let nextId = 1
  const queue = new Map()
  return {
    clock: () => now,
    setTimer(fn, ms) {
      queue.set(nextId, { at: now + ms, fn })
      return nextId++
    },
    clearTimer(id) { queue.delete(id) },
    advance(ms) {
      const end = now + ms
      for (;;) {
        const due = [...queue].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0]
        if (!due) break
        queue.delete(due[0])
        now = due[1].at
        due[1].fn()
      }
      now = end
    },
    get size() { return queue.size },
  }
}
