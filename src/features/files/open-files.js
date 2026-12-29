// How the rest of the app opens files: a chat's own files beside it, or a
// folder on the Files page.

import { requestApp } from '../../app-requests.js'

const listeners = new Set()

/**
 * Opens the files of a chat, at `path` when there is one, with `line` in sight.
 * `instead` runs when its machine turns out to be too old to have them.
 */
export function openChatFiles(chatId, path = null, line = null, instead = null) {
  let taken = false
  for (const listener of listeners) taken = listener(chatId, path, line, instead) || taken
  return taken
}

export function onChatFiles(listener) {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

let wanted = null
let seq = 0
const waiting = new Set()

/** Opens the Files page at a folder of a machine; null is this computer. */
export function openFiles({ machine = null, path = null } = {}) {
  seq += 1
  wanted = { seq, machine, path }
  requestApp('files', { machine })
  for (const listener of waiting) listener()
}

export const wantedFolder = () => wanted
export const takeWanted = () => { wanted = null }
export function onWanted(listener) {
  waiting.add(listener)
  return () => waiting.delete(listener)
}
