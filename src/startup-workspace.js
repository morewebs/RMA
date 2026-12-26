// The startup screen in the page itself (workspace-boot.html). It is drawn
// before React and stays the same element until the app is ready, so nothing
// in it starts over when React takes the page.
import { SKELETON_AFTER_MS, SKELETON_FADE_MS, startupDelayRemaining } from './startup-timing.js'

let holds = 0
let timer = null

const screen = () => globalThis.document?.getElementById('ui-recovery') ?? null

/** Where a waiting screen puts its words, or null on a page without one. */
export const startupSlot = () => screen()?.querySelector('[data-startup-status]') ?? null

/** Whether the startup screen is on the page, over the app or fading off it. */
export const startupShown = () => Boolean(screen()?.matches('[data-workspace-pending], [data-workspace-leaving]'))

const still = () => document.documentElement.hasAttribute('data-reduce-motion')
  || matchMedia('(prefers-reduced-motion: reduce)').matches

// The app's own entrances slide and dim what the skeleton already holds in
// place. They end before the first paint, so the app is found standing still.
function settleArrival() {
  for (const animation of document.getElementById('root')?.getAnimations({ subtree: true }) ?? []) {
    if (animation.animationName && animation.effect?.getComputedTiming().endTime !== Infinity) animation.finish()
  }
}

// Bots asks for its list only once it is on the page, and shows other rows and
// no conversation until the answer. The startup screen already holds the right
// ones, so it stays for that answer, but never long.
const LIST_WAIT_MS = 1000
function unread() {
  if (document.documentElement.dataset.bootPane !== 'bots') return false
  const bots = document.querySelector('#root .bots-view')
  return Boolean(bots) && (!bots.firstElementChild
    || Boolean(document.querySelector('#root .bp-rows[aria-busy], #root .bp-stage [data-skeleton]')))
}

function leave(el) {
  delete el.dataset.workspacePending
  settleArrival()
  if (still()) return
  // Before the first bar has shown, none may.
  el.dataset.workspaceLeaving = startupDelayRemaining(SKELETON_AFTER_MS) > 0 ? 'quick' : ''
  timer = setTimeout(() => { delete el.dataset.workspaceLeaving }, SKELETON_FADE_MS + 50)
}

/** Keeps the startup screen over the app. Call the answer when it is ready. */
export function holdStartup() {
  const el = screen()
  if (!el) return () => {}
  holds += 1
  clearTimeout(timer)
  delete el.dataset.workspaceLeaving
  el.dataset.workspacePending = ''
  // The app's own copy of the font, ready before the app is shown.
  for (const weight of [400, 500, 600]) document.fonts?.load(`${weight} 13px Inter`).catch(() => {})
  let held = true
  return () => {
    if (!held) return
    held = false
    holds -= 1
    // One waiting screen can hand over to the next.
    if (holds > 0) return
    const end = performance.now() + LIST_WAIT_MS
    const look = () => {
      if (holds > 0) return
      if (unread() && performance.now() < end) requestAnimationFrame(look)
      else leave(el)
    }
    // After this commit, when what replaces the waiting screen is in the page.
    queueMicrotask(look)
  }
}
