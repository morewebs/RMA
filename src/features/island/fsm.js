// The island's states: folded, compact, open and greeting. No DOM and no
// shell: it takes the pointer and the clock and reports transitions.
//
// The folded island only peeks when the pointer lands on it. A PC has no notch,
// so the pointer crosses it far more often, usually on its way elsewhere.

export const GREET_DONE_SECONDS = 0.6
export const GREET_HOVER_SECONDS = 10
export const HOVER_OPEN_SECONDS = 0.5
export const HOVER_CLOSE_SECONDS = 0.6

export class IslandStateMachine {
  state = 'folded'
  onTransition = null
  /** A card waiting for an answer, or the pin button: neither timer runs. */
  pinned = false
  openOnHover = false
  /** When the open island will fold, on the same clock as `now`, else null. */
  autoFoldDueAt = null

  #autoFold = 15
  #foldAway = 180
  #byHover = false
  #timers = {}
  #clock

  constructor({
    setTimeout = (fn, ms) => globalThis.setTimeout(fn, ms),
    clearTimeout = (id) => globalThis.clearTimeout(id),
    now = () => performance.now(),
  } = {}) {
    this.#clock = { setTimeout, clearTimeout, now }
  }

  /** Open because of a hover, until the person clicks inside. */
  get openedByHover() {
    return this.#byHover
  }

  /** Open to compact, in seconds. A change restarts a running countdown. */
  get autoFoldSeconds() {
    return this.#autoFold
  }

  set autoFoldSeconds(seconds) {
    if (!Number.isFinite(seconds) || seconds < 0 || seconds === this.#autoFold) return
    this.#autoFold = seconds
    if (this.state === 'open' && this.#timers.autoFold !== undefined) this.#scheduleAutoFold()
  }

  /** Compact to folded, in seconds. A change restarts a running countdown. */
  get foldAwaySeconds() {
    return this.#foldAway
  }

  set foldAwaySeconds(seconds) {
    if (!Number.isFinite(seconds) || seconds < 0 || seconds === this.#foldAway) return
    this.#foldAway = seconds
    if (this.state === 'compact' && this.#timers.foldAway !== undefined) this.#scheduleFoldAway()
  }

  launch() {
    this.cancelTimers()
    this.#go('greeting')
  }

  pointerEntered() {
    if (this.state === 'folded') {
      this.cancelTimers()
      this.#go('compact')
      if (this.openOnHover && !this.pinned) this.#scheduleHoverOpen()
    } else if (this.state === 'compact') {
      this.#clear('foldAway')
      if (this.openOnHover && !this.pinned) this.#scheduleHoverOpen()
    } else if (this.state === 'open') {
      this.#clear('autoFold')
    } else {
      this.#scheduleGreet(GREET_HOVER_SECONDS)
    }
  }

  pointerLeft() {
    this.#clear('hoverOpen')
    if (this.state === 'compact') this.#scheduleFoldAway()
    else if (this.state === 'open') this.#scheduleAutoFold()
    else if (this.state === 'greeting') {
      this.#clear('greet')
      this.#go('compact')
    }
  }

  click() {
    this.#byHover = false
    if (this.state !== 'compact') return
    this.cancelTimers()
    this.#go('open')
  }

  greetComplete() {
    if (this.state === 'greeting' && this.#timers.greet === undefined) this.#scheduleGreet(GREET_DONE_SECONDS)
  }

  /** Work started: show the compact island, from folded only. */
  reveal() {
    if (this.state !== 'folded') return
    this.cancelTimers()
    this.#go('compact')
    this.#scheduleFoldAway()
  }

  /** A click inside: a hover-opened island becomes an ordinary open one. */
  userInteracted() {
    if (!this.#byHover) return
    this.#byHover = false
    if (this.state === 'open' && this.#timers.autoFold !== undefined) this.#scheduleAutoFold()
  }

  forceOpen() {
    this.#force('open')
  }

  forceCompact() {
    this.#force('compact')
  }

  forceFolded() {
    this.#force('folded')
  }

  cancelTimers() {
    for (const name of Object.keys(this.#timers)) this.#clear(name)
  }

  #force(state) {
    this.#byHover = false
    this.cancelTimers()
    this.#go(state)
  }

  #after(name, seconds, fn) {
    this.#clear(name)
    this.#timers[name] = this.#clock.setTimeout(() => {
      delete this.#timers[name]
      if (name === 'autoFold') this.autoFoldDueAt = null
      fn()
    }, seconds * 1000)
  }

  #clear(name) {
    if (this.#timers[name] !== undefined) this.#clock.clearTimeout(this.#timers[name])
    delete this.#timers[name]
    if (name === 'autoFold') this.autoFoldDueAt = null
  }

  #scheduleFoldAway() {
    this.#clear('foldAway')
    if (this.pinned) return
    this.#after('foldAway', this.#foldAway, () => {
      if (this.state === 'compact' && !this.pinned) this.#go('folded')
    })
  }

  #scheduleAutoFold() {
    this.#clear('autoFold')
    if (this.pinned) return
    const seconds = this.#byHover ? HOVER_CLOSE_SECONDS : this.#autoFold
    this.#after('autoFold', seconds, () => {
      if (this.state !== 'open' || this.pinned) return
      this.#byHover = false
      this.#go('compact')
    })
    this.autoFoldDueAt = this.#clock.now() + seconds * 1000
  }

  #scheduleHoverOpen() {
    this.#after('hoverOpen', HOVER_OPEN_SECONDS, () => {
      if (this.state !== 'compact' || this.pinned || !this.openOnHover) return
      this.cancelTimers()
      this.#byHover = true
      this.#go('open')
    })
  }

  #scheduleGreet(seconds) {
    this.#after('greet', seconds, () => {
      if (this.state === 'greeting') this.#go('compact')
    })
  }

  #go(next) {
    if (next === this.state) return
    const from = this.state
    this.state = next
    this.onTransition?.(from, next)
  }
}
