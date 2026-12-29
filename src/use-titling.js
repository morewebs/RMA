import { useCallback, useRef, useState } from 'react'

/** Which chats have a new title being written, and the way to add one. A chat
 *  that is having one written is not asked for another. */
export function useTitling() {
  const [titling, setTitling] = useState(() => new Set())
  const asked = useRef(new Map())
  const whileTitling = useCallback((id, write) => {
    if (asked.current.has(id)) return asked.current.get(id)
    const show = () => setTitling(new Set(asked.current.keys()))
    const writing = write().finally(() => {
      asked.current.delete(id)
      show()
    })
    asked.current.set(id, writing)
    show()
    return writing
  }, [])
  return { titling, whileTitling }
}
