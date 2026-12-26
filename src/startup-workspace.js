// The startup screen in the page itself (workspace-boot.html). It is drawn
// before React and stays the same element until the app is ready, so nothing
// in it starts over when React takes the page.
import { SKELETON_AFTER_MS, SKELETON_FADE_MS, startupDelayRemaining } from './startup-timing.js'

let holds = 0
let timer = null

const screen = () => globalThis.document?.getElementById('ui-recovery') ?? null

/** Where a waiting screen puts its words, or null on a page without one. */
export const startupSlot = () => screen()?.querySelector('[data-startup-status]') ?? null

const still = () => document.documentElement.hasAttribute('data-reduce-motion')
  || matchMedia('(prefers-reduced-motion: reduce)').matches

// The app's own entrances slide and dim what the skeleton already holds in
// place. They end before the first paint, so the app is found standing still.
function settleArrival() {
  for (const animation of document.getElementById('root')?.getAnimations({ subtree: true }) ?? []) {
    if (animation.animationName && animation.effect?.getComputedTiming().endTime !== Infinity) animation.finish()
  }
}

/** Keeps the startup screen over the app. Call the answer when it is ready. */
export function holdStartup() {
  const el = screen()
  if (!el) return () => {}
  holds += 1
  clearTimeout(timer)
  delete el.dataset.workspaceLeaving
  el.dataset.workspacePending = ''
  let held = true
  return () => {
    if (!held) return
    held = false
    holds -= 1
    // One waiting screen can hand over to the next.
    if (holds > 0) return
    delete el.dataset.workspacePending
    // After this commit, when what replaces the waiting screen is in the page.
    queueMicrotask(settleArrival)
    // Nothing was shown yet, or nothing may move: just the app.
    if (startupDelayRemaining(SKELETON_AFTER_MS) > 0 || still()) return
    el.dataset.workspaceLeaving = ''
    timer = setTimeout(() => { delete el.dataset.workspaceLeaving }, SKELETON_FADE_MS + 50)
  }
}
