// What a tab is called. Shells name their window after where they are, each in
// a way of its own; a tab has room for the last folder or the program.

import { isWindowsPath, nameOf } from '../files/paths.js'

// `ada@box: /srv`, or `MINGW64:/c/work` from Git Bash.
const WHERE = /^([\w.-]+@[\w.-]+|MSYS|MINGW\d+|UCRT\d+|CLANG\w+):\s*/
const PROGRAM = /\.exe\s*$/i
const PATH = /^(~|\/|[a-z]:[\\/])/i

export function tabWord({ title, shell }) {
  const said = (title ?? '').replace(/^Administrator:\s*/i, '').trim()
  // Windows calls a new window by the path of its program.
  if (!said || PROGRAM.test(said)) return shell || 'Terminal'
  const at = said.replace(WHERE, '').trim()
  if (!at) return shell || 'Terminal'
  if (/^~[\\/]?$/.test(at)) return 'Home'
  return PATH.test(at) ? nameOf(at) || at : at
}

/** The folder a terminal is in, in full, when it says so; else the one it was opened in. */
export function folderOf({ title, folder }) {
  const at = (title ?? '').trim().replace(WHERE, '').trim()
  return PATH.test(at) && !PROGRAM.test(at) ? at : folder ?? null
}

/**
 * The folder to open the next terminal in, beside this one. On Windows, Git
 * Bash writes `/c/work` for `C:\work`, and what Linux says in WSL is a place
 * the rest of the computer does not know.
 */
export function nextTo({ title, folder }, { windows = false } = {}) {
  const at = folderOf({ title, folder: null })
  if (!at) return folder ?? null
  if (!windows || isWindowsPath(at)) return at
  if (!/^(MSYS|MINGW\d+|UCRT\d+|CLANG\w+):/.test((title ?? '').trim())) return folder ?? null
  if (at.startsWith('~')) return at
  const drive = /^\/([a-z])(\/.*)?$/i.exec(at)
  return drive ? `${drive[1].toUpperCase()}:${drive[2] ?? '/'}` : folder ?? null
}

/** The words of several tabs, told apart by a number where two are the same. */
export function tabWords(tabs) {
  const seen = new Map()
  return tabs.map((tab) => {
    const word = tabWord(tab)
    const n = (seen.get(word) ?? 0) + 1
    seen.set(word, n)
    return n === 1 ? word : `${word} ${n}`
  })
}
