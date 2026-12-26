import { useEffect, useState } from 'react'
import { createPortal } from 'react-dom'

const ROOM = 200

function place(row) {
  const sidebar = row.closest('.sidebar')?.getBoundingClientRect()
  const at = row.getBoundingClientRect()
  if (!sidebar || !at.height) return null
  return window.innerWidth - sidebar.right >= ROOM
    ? { left: sidebar.right + 8, top: at.top + at.height / 2, beside: true }
    : { left: at.left, top: at.bottom + 4, beside: false }
}

/**
 * The whole name of a cut-off row, next to it, while the keyboard is on it.
 * The pointer gets the row's own tooltip; keyboard focus shows none. Spread
 * `events` on the sidebar and draw `tip` anywhere in it.
 */
export function useCutTitle() {
  const [shown, setShown] = useState(null)

  useEffect(() => {
    if (!shown) return undefined
    const hide = () => setShown(null)
    // Focus can scroll the list, so the name follows its row.
    const follow = () => setShown((now) => {
      const at = now && now.row.isConnected ? place(now.row) : null
      return at && { ...now, ...at }
    })
    window.addEventListener('scroll', follow, true)
    window.addEventListener('resize', hide)
    window.addEventListener('pointerdown', hide, true)
    return () => {
      window.removeEventListener('scroll', follow, true)
      window.removeEventListener('resize', hide)
      window.removeEventListener('pointerdown', hide, true)
    }
  }, [shown])

  const onFocus = ({ target }) => {
    const row = target.closest?.('[data-chat-row], .project-head')
    const name = row?.querySelector('.chat-title, .project-name')
    if (!name || !row.matches(':focus-visible')) return setShown(null)
    // The row's actions cover the end of its name while it has focus.
    const actions = row.parentElement.querySelector(':scope > :is(.chat-quick-pin, .sb-project-more)')?.getBoundingClientRect()
    const box = name.getBoundingClientRect()
    const end = actions?.width ? Math.min(box.right, actions.left) : box.right
    // A run's name is shortened in its middle, so its parts say how long it is.
    const parts = [...name.querySelectorAll(':scope > span')]
    const width = parts.length > 0 ? parts.reduce((sum, part) => sum + part.scrollWidth, 0) : name.scrollWidth
    const at = box.left + width > end + 1 ? place(row) : null
    return setShown(at && {
      ...at,
      row,
      text: (row.dataset.chatRow && row.title) || name.textContent,
      veiled: name.classList.contains('pv'),
    })
  }

  return {
    events: { onFocus, onBlur: () => setShown(null) },
    tip: shown && createPortal(
      // The row already says its name to a screen reader.
      <div className={`sb-cut-title${shown.beside ? ' is-beside' : ''}${shown.veiled ? ' pv' : ''}`} dir="auto" aria-hidden="true"
        style={{ left: shown.left, top: shown.top }}>{shown.text}</div>,
      document.body,
    ),
  }
}
