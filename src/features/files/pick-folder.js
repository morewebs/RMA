// The folders of a machine for the folder picker, asked of its files: so what
// can be chosen is what a copy can reach.

import { joinPath, nameOf, parentOf } from './paths.js'
import { sortRows } from './rows.js'

const DISKS = 'disks'

export function folderPicker(client) {
  let places = null
  return {
    async fsDirs(path, { signal } = {}) {
      places ??= await client.places({ signal })
      const home = places.find((place) => place.kind === 'home')?.path ?? places[0]?.path
      const disks = places.filter((place) => place.kind === 'disk')
      if (path === DISKS) return { path: null, home, parent: null, dirs: disks.map((disk) => ({ name: disk.name || nameOf(disk.path), path: disk.path })) }
      const { path: here, entries } = await client.list(path ?? home, { signal })
      return {
        path: here,
        home,
        parent: parentOf(here) ?? (disks.length > 1 ? DISKS : null),
        dirs: sortRows(entries.filter((entry) => entry.folder && !entry.hidden)).map(({ name }) => ({ name, path: joinPath(here, name) })),
      }
    },
  }
}
