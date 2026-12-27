import { backPreview } from './back-preview.js'
import { createMover } from './mover.js'

// How far a back gesture pulls a surface before it is let go.
const LEAN = 0.16

/**
 * What a sheet and a page share: a panel React owns, a dim layer in front of
 * whatever is behind it, one value from 0 (gone) to 1 (in place), and an exit
 * that outlives the panel.
 *
 * `paint(panel, scrim)` answers the mover's paint. `close` asks the owner to
 * take the panel away; an owner that keeps it (a save is running) gets it back
 * in place.
 */
export function createSurface({ panel, close, physics, paint, mark, scrimClass, scrimParent = 'before', onRest }) {
  const scrim = document.createElement('div')
  scrim.className = scrimClass
  scrim.setAttribute('aria-hidden', 'true')
  if (scrimParent === 'before') panel.before(scrim)
  panel.dataset[mark] = ''

  let speed = 0
  let held = false
  let gone = false
  const mover = createMover({
    physics,
    paint: paint(panel, scrim),
    onRest(value) {
      // At rest a transform would hold every fixed thing inside the panel.
      if (value === 1) panel.style.transform = ''
      onRest?.(value)
    },
  })
  mover.set(0)
  mover.to(1)

  const forget = backPreview.add({
    lean(amount) {
      if (gone) return
      held = true
      mover.set(1 - amount * LEAN)
    },
    rest() {
      held = false
      if (!gone) mover.to(1)
    },
  })

  const ask = (velocity = 0) => {
    speed = velocity
    close()
    requestAnimationFrame(() => requestAnimationFrame(() => {
      speed = 0
      if (!gone && !held) mover.to(1)
    }))
  }

  // The owner has decided the panel is gone, so a copy of it leaves. It takes
  // no taps: what is underneath answers from the first frame.
  const leave = (certain) => {
    if (gone) return
    gone = true
    forget()
    const from = mover.value
    const copy = panel.cloneNode(true)
    const shade = scrim.cloneNode(false)
    const parent = panel.parentElement
    const shell = parent && parent !== document.body && parent.className
      ? parent.cloneNode(false)
      : document.createElement('div')
    for (const node of [shell, copy, ...copy.querySelectorAll('[id]')]) node.removeAttribute('id')
    shell.setAttribute('aria-hidden', 'true')
    shell.inert = true
    shell.dataset.leaving = ''
    shell.append(shade, copy)
    document.body.append(shell)
    const before = panel.querySelectorAll('*')
    const after = copy.querySelectorAll('*')
    before.forEach((node, i) => { if (node.scrollTop) after[i].scrollTop = node.scrollTop })
    copy.scrollTop = panel.scrollTop
    const exit = createMover({ physics, paint: paint(copy, shade), onRest: () => shell.remove() })
    exit.set(from)
    exit.to(0, speed)
    if (certain) {
      panel.style.visibility = 'hidden'
      scrim.style.visibility = 'hidden'
    } else {
      // Development runs every effect twice; a panel still there has not left.
      queueMicrotask(() => { if (panel.isConnected) { exit.clear(); shell.remove() } })
    }
  }

  return {
    mover,
    scrim,
    ask,
    get gone() { return gone },
    /** A finger has it: nothing else may put it back. */
    hold(on) { held = on },
    /** The owner keeps the panel a moment longer, but it leaves now. */
    depart: () => leave(true),
    detach() {
      if (panel.isConnected) leave(false)
      gone = true
      forget()
      mover.clear()
      scrim.remove()
      panel.style.visibility = ''
      delete panel.dataset[mark]
    },
  }
}
