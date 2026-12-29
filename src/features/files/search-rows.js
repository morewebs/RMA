// Found files as rows of the app's search.

import { joinPath, nameOf, parentOf } from './paths.js'

/**
 * `found` is what use-found.js holds, `at` the folder it looked in. While the
 * next answer is on its way, only the rows the new words still fit are kept.
 */
export function fileRows(found, typed, at, most) {
  if (!found?.matches.length) return []
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean)
  const fits = found.matches.filter(({ path }) => {
    const name = path.slice(path.lastIndexOf('/') + 1).toLowerCase()
    return words.every((word) => name.includes(word))
  })
  const rows = fits.slice(0, most).map(({ path, folder }) => {
    const full = joinPath(at.path, ...path.split('/'))
    const under = path.lastIndexOf('/')
    return {
      key: `file:${path}`,
      section: 'Files',
      name: nameOf(full),
      veiled: true,
      ...(under > 0 ? { sub: path.slice(0, under), subVeiled: true } : {}),
      entry: { name: nameOf(full), folder },
      run: { file: { chat: at.chat, machine: at.machine, path: full } },
    }
  })
  const rest = fits.length - rows.length
  if (rest > 0) {
    rows.push({
      key: 'more:Files',
      section: 'Files',
      name: found.more ? `and more than ${rest} more` : `and ${rest} more`,
      sub: 'Refine the search to narrow it',
      run: null,
    })
  }
  return rows
}
