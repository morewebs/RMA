// One clock for the moving frame and its contents. A frame can change aspect
// ratio, but text, icons and hit targets inside it should keep their shape.
const travel = 'cubic-bezier(.26,.55,.16,1)'
const trajectory = 'cubic-bezier(.28,.12,.18,1)'
const dock = 370
const lift = 320
const unfold = 290
const origins = new WeakMap()

export function motionAllowed() {
  return !document.documentElement.hasAttribute('data-reduce-motion')
    && !window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
    && typeof Element.prototype.animate === 'function'
}

// CSS gates react to preference changes on their own. Scripted animations
// need the same live stop, including during a long pane or window handoff.
const running = new Set()
let stopWatching
export function animateMotion(node, frames, options) {
  const animation = node.animate(frames, options)
  if (!running.size) {
    const media = window.matchMedia('(prefers-reduced-motion: reduce)')
    const check = () => {
      if (!motionAllowed()) for (const active of running) active.cancel()
    }
    const observer = new MutationObserver(check)
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-reduce-motion'] })
    media.addEventListener('change', check)
    stopWatching = () => {
      observer.disconnect()
      media.removeEventListener('change', check)
    }
  }
  running.add(animation)
  const release = () => {
    running.delete(animation)
    if (!running.size) stopWatching()
  }
  animation.finished.then(release, release)
  return animation
}

function move(node, frames, duration, delay = 0, easing = travel) {
  return animateMotion(node, frames, { duration, delay, easing, fill: 'backwards', id: 'workspace-move' })
}

function reshape(node, contents, from, to, duration) {
  const x = from.left - to.left + (from.width - to.width) / 2
  const y = from.top - to.top + (from.height - to.height) / 2
  const sx = from.width / to.width
  const sy = from.height / to.height
  const motion = move(node, [
    { transform: `translate(${x}px, ${y}px) scale(${sx}, ${sy})` },
    { transform: 'translate(0px, 0px) scale(1, 1)' },
  ], duration)
  if (sx !== 1 || sy !== 1) {
    // Sample the reciprocal, not just its endpoints: halfway through 2x -> 1x,
    // compensation is 2/3, not 3/4. All layers run on the compositor.
    const counter = Array.from({ length: 25 }, (_, index) => {
      const t = index / 24
      return { scale: `${1 / (sx + (1 - sx) * t)} ${1 / (sy + (1 - sy) * t)}` }
    })
    for (const child of contents) move(child, counter, duration)
  }
  return motion
}

function skipEntrance(node) {
  for (const animation of node?.getAnimations() ?? []) {
    if (['ui-settle', 'route-enter', 'route-thread'].includes(animation.animationName)) animation.cancel()
  }
}

// NewChat and ChatView mount on opposite sides of a keyed view boundary.
// Pass only geometry across it, scoped to the pane that created the session.
const host = box => box.closest('.split-body') ?? document

export function rememberComposer(box, id) {
  if (!box?.isConnected || !motionAllowed()) return
  const rect = box.getBoundingClientRect()
  if (!rect.width || !rect.height) return
  const field = box.querySelector('textarea')?.getBoundingClientRect() ?? rect
  origins.set(host(box), { id, rect, field, at: performance.now() })
}

// 0: the draft separates from its controls. 90: the new header and input
// resolve. 320: the message lands. 370: the toolbar docks below the thread.
export function dockComposer(box, id) {
  if (!box) return null
  const scope = host(box)
  const source = origins.get(scope)
  if (!source || source.id !== id) return null
  origins.delete(scope)
  if (!motionAllowed() || performance.now() - source.at > dock) return null
  const target = box.getBoundingClientRect()
  if (!target.width || !target.height) return null
  skipEntrance(box.closest('.workspace-pane-view'))
  const chat = box.closest('.chatview')
  // Cancel once. Gating this entrance on data-docking would replay it
  // when the toolbar finishes moving, displacing the already landed prompt.
  skipEntrance(chat.querySelector('.cv-scroll'))
  const header = chat.querySelector('.ch')
  const field = box.querySelector('textarea')
  const controls = box.querySelectorAll('.cv-foot > *, textarea')
  const docking = reshape(box, controls, source.rect, target, dock)
  if (field) move(field, [{ opacity: 0 }, { opacity: 1 }], 190, 90)
  if (header) move(header, [{ opacity: 0, translate: '0 -12px' }, { opacity: 1, translate: '0 0' }], 230, 90)
  // The status can mount before or after the message. Reveal it only once
  // the message has cleared its row, including in a narrow phone viewport.
  chat.dataset.docking = ''
  const finish = () => { delete chat.dataset.docking }
  docking.finished.then(finish, finish)
  return { id, field: source.field, at: performance.now() }
}

