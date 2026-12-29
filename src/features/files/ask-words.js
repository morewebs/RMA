// What is put in a chat's message about files, before the person's own words.

import { formatLineAnchor } from '../../diff-annotations.js'
import { joinPath, namesBelow } from './paths.js'

/** A path the way the chat's App knows it: from the chat's own folder when it is inside. */
export function pathFor(path, workspace = null) {
  const below = workspace ? namesBelow(workspace, path) : null
  return below?.length ? below.join('/') : path
}

/** `rows` are of `folder`; none of them means the folder itself. */
export function aboutFiles(folder, rows, workspace = null) {
  const paths = rows.length ? rows.map((row) => pathFor(joinPath(folder, row.name), workspace)) : [pathFor(folder, workspace)]
  return paths.length === 1 ? `\`${paths[0]}\`` : paths.map((path) => `- \`${path}\``).join('\n')
}

/** What goes after such words, so that the person's own begin on a line of their own, or after a space. */
export const roomAfter = (words) => (words.includes('\n') ? '\n\n' : ' ')

/** Lines that were marked in an open file, with their place. */
export function aboutLines({ path, from, to, text }, workspace = null) {
  const anchor = `\`${formatLineAnchor(pathFor(path, workspace), from, to)}\``
  const words = text.replace(/\s+$/, '')
  if (!words) return anchor
  const longest = Math.max(2, ...[...words.matchAll(/`+/g)].map(([run]) => run.length))
  const fence = '`'.repeat(longest + 1)
  return `${anchor}\n${fence}\n${words}\n${fence}`
}
