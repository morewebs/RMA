import { useCallback, useState } from 'react'

/** One live button anchor, with a synchronous close for non-composer menus. */
export function useAnchoredPicker(scope) {
  const [request, setRequest] = useState(null)
  const close = useCallback(() => setRequest(null), [])
  const isOpen = (key) => request?.key === key
  const trigger = (key) => ({
    'data-picker': scope,
    'aria-haspopup': 'listbox',
    'aria-expanded': isOpen(key),
    onClick: ({ currentTarget: element }) =>
      setRequest((previous) => previous?.key === key ? null : { key, element }),
  })
  return {
    anyOpen: request !== null,
    isOpen, trigger, close,
    menu: { opener: request?.element, align: 'right', onClose: close },
  }
}
