// The looks on offer: the built-in ones, then the person's own files. A file of
// theirs wins over a built-in one with the same id.

import { parseLook } from './format.js'

export function createLooks(bundledFiles) {
  const read = (files) => new Map(files.map(parseLook).filter(Boolean).map((look) => [look.id, look]))
  const bundled = read(bundledFiles)
  let own = new Map()
  const listeners = new Set()

  return {
    find: (id) => own.get(id) ?? bundled.get(id) ?? null,
    /** Built-in ids in their own order, then every other file by id. */
    ids: () => [...bundled.keys(), ...[...own.keys()].filter((id) => !bundled.has(id)).sort()],
    /** Listeners hear of it only when the set of ids changes. */
    setOwn(files) {
      const next = read(files)
      const same = next.size === own.size && [...next.keys()].every((id) => own.has(id))
      own = next
      if (!same) for (const fn of [...listeners]) fn()
    },
    subscribe(fn) {
      listeners.add(fn)
      return () => listeners.delete(fn)
    },
  }
}
