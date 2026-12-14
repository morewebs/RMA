import { useEffect, useRef } from 'react'
import { flushSync } from 'react-dom'
import { moveSidebarShortcut } from './sidebar-tools.js'

const DRAG_THRESHOLD = 4
const SCROLL_EDGE = 36
const SCROLL_SPEED = 14
const REORDER_MOTION = { id: 'sidebar-shortcut-reorder', duration: 225, easing: 'cubic-bezier(0.2, 0.65, 0.3, 1)' }

function motionAllowed() {
  return !document.documentElement.hasAttribute('data-reduce-motion') &&
    !window.matchMedia('(prefers-reduced-motion: reduce)').matches
}

function stopSlide(row) {
  row.getAnimations().find(animation => animation.id === REORDER_MOTION.id)?.cancel()
}

function slide(row, offset, animate, from) {
  const translate = offset ? `0 ${offset}px` : ''
  if (from === undefined && row.style.translate === translate) return

  const start = from ?? (animate ? parseFloat(getComputedStyle(row).translate.split(' ')[1]) || 0 : 0)
  stopSlide(row)
  row.style.translate = translate
  if (animate && Math.abs(start - offset) >= 0.5) {
    return row.animate([{ translate: `0 ${start}px` }, { translate: `0 ${offset}px` }], REORDER_MOTION)
  }
}

export function useSidebarShortcutDrag(order, shown, commit) {
  const active = useRef(null)
  const skipClick = useRef(false)
  useEffect(() => () => cancelAnimationFrame(active.current?.frame), [])

  function update(drag) {
    const top = drag.list.getBoundingClientRect().top + drag.list.clientTop
    const { origin, slots } = drag
    const center = drag.y - top - drag.grab + origin.height / 2
    const first = slots[shown[0]].center
    const last = slots[shown.at(-1)].center
    const clamped = Math.max(first, Math.min(last, center))
    drag.row.style.translate = `0 ${clamped - origin.center}px`

    // Compare with the resting slots, never with the animated rows.
    const target = clamped < origin.center
      ? shown.find(id => slots[id].center >= clamped)
      : shown.findLast(id => slots[id].center <= clamped)
    if (target === drag.target) return

    drag.target = target
    const projected = moveSidebarShortcut(drag.rows, shown, drag.id, target)
    let cursor = slots[drag.rows[0]].top
    for (const id of projected) {
      const slot = slots[id]
      if (id !== drag.id) slide(slot.row, cursor - slot.top, motionAllowed())
      cursor += slot.height
    }
  }

  function frame(drag) {
    if (active.current !== drag) return
    if (drag.panel) {
      const bounds = drag.panel.getBoundingClientRect()
      const edge = Math.min(SCROLL_EDGE, bounds.height / 2)
      const step = drag.y < bounds.top + edge ? (drag.y - bounds.top - edge) / edge
        : drag.y > bounds.bottom - edge ? (drag.y - bounds.bottom + edge) / edge : 0
      if (step) drag.panel.scrollTop += Math.max(-1, Math.min(1, step)) * SCROLL_SPEED
    }
    update(drag)
    drag.frame = requestAnimationFrame(() => frame(drag))
  }

  function start(event, id) {
    if (!event.isPrimary || event.button !== 0 || active.current) return
    skipClick.current = false
    const grip = event.currentTarget
    const row = grip.closest('[data-shortcut]')
    const list = row.parentElement
    const slots = Object.fromEntries(Array.from(list.children, node => {
      const top = node.offsetTop
      const height = node.offsetHeight
      return [node.dataset.shortcut, { row: node, top, height, center: top + height / 2 }]
    }))
    active.current = {
      id, grip, list, row, slots, rows: Object.keys(slots), origin: slots[id], target: id,
      panel: list.closest('.stg-panel'),
      pointer: event.pointerId, startY: event.clientY, y: event.clientY,
      grab: event.clientY - row.getBoundingClientRect().top,
      started: false, frame: 0,
    }
    grip.setPointerCapture(event.pointerId)
  }

  function move(event) {
    const drag = active.current
    if (!drag || drag.pointer !== event.pointerId) return
    drag.y = event.clientY
    if (drag.started || Math.abs(drag.y - drag.startY) < DRAG_THRESHOLD) return
    drag.started = true
    stopSlide(drag.row)
    drag.row.dataset.shortcutLifted = ''
    frame(drag)
  }

  function finish(pointer, cancelled) {
    const drag = active.current
    if (!drag || drag.pointer !== pointer) return
    active.current = null
    if (!drag.started) return

    cancelAnimationFrame(drag.frame)
    skipClick.current = true
    const positions = Object.values(drag.slots).map(({ row }) => [row, row.getBoundingClientRect().top])
    const next = moveSidebarShortcut(order, shown, drag.id, drag.target)
    flushSync(() => {
      for (const [row] of positions) {
        stopSlide(row)
        row.style.removeProperty('translate')
      }
      if (!cancelled && next !== order) commit(next, drag.id)
    })
    const animate = motionAllowed()
    let landing
    for (const [row, before] of positions) {
      if (!animate) break
      const animation = slide(row, 0, true, before - row.getBoundingClientRect().top)
      if (row === drag.row) landing = animation
    }
    const clearLift = () => {
      if (active.current?.row !== drag.row || !active.current.started) delete drag.row.dataset.shortcutLifted
    }
    if (landing) landing.finished.then(clearLift, clearLift)
    else clearLift()
  }

  return {
    start,
    cancel: () => {
      const drag = active.current
      if (drag) finish(drag.pointer, true)
    },
    skipClick,
    events: {
      onPointerMove: move,
      onPointerUp: (event) => {
        const drag = active.current
        if (drag?.started && drag.pointer === event.pointerId) {
          drag.y = event.clientY
          update(drag)
        }
        finish(event.pointerId, false)
      },
      onPointerCancel: (event) => finish(event.pointerId, true),
      onLostPointerCapture: (event) => finish(event.pointerId, true),
      onKeyDownCapture: (event) => {
        if (event.key !== 'Escape' || !active.current?.started) return
        event.preventDefault()
        event.stopPropagation()
        finish(active.current.pointer, true)
      },
    },
  }
}
