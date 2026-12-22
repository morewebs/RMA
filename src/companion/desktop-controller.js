// The life cycle of the companion on the desktop: out to its spot, home for an
// alert and back, home for good. Everything it does to the world goes through
// `port`:
//   flyOut(anywhere) -> Promise<bool>   false: its spot is on a display that is gone
//   flyHome(forget)  -> Promise<bool>
//   setAway(bool), emote(name, seconds?), cue(name), alertActive(), reveal(), later(fn, ms)

import { RETRACT_DELAY_MS, RETURN_DELAY_MS } from './desktop-logic.js'

export class DesktopController {
  constructor(port) {
    this.port = port
    // home | flyingOut | onDesktop | retracting | resolvedDuringRetract | homeForAlert
    this.phase = 'home'
    /** It lives on the desktop. */
    this.enabled = false
    this.alertWas = false
    this.lastState = null
  }

  /** At launch and after an alert: out to its spot, if it lives there. */
  async launch(anywhere = false) {
    if (!this.enabled || this.phase !== 'home') return
    if (this.port.alertActive()) {
      this.phase = 'homeForAlert'
      return
    }
    this.phase = 'flyingOut'
    this.port.setAway(true)
    const ok = await this.port.flyOut(anywhere)
    if (this.phase !== 'flyingOut') return
    if (!ok) {
      this.phase = 'home'
      this.enabled = false
      this.port.setAway(false)
      return
    }
    this.landed()
  }

  /** Dropped on the desktop after a drag out of the island. */
  installed() {
    if (this.phase !== 'home') return
    this.enabled = true
    this.port.setAway(true)
    this.port.emote('happy', 0.6)
    this.port.cue('pop')
    this.landed()
  }

  /** A double click, or a drop on the island: home for good. */
  async flyHome() {
    if (!['onDesktop', 'retracting', 'resolvedDuringRetract'].includes(this.phase)) return
    this.phase = 'home'
    this.enabled = false
    await this.port.flyHome(true)
    this.port.cue('peek')
    this.port.setAway(false)
  }

  /** The shortcut: out from the island, home from the desktop, nothing in flight. */
  async toggle() {
    if (this.phase === 'home') {
      this.enabled = true
      await this.launch(true)
    } else if (this.phase === 'onDesktop') {
      await this.flyHome()
    }
  }

  /** Call whenever the alert may have changed; only edges count. */
  updateAlert(active) {
    if (active === this.alertWas) return
    this.alertWas = active
    if (active) {
      if (this.phase === 'onDesktop') this.retract()
    } else if (this.phase === 'homeForAlert') {
      this.phase = 'home'
      this.port.later(() => this.launch(), RETURN_DELAY_MS)
    } else if (this.phase === 'retracting') {
      this.phase = 'resolvedDuringRetract'
    }
  }

  /** A chat finishing gets a happy moment, once per change, on the desktop only. */
  updateState(state) {
    const previous = this.lastState
    this.lastState = state
    if (previous == null || previous === state) return
    if (state === 'finished' && this.phase === 'onDesktop') this.port.emote('happy', 1.2)
  }

  landed() {
    this.phase = 'onDesktop'
    // An alert may have gone up during the flight, when nothing reacts to it.
    this.alertWas = this.port.alertActive()
    if (this.alertWas) this.retract()
  }

  retract() {
    this.port.emote('surprised')
    this.phase = 'retracting'
    this.port.later(async () => {
      if (this.phase === 'resolvedDuringRetract') {
        // Answered before it took off: it never left.
        this.phase = 'onDesktop'
        return
      }
      if (this.phase !== 'retracting') return
      await this.port.flyHome(false)
      this.port.setAway(false)
      if (this.phase === 'resolvedDuringRetract') {
        this.phase = 'home'
        await this.launch()
      } else if (this.phase === 'retracting') {
        this.phase = 'homeForAlert'
        this.port.reveal()
      }
    }, RETRACT_DELAY_MS)
  }
}

/** Sends a snapshot only when it differs from the last one sent. */
export function dedupe(send) {
  let last = null
  return (snapshot, force = false) => {
    const text = JSON.stringify(snapshot)
    if (!force && text === last) return false
    last = text
    send(snapshot)
    return true
  }
}
