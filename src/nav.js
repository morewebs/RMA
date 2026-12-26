// The shell's view state - where the user is in the back stack, and where in
// it. Every rule takes the state the shell holds now and returns the next one,
// and the very object it was given when nothing changed, so a beat cannot
// re-render the shell mid-stream. Pure, so the rules are tested without a
// render.

/// Open a view as the next step. The steps ahead of it go, as in a browser.
export function openStep(nav, view) {
  if (nav.history[nav.hIndex] === view) return nav
  const history = [...nav.history.slice(0, nav.hIndex + 1), view]
  return { history, hIndex: history.length - 1 }
}

/// What a new session list may do to the view: take out the steps whose chat is
/// gone and, once, open the chat the address named at start (`seed`). It works
/// on the state the shell holds now, so whatever the person opened in the same
/// moment stands.
export function reconcileNav(nav, { gone = null, seed = null } = {}) {
  const pruned = pruneNav(nav, gone)
  const next = pruned.history.length ? pruned : { history: ['new'], hIndex: 0 }
  return seed ? openStep(next, seed) : next
}

/// Take the steps whose chat is known gone out of the history. A chat the
/// console has not heard of yet is not gone - the first beat after a
/// reconnect is empty, and treating that as a deletion would wipe the back
/// stack on every reconnect - so the caller names the gone ones and nothing
/// else is touched. The user keeps standing on the same view when it
/// survived, and on the nearest remaining step before it when it did not.
/// Returns the object it was given when there was nothing to prune, so a
/// beat cannot re-render the shell by rebuilding the same history.
export function pruneNav(nav, gone) {
  if (!gone || gone.size === 0) return nav
  const history = nav?.history ?? []
  if (!history.some((view) => gone.has(view))) return nav
  let hIndex = 0
  const kept = []
  for (let i = 0; i < history.length; i += 1) {
    if (gone.has(history[i])) continue
    if (i <= (nav.hIndex ?? 0)) hIndex = kept.length
    kept.push(history[i])
  }
  return { history: kept, hIndex: Math.min(hIndex, Math.max(kept.length - 1, 0)) }
}
