import { useState } from 'react'
import { SlidersHorizontal } from '@phosphor-icons/react'
import ContextMenu from './ContextMenu.jsx'

/// The composer's secondary choices behind one button. `children` replaces its
/// glyph, so a chat can say on the button what will run.
export default function ComposerOptions({ items, label = 'Chat options', title = label, className = '', children = null }) {
  const [anchor, setAnchor] = useState(null)
  return <>
    <button type="button" className={`nc-compact-options${className ? ` ${className}` : ''}`} title={title} aria-label={label} aria-haspopup="menu" aria-expanded={Boolean(anchor)}
      onClick={event => setAnchor(anchor ? null : event.currentTarget)}>
      {children ?? <SlidersHorizontal size={20} aria-hidden="true" />}
    </button>
    {anchor && <ContextMenu anchor={anchor} anchorSide="above" compact label="Chat options"
      items={items.map(item => ({ ...item, onSelect: item.onSelect ? () => {
        // The menu returns focus before a picker captures its opener/anchor.
        requestAnimationFrame(item.onSelect)
      } : undefined }))} onClose={() => setAnchor(null)} />}
  </>
}
