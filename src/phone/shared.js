// What another app hands to RMA with Share. Kotlin keeps it (phone/Shared.kt)
// until the page asks; here it waits for New chat's message box, which may
// open only after the person has signed in. Nothing is ever sent by itself.

import { useEffect, useRef } from 'react'
import { imageAttachment } from '../composer-attachments.js'
import { readDocument, takeContext } from '../document-input.js'

export function createShares(ask) {
  const listeners = new Set()
  let waiting = null
  // One file at a time: each crosses to the page as text, a third larger.
  let reading = Promise.resolve()

  const read = ({ index, name, type }, id) => {
    const next = reading.then(async () => {
      const { data } = await ask('phone_file', { share: id, index })
      const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0))
      return new File([bytes], name, { type })
    })
    reading = next.catch(() => {})
    return next
  }

  return {
    /** Asks for what came in. Kotlin calls this too, whenever something does. */
    async collect() {
      const share = await ask('phone_shared', {}).catch(() => null)
      if (!share || !(share.text || share.files?.length)) return
      waiting = share
      for (const fn of [...listeners]) fn()
    },
    get waiting() { return Boolean(waiting) },
    onArrival(fn) {
      listeners.add(fn)
      return () => listeners.delete(fn)
    },
    /** Puts what waits into the composer `key`: the words as text, each file as an attachment. */
    async put(key, { insert, onError }) {
      const share = waiting
      if (!share) return
      waiting = null
      if (share.text) insert(share.text)
      const files = share.files ?? []
      try {
        await Promise.all(files.map((file, index) => {
          const image = file.type.startsWith('image/')
          return takeContext(key, { kind: image ? 'image' : 'document', name: file.name, sourceBytes: file.size }, async (signal) => {
            const source = await read({ ...file, index }, share.id)
            return image ? imageAttachment(source) : { kind: 'document', ...await readDocument(source, { signal }) }
          })
        }))
        if (share.left) onError('A message can carry 10 attachments at most.')
      } catch (err) {
        onError(err.message)
      }
    },
  }
}

export const shares = createShares(async (command, args) => {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args)
})

/** New chat's half: whatever waits goes into its message box. */
export function useShares(composerKey, active, { insert, onError }) {
  const latest = useRef(null)
  latest.current = { insert, onError }
  useEffect(() => {
    if (!active) return undefined
    const take = () => shares.put(composerKey, latest.current)
    take()
    return shares.onArrival(take)
  }, [composerKey, active])
}
