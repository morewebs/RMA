// The console's end of a drop into a chat: the composer collects what the
// island put by for it, whenever it appears and whenever more arrives. The file
// lands in the draft, under the composer's own limits, and is never sent.

import { useEffect, useRef } from 'react'
import { takeFiles } from '../../document-input.js'
import { hasTauri, isMobile } from '../../platform.js'

const PICTURES = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp' }

/** A `File` from what the shell hands over: its name and base64 bytes. */
export function fileFrom({ name, data }) {
  const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0))
  const type = PICTURES[name.split('.').pop().toLowerCase()] ?? ''
  return new File([bytes], name, { type })
}

export function useIslandFiles(chatId, composerKey, { images, onError }) {
  const latest = useRef(null)
  latest.current = { images, onError }
  useEffect(() => {
    if (!hasTauri || isMobile) return undefined
    let gone = false
    let dispose = null
    const collect = async () => {
      const { invoke } = await import('@tauri-apps/api/core')
      const files = await invoke('island_chat_files', { chatId })
      if (files.length) await takeFiles(composerKey, files.map(fileFrom), latest.current)
    }
    const run = () => collect().catch((error) => console.error('RMA: a dropped file could not be added', error))
    import('@tauri-apps/api/event')
      .then(({ listen }) => listen('island:chat-files', ({ payload }) => { if (payload?.chatId === chatId) run() }))
      .then((stop) => {
        if (gone) return stop()
        dispose = stop
        run()
      })
      .catch(() => {})
    return () => {
      gone = true
      dispose?.()
    }
  }, [chatId, composerKey])
}