// The first user event can arrive after the chat opens. Never invent a
// message while waiting, or replay the launch for a late network response.
export function liftPrompt(thread, source) {
  if (!thread || !source || !motionAllowed()) return
  const elapsed = performance.now() - source.at
  const bubble = thread.querySelector('.cv-user')
  if (!bubble || elapsed >= lift / 2) return
  const rect = bubble.getBoundingClientRect()
  const viewport = thread.parentElement.getBoundingClientRect()
  if (rect.top < viewport.top || rect.bottom > viewport.bottom) return
  const text = bubble.querySelector('.pv')?.getBoundingClientRect() ?? rect
  // The hover actions hang below the message. Include them when limiting
  // travel so follow-latest never scrolls to an animated overflow edge.
  const bottom = bubble.querySelector('.cv-user-actions')?.getBoundingClientRect().bottom ?? rect.bottom
  const x = Math.max(viewport.left - rect.left, Math.min(source.field.left - text.left, viewport.right - rect.right))
  const y = Math.max(0, Math.min(source.field.top - text.top, viewport.bottom - bottom))
  const arc = Math.min(y, Math.abs(x)) * 0.18
  move(bubble, [
    { translate: `${x}px ${y}px`, backgroundColor: 'transparent', zIndex: 3 },
    { translate: `${x * 0.5}px ${y * 0.5 - arc}px` },
    { translate: '0 0', zIndex: 3 },
  ], Math.max(230, lift - elapsed), 0, trajectory)
}

const paneNodes = area => area.querySelectorAll(':scope > .split-pane:not([inert])')
const composerIn = pane => pane.querySelector('.newchat .nc-box, .chatview:not([data-docking]) .cv-box')
const controlsIn = box => box.querySelectorAll('.cv-foot > *, .nc-foot > *, textarea')
const changed = (from, to) => from.width && from.height && to.width && to.height &&
  ['left', 'top', 'width', 'height'].some(key => Math.abs(from[key] - to[key]) >= 0.5)

export function paneSnapshot(area) {
  if (!motionAllowed()) return null
  const snapshot = new Map()
  for (const pane of paneNodes(area)) {
    snapshot.set(pane, pane.getBoundingClientRect())
    const box = composerIn(pane)
    if (box) snapshot.set(box, box.getBoundingClientRect())
  }
  return { snapshot, maximized: !!area.querySelector(':scope > .is-maximized') }
}

export function movePanes(area, { snapshot: previous, maximized }) {
  const panes = paneNodes(area)
  // Snapshot before canceling so reversing a maximize starts exactly where
  // the frame is now. Never cancel an animation inside the actual chat.
  for (const pane of panes) {
    const box = composerIn(pane)
    const nodes = [pane, ...pane.querySelectorAll('.nc-above, .nc-under, .nc-welcome')]
    if (box) nodes.push(box, ...controlsIn(box))
    for (const node of nodes) {
      for (const animation of node.getAnimations()) {
        if (animation.id === 'workspace-move') animation.cancel()
      }
    }
  }
  // Keep the neighbours painted underneath the expanding pane for the
  // first beat. React makes them inert immediately, even on a reversal.
  for (const pane of area.querySelectorAll(':scope > .split-pane[inert]')) {
    if (previous.has(pane)) move(pane, [
      { display: 'flex', opacity: 1 }, { display: 'flex', opacity: 0 },
    ], 120)
  }
  const targets = Array.from(panes, pane => [pane, pane.getBoundingClientRect()])
  const boxes = []
  for (const [pane, to] of targets) {
    const from = previous.get(pane)
    if (!from) {
      skipEntrance(pane.querySelector('.workspace-pane-view'))
      // The neighbouring frame clears the new toolbar before it resolves.
      move(pane, [{ opacity: 0 }, { opacity: 1 }], 150, maximized ? 0 : 140)
      continue
    }
    if (!changed(from, to)) continue
    // Let the size-contained body rewrap at the visible width. Inverting a
    // scale on the final-size transcript would crop both edges during zoom.
    move(pane, [{
      translate: `${from.left - to.left}px ${from.top - to.top}px`,
      width: `${from.width}px`, height: `${from.height}px`,
    }, {
      translate: '0 0', width: `${to.width}px`, height: `${to.height}px`,
    }], unfold)
    const box = composerIn(pane)
    if (previous.has(box)) boxes.push(box)
    // A shrinking pane uncovers its new neighbour, regardless of DOM order.
    if (pane.classList.contains('is-maximized') || from.width * from.height > to.width * to.height) {
      move(pane, [{ zIndex: 2 }, { zIndex: 2 }], unfold)
    }
  }
  // Container queries switch toolbar layout immediately. Measure inside
  // the inverted frame so the box stays attached to the same moving edges.
  const bounds = boxes.map(box => box.getBoundingClientRect())
  boxes.forEach((box, i) => {
    const from = previous.get(box)
    const to = bounds[i]
    if (!changed(from, to)) return
    reshape(box, controlsIn(box), from, to, unfold)
    // Carry the destination row above the field and the auth and preset
    // rows below it with the field, instead of letting them cross its path.
    const home = box.closest('.newchat')
    if (!home) return
    const split = area.classList.contains('is-split')
    const topDelta = from.top - to.top
    const bottomDelta = from.bottom - to.bottom
    const above = home.querySelector('.nc-above')
    const under = home.querySelector('.nc-under')
    const welcome = home.querySelector('.nc-welcome')
    if (above) move(above, [
      { translate: `0 ${topDelta}px`, opacity: 0 }, { translate: '0 0', opacity: 1 },
    ], unfold)
    if (under) move(under, [
      { translate: `0 ${bottomDelta}px`, opacity: 0 }, { translate: '0 0', opacity: 1 },
    ], unfold)
    if (welcome && split && topDelta < 0) move(welcome, [
      { translate: '0 -76px' }, { translate: '0 0' },
    ], unfold)
  })
  for (const divider of area.querySelectorAll(':scope > .split-divider')) {
    move(divider, [{ opacity: 0 }, { opacity: 1 }], 110, 160)
  }
}
