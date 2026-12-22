// Asks for animation frames only while something moves. An idle companion costs
// a timer until its next blink, and nothing at all while it cannot be seen.

export const MAX_STEP = 0.05

export function createFrameLoop({
  draw, busy, visible = () => true, interval = () => 0, nextEventIn = () => null,
  raf = (fn) => requestAnimationFrame(fn), cancelRaf = (id) => cancelAnimationFrame(id),
  setTimer = (fn, ms) => setTimeout(fn, ms), clearTimer = (id) => clearTimeout(id),
}) {
  let frame = null
  let timer = null
  let last = null
  let stopped = false

  const ask = () => { frame = raf(tick) }
  const idle = () => {
    last = null
    const wait = nextEventIn()
    if (wait != null) timer = setTimer(wake, Math.max(16, wait * 1000))
  }

  function tick(now) {
    frame = null
    if (stopped || !visible()) { last = null; return }
    const gap = interval()
    // A quarter of a 60 Hz frame of slack, so 30 fps draws every other frame.
    if (last != null && now - last < gap - 4) { ask(); return }
    const dt = last == null ? 0.016 : Math.min(MAX_STEP, (now - last) / 1000)
    last = now
    draw(dt)
    if (busy()) ask()
    else idle()
  }

  function wake() {
    if (stopped) return
    if (timer != null) { clearTimer(timer); timer = null }
    if (frame == null && visible()) ask()
  }

  function stop() {
    stopped = true
    if (frame != null) cancelRaf(frame)
    if (timer != null) clearTimer(timer)
    frame = null
    timer = null
  }

  return { wake, stop }
}
