import { flushSync } from 'react-dom'
import { animateMotion, motionAllowed } from './workspace-motion.js'

const openCurve = 'cubic-bezier(.22,.72,.18,1)'
const travelCurve = 'cubic-bezier(.25,.45,.15,1)'
const timing = { search: 315, dialog: 225, track: 235, reflow: 280, list: 180 }
const listCurve = 'cubic-bezier(0.2, 0.65, 0.3, 1)'

// A picker may have been flipped or clamped to the viewport. Keep the
// opening edge next to the actual trigger, without scaling the measured box.
export function menuEdge(menu, trigger, fallbackY) {
  const y = trigger ? trigger.top + trigger.height / 2 : fallbackY
  const above = y > menu.offsetTop + menu.offsetHeight / 2
  menu.dataset.edge = above ? 'bottom' : 'top'
}

// Only rail search borrows its trigger's geometry. Workspace windows
// have their own centered transition in view-popup.css.
export function openSurface(panel, opener) {
  if (!panel || !panel.matches('.kb-palette, .dv-modal, .kb-sheet') || !motionAllowed()) return
  const box = panel.getBoundingClientRect()
  if (!box.width || !box.height) return
  const search = panel.matches('.kb-palette')
  if (search && !panel.hasAttribute('data-from-rail')) return
  const button = search && opener?.closest('.sb-search-launch')
  const origin = button && button.getBoundingClientRect()
  if (!origin?.width) {
    return animateMotion(panel, [
      { opacity: 0, translate: '0 14px', clipPath: 'inset(8% 4% round 18px)' },
      { opacity: 1, translate: '0 0', clipPath: 'inset(-72px round 14px)' },
    ], { id: 'surface-dialog', duration: timing.dialog, easing: openCurve })
  }
  const w = Math.min(origin.width, box.width)
  const h = Math.min(origin.height, box.height)
  const top = Math.max(0, (64 - h) / 2)
  const dx = origin.left - box.left
  const dy = origin.top - box.top - top
  const crop = `inset(${top}px ${box.width - w}px ${box.height - h - top}px 0 round 9px)`
  return animateMotion(panel, [
    { translate: `${dx}px ${dy}px`, clipPath: crop, opacity: 0.35 },
    { translate: `${dx * 0.32}px ${dy * 0.26}px`, opacity: 1, offset: 0.55,
      clipPath: `inset(0 6% ${Math.max(0, box.height - 86)}px 0 round 14px)` },
    { translate: '0 0', clipPath: 'inset(-72px round 14px)', opacity: 1 },
  ], { id: 'surface-open', duration: timing.search, easing: travelCurve })
}

// Only the dismissing surface gets a snapshot. The live document underneath
// can accept the next click while the pixels of the old window recede.
export function dismissSurface(event, close) {
  const panel = event.currentTarget.closest('.vp-backdrop, .kb-backdrop')
  if (panel?.firstElementChild?.hasAttribute('data-phone-screen')) return close()
  if (!event.detail || !panel || !document.startViewTransition || !motionAllowed()) return close()
  panel.style.viewTransitionName = 'surface-scrim'
  panel.firstElementChild.style.viewTransitionName = 'surface-panel'
  const root = document.documentElement
  root.style.viewTransitionName = 'none'
  const transition = document.startViewTransition(() => flushSync(close))
  transition.finished.finally(() => root.style.removeProperty('view-transition-name'))
}

const tracks = '.sb-list, .stg-nav, .stg-subnav, .kb-scopes, .op-tabs, .op-pills, .tf-pills, .bt-tabs, .bt-seg, .bs-tabs, .bs-seg, .pg-tabs, .am-tabs, .teams-tabs, .skills-plugins-head nav'
const selected = 'button:is([aria-selected="true"], [aria-pressed="true"], [aria-checked="true"], [aria-current])'

