// Files that are handed to the device this console runs on.

import { hasTauri } from '../../pick-folder.js'
import { isMobile } from '../../platform.js'

const MB = 1024 * 1024
/** A browser holds what it downloads this way in memory, and a phone more than once. */
export const HANDS_HOLD = hasTauri && isMobile ? 100 * MB : 1024 * MB
export const TOO_LARGE = hasTauri && isMobile
  ? 'This is too large to save on a phone. Copy it to a computer instead.'
  : 'This is too large for a browser to download. Use the RMA app for it.'

const invoke = async (command, args) => (await import('@tauri-apps/api/core')).invoke(command, args)

const base64 = (blob) => new Promise((resolve, reject) => {
  const reader = new FileReader()
  reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '')
  reader.onerror = () => reject(reader.error)
  reader.readAsDataURL(blob)
})

/** Into Downloads. Answers the path where the shell says it, else null. */
export async function saveHere(name, blob) {
  if (hasTauri) return invoke('browser_save_file', { name, data: await base64(blob) })
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = name
  link.click()
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
  return null
}

export const canShow = hasTauri
/** Shows a file of this computer in its own file manager; on a phone it opens it. */
export const showHere = (path) => invoke('browser_reveal', { path })
export const showWord = isMobile ? 'Open'
  : typeof navigator !== 'undefined' && /Mac/.test(navigator.platform) ? 'Show in Finder'
    : typeof navigator !== 'undefined' && /Win/.test(navigator.platform) ? 'Show in Explorer' : 'Show in its folder'

/** Everything in a drop, folders walked: `[{ names, file }]`, and `[{ names }]` for each folder. */
export async function droppedEntries(data) {
  const roots = [...data.items].filter((item) => item.kind === 'file').map((item) => item.webkitGetAsEntry?.() ?? item.getAsFile())
  const out = []
  const walk = async (entry, above) => {
    if (!entry) return
    if (entry instanceof File) { out.push({ names: [entry.name], file: entry }); return }
    const names = [...above, entry.name]
    if (entry.isFile) {
      out.push({ names, file: await new Promise((resolve, reject) => { entry.file(resolve, reject) }) })
      return
    }
    out.push({ names })
    const reader = entry.createReader()
    // It answers a hundred at a time, and an empty list at the end.
    for (;;) {
      const some = await new Promise((resolve, reject) => { reader.readEntries(resolve, reject) })
      if (!some.length) return
      for (const each of some) await walk(each, names)
    }
  }
  for (const entry of roots) await walk(entry, [])
  return out
}
