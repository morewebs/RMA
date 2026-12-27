// While a back gesture is under way, the surface it would close gives way a
// little, and goes back if the person changes their mind. The surfaces say
// themselves when they are there; the newest is the one Back closes.

/** `lean(amount)` from 0 to 1, `rest()` back in place, as each surface moves. */
export function createBackPreview(wait = (run) => setTimeout(run, 300)) {
  const surfaces = []
  let current = null

  return {
    add(surface) {
      surfaces.push(surface)
      return () => {
        const at = surfaces.indexOf(surface)
        if (at >= 0) surfaces.splice(at, 1)
        if (current === surface) current = null
      }
    },
    start() { current = surfaces.at(-1) ?? null },
    move(progress) { current?.lean(Math.max(0, Math.min(1, progress))) },
    cancel() {
      current?.rest()
      current = null
    },
    /** The page's history closes it next. One that stays open goes back. */
    done() {
      const mine = current
      current = null
      if (mine) wait(() => { if (surfaces.includes(mine)) mine.rest() })
    },
  }
}

export const backPreview = createBackPreview()
