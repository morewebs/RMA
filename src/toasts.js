// The queue behind the console's cards in the corner. Pure apart from the
// timers, which are handed in: Toasts.jsx draws what read() answers.
//
// A toast is { title, body, from, tone, key, duration, sticky, urgent, group,
// groupLimit } plus whatever its sender wants back (chatId, actions, render).
// `onGone` hears when it left, or never came. `key` replaces a toast in place. `urgent` marks a request: it makes room in
// a full stack and waits ahead of everything else.

export const MAX_VISIBLE = 4
export const MAX_QUEUED = 20
export const DEFAULT_DURATION = 8000
// How long a dismissed toast stays in the list so it can fold away.
export const EXIT_MS = 200

export function createToastStore({
  now = () => Date.now(),
  setTimer = (fn, ms) => setTimeout(fn, ms),
  clearTimer = (id) => clearTimeout(id),
} = {}) {
  let list = Object.freeze([])
  let queue = []
  let seq = 0
  const clocks = new Map() // id -> { timer, left, since }
  const holds = new Set()
  const listeners = new Set()

  const publish = (next) => {
    list = Object.freeze(next)
    // A card that left under the pointer or the focus never says so.
    if (!list.some((toast) => !toast.leaving)) {
      holds.delete('pointer')
      holds.delete('focus')
    }
    for (const listener of [...listeners]) listener()
  }
  const live = () => list.filter((toast) => !toast.leaving)

  function stop(id) {
    const clock = clocks.get(id)
    if (clock?.timer != null) clearTimer(clock.timer)
    clocks.delete(id)
  }

  function run(id, clock) {
    clock.since = now()
    clock.timer = holds.size ? null : setTimer(() => dismiss(id), clock.left)
  }

  function start(toast) {
    stop(toast.id)
    if (toast.sticky) return
    const clock = { left: toast.duration }
    clocks.set(toast.id, clock)
    run(toast.id, clock)
  }

  function show(toast) {
    publish([...list, toast])
    start(toast)
  }

  function promote() {
    while (queue.length && live().length < MAX_VISIBLE) show(queue.shift())
  }

  function dismiss(id) {
    const waited = queue.find((toast) => toast.id === id)
    queue = queue.filter((toast) => toast.id !== id)
    waited?.onGone?.()
    const found = list.find((toast) => toast.id === id)
    if (!found || found.leaving) return
    stop(id)
    publish(list.map((toast) => (toast.id === id ? Object.freeze({ ...toast, leaving: true }) : toast)))
    setTimer(() => publish(list.filter((toast) => toast.id !== id)), EXIT_MS)
    promote()
    found.onGone?.()
  }

  function wait(toast) {
    const at = toast.urgent ? queue.findIndex((other) => !other.urgent) : -1
    if (at < 0) queue.push(toast)
    else queue.splice(at, 0, toast)
    if (queue.length <= MAX_QUEUED) return
    const spare = queue.findIndex((other) => !other.urgent)
    const [left] = queue.splice(spare < 0 ? queue.length - 1 : spare, 1)
    left.onGone?.()
  }

  function push(input) {
    const same = input.key == null ? null
      : live().find((toast) => toast.key === input.key) ?? queue.find((toast) => toast.key === input.key)
    const toast = Object.freeze({
      duration: DEFAULT_DURATION,
      sticky: false,
      urgent: false,
      ...input,
      id: same?.id ?? ++seq,
      leaving: false,
    })
    if (same) {
      if (queue.includes(same)) queue = queue.map((other) => (other === same ? toast : other))
      else {
        publish(list.map((other) => (other === same ? toast : other)))
        start(toast)
      }
      if (same.onGone !== toast.onGone) same.onGone?.()
      return toast.id
    }
    if (toast.group && toast.groupLimit) {
      const group = [...live(), ...queue].filter((other) => other.group === toast.group)
      for (const old of group.slice(0, Math.max(0, group.length - toast.groupLimit + 1))) dismiss(old.id)
    }
    if (live().length >= MAX_VISIBLE && toast.urgent) {
      const passing = live().find((other) => !other.urgent)
      if (passing) {
        // Shown first, so the freed place is not handed to the queue.
        show(toast)
        dismiss(passing.id)
        return toast.id
      }
    }
    if (live().length < MAX_VISIBLE) show(toast)
    else wait(toast)
    return toast.id
  }

  function dismissKey(key) {
    for (const toast of [...queue, ...list]) if (toast.key === key) dismiss(toast.id)
  }

  function clear(which = () => true) {
    for (const toast of [...queue, ...list]) if (which(toast)) dismiss(toast.id)
  }

  // Countdowns stop while anything holds them: the pointer, the focus, a
  // window that is not shown.
  function hold(reason) {
    const running = holds.size === 0
    holds.add(reason)
    if (!running) return
    for (const clock of clocks.values()) {
      if (clock.timer == null) continue
      clearTimer(clock.timer)
      clock.timer = null
      clock.left = Math.max(0, clock.left - (now() - clock.since))
    }
  }

  function release(reason) {
    if (!holds.delete(reason) || holds.size) return
    for (const [id, clock] of clocks) run(id, clock)
  }

  return {
    push,
    dismiss,
    dismissKey,
    clear,
    hold,
    release,
    read: () => list,
    waiting: () => queue.length,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

// The one stack every window of the console draws.
export const toastStore = createToastStore()
