// Android's back button goes back in the webview's history, and leaves the
// app when there is none. So on a phone, whatever back should undo - an
// open modal or menu, the sidebar drawer, the last view - holds one history
// entry, and back runs the newest one's handler. Pure over a `history`-like
// object, so it's tested without a browser.
//
// Two rules keep a press honest. Closing something some other way (its X, a
// choice, Esc) takes its entry with it while that entry is still the newest,
// so it never lingers as a press that visibly does nothing. And every pop
// this module causes itself is counted: the popstate that answers it must
// not be mistaken for the user's press, and must not close what is below.

export function createBackStack(history, { enabled = true } = {}) {
  // Keep opening order even on desktop. When the viewport narrows, React
  // re-runs child effects first, which would put Settings above its editors.
  const layers = new Set()
  const registered = new Map()
  // Pops this module asked for and has not seen answered yet. A real
  // webview delivers popstate asynchronously, so a second press arriving
  // mid-unwind must not be read as a second unwind.
  let pendingPops = 0
  let pendingHash = null
  let afterLayers = null
  const depthOf = (state) => (state && typeof state.backDepth === 'number' ? state.backDepth : 0)

  function afterBackLayers(action) {
    if (enabled && (registered.size || pendingPops)) afterLayers = action
    else action()
  }

  // A navigation can close the drawer in the same render. Write the view
  // on the surviving history entry, not the drawer entry being discarded.
  function replaceHash(hash) {
    if (pendingPops) pendingHash = hash
    else history.replaceState(history.state, '', hash)
  }

  function register(entry) {
    entry.depth = depthOf(history.state) + 1
    history.pushState({ ...(history.state ?? {}), backDepth: entry.depth }, '')
    registered.set(entry.depth, entry)
  }

  function registerPending() {
    if (!enabled || pendingPops) return
    for (const entry of layers) {
      if (entry.depth === null) register(entry)
    }
  }

  function popEntry() {
    pendingPops += 1
    history.back()
  }

  function setEnabled(next) {
    if (enabled === next) return
    enabled = next
    if (enabled) return registerPending()
    const unwind = registered.has(depthOf(history.state))
    registered.clear()
    for (const entry of layers) entry.depth = null
    if (unwind && !pendingPops) popEntry()
  }

  /**
   * Holds a history entry while something back should close is open.
   * Returns the release to call when it closes some other way (its X, a
   * choice, Esc): the entry goes with it, so back lands on the thing the
   * user was looking at rather than on a gone one. A handler that answers
   * `false` has stayed open and keeps its entry.
   */
  function push(handler) {
    const entry = { handler, depth: null }
    layers.add(entry)
    if (enabled && !pendingPops) register(entry)
    return () => {
      entry.released = true
      layers.delete(entry)
      const depth = entry.depth
      if (registered.get(depth) !== entry) return
      registered.delete(depth)
      // Only the newest entry can be popped safely; one with something
      // still open above it is left for the pop above to take with it.
      if (depthOf(history.state) === depth) popEntry()
    }
  }

  /** The popstate listener: run what was popped, skip spent entries. */
  function onPop(state) {
    const landed = depthOf(state)
    if (pendingPops > 0) {
      // One of ours: the entries above the landing point are spent by
      // definition, so they are dropped without closing anything.
      pendingPops -= 1
      for (const [depth, entry] of registered) {
        if (depth > landed) {
          registered.delete(depth)
          layers.delete(entry)
        }
      }
      if (pendingPops === 0) {
        // A layout change can release a whole branch in one render.
        // Unwind its spent parents before registering a new destination.
        if (landed > 0 && !registered.has(landed)) {
          popEntry()
          return
        }
        if (pendingHash !== null) {
          replaceHash(pendingHash)
          pendingHash = null
        }
        registerPending()
        if (afterLayers && !registered.size) {
          const action = afterLayers
          afterLayers = null
          action()
        }
      }
      return
    }
    if (!enabled || !registered.size) return
    let ran = false
    let refused = null
    for (const depth of [...registered.keys()].sort((a, b) => b - a)) {
      if (depth <= landed) continue
      const entry = registered.get(depth)
      if (!entry) continue
      registered.delete(depth)
      layers.delete(entry)
      if (!ran) {
        ran = true
        if (entry.handler() === false) refused = entry
      }
    }
    // It stayed open (a form with unsaved words), so it answers the next
    // press too, instead of what lies behind it.
    if (refused && !refused.released) {
      refused.depth = null
      layers.add(refused)
      registerPending()
    }
    // Only spent entries were popped: one back press is one visible step,
    // so walk down to the entry the user is actually on.
    if (!ran && landed > 0) popEntry()
  }

  return { push, onPop, setEnabled, replaceHash, afterBackLayers }
}
