import { useState } from 'react'
import { SlidersHorizontal } from '@phosphor-icons/react'
import ContextMenu from './ContextMenu.jsx'

/// The composer's secondary choices behind one button.
export default function ComposerOptions({ items, label = 'Chat options', title = label }) {
  const [anchor, setAnchor] = useState(null)
  return <>
    <button type="button" className="nc-compact-options" title={title} aria-label={label} aria-haspopup="menu" aria-expanded={Boolean(anchor)}
      onClick={event => setAnchor(anchor ? null : event.currentTarget)}>
      <SlidersHorizontal size={20} aria-hidden="true" />
    </button>
    {anchor && <ContextMenu anchor={anchor} anchorSide="above" compact label="Chat options"
      items={items.map(item => ({ ...item, onSelect: item.onSelect ? () => {
        // The menu returns focus before a picker captures its opener/anchor.
        requestAnimationFrame(item.onSelect)
      } : undefined }))} onClose={() => setAnchor(null)} />}
  </>
}