// Capture before React updates the selection. The accent travels between
// choices, while the hit targets, their text and keyboard focus never move.
export function followSelection(event) {
  if (!event.detail) return
  const button = event.target.closest('button')
  const group = button?.closest(tracks)
  if (!group || !event.currentTarget.contains(group) || !motionAllowed()) return
  const rail = group.matches('.sb-list')
  if (rail && !button.matches('.chat-row, .sb-tool-tile, .sb-plugin-row')) return
  const prior = group.querySelector(rail ? '.chat-row.active, .sb-tool-tile[aria-current], .sb-plugin-row.active' : selected)
  if (!prior || prior === button) return
  // Skills and Plugins share a header but have separate error boundaries.
  const catalog = group.matches('.skills-plugins-head nav') && group.closest('.workspace-pane-view')?.parentElement
  const start = prior.getBoundingClientRect()
  const vertical = group.matches('.stg-nav, .sb-list')
  const transform = getComputedStyle(prior, '::before').transform
  const matrix = new DOMMatrix(transform === 'none' ? undefined : transform)
  requestAnimationFrame(() => {
    const next = catalog ? catalog.querySelector('.skills-plugins-head button[aria-current]') : button
    if (!next?.isConnected || !next.matches(selected) || !motionAllowed()) return
    const end = next.getBoundingClientRect()
    if (!end.width || !start.width) return
    const x = start.left - end.left + matrix.e + (vertical ? 0 : (start.width - end.width) / 2)
    const y = start.top - end.top + matrix.f + (vertical ? (start.height - end.height) / 2 : 0)
    const line = group.matches('.kb-scopes, .am-tabs, .bt-tabs, .bs-tabs, .teams-tabs, .skills-plugins-head nav')
    const ratio = line ? start.width / end.width : 1
    const stretch = line ? Math.max(ratio, 1) * 1.15 : Math.min(3, 1 + Math.hypot(x, y) / 90)
    animateMotion(next, [
      { transform: `translate(${x}px, ${y}px) scaleX(${ratio})` },
      { transform: `translate(${x / 2}px, ${y / 2}px) ${vertical ? 'scaleY' : 'scaleX'}(${stretch})` },
      { transform: 'translate(0, 0)' },
    ], { pseudoElement: '::before', id: 'selection-travel', duration: timing.track, easing: travelCurve })
  })
}

// A card or pinned chat keeps its identity across parent changes. Capture
// only the level being rearranged so a project's children don't move twice.
const rows = {
  board: ['[data-board-card]', node => node.dataset.boardCard],
  project: ['[data-project-id]', node => node.dataset.projectId],
  // The headings between the rows go with them, or the rows would slide over one.
  chat: ['.chat-item, .project-head, .section-title, .sb-more', node =>
    node.querySelector('[data-chat-row]')?.dataset.chatRow
      ?? `${node.classList[node.matches('.section-title') ? 1 : 0]}:${node.closest('.project')?.dataset.projectId ?? node.closest('.project')?.dataset.app ?? ''}`],
}

export function rowPositions(root, kind) {
  if (!root || !motionAllowed()) return null
  const [selector, key] = rows[kind]
  const origins = new Map(Array.from(root.querySelectorAll(selector), node => [key(node), node.getBoundingClientRect()]))
  return { kind, origins }
}

export function settleRows(root, snapshot) {
  if (!snapshot || !root || !motionAllowed()) return
  const { kind, origins } = snapshot
  const [selector, key] = rows[kind]
  const nodes = [...root.querySelectorAll(selector)]
  const id = `${kind}-reflow`
  for (const node of nodes) {
    for (const a of node.getAnimations()) if (a.id === id) a.cancel()
  }
  const targets = nodes.map(node => node.getBoundingClientRect())
  nodes.forEach((node, i) => {
    const prior = origins.get(key(node))
    const end = targets[i]
    if (!prior?.width || !end.width) return
    const x = prior.left - end.left
    const y = prior.top - end.top
    if (!x && !y) return
    const arc = Math.min(25, Math.abs(x) * 0.1)
    animateMotion(node, [
      { translate: `${x}px ${y}px`, zIndex: x ? 2 : 1 },
      { translate: `${x / 2}px ${y / 2 - arc}px` },
      { translate: '0 0', zIndex: x ? 2 : 1 },
    ], kind === 'board' ? { id, duration: timing.reflow, easing: travelCurve } : { id, duration: timing.list, easing: listCurve })
  })
}
