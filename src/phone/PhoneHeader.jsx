import { createContext, useContext, useMemo, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowLeft, Globe, NotePencil } from '@phosphor-icons/react'
import NeedsYouMark from '../features/notify/NeedsYouMark.jsx'
import { usePhoneLayout } from '../phone-layout.js'

const Slots = createContext(null)

/** Lets the view on screen put its own name and actions in the phone's one header. */
export function PhoneHeaderProvider({ children }) {
  const [title, setTitle] = useState(null)
  const [actions, setActions] = useState(null)
  const slots = useMemo(() => ({ title, actions, setTitle, setActions }), [title, actions])
  return <Slots.Provider value={slots}>{children}</Slots.Provider>
}

/** The header's `title` and `actions` elements to portal into, or null off a phone. */
export function usePhoneHeader() {
  const slots = useContext(Slots)
  const phone = usePhoneLayout()
  return phone && slots?.actions ? slots : null
}

/** A page over the page has a bar of its own: nothing in it reaches the header behind. */
export function OwnHeader({ children }) {
  return <Slots.Provider value={null}>{children}</Slots.Provider>
}

/**
 * A page's main action, as an icon in the phone's header. Off a phone it is
 * nothing: the page's own heading (`data-page-head`, hidden on phones) has it.
 */
export function PhoneAction({ icon: Icon, label, buttonRef, ...button }) {
  const header = usePhoneHeader()
  if (!header) return null
  return createPortal(
    <button type="button" className="ph-btn" aria-label={label} ref={buttonRef} {...button}><Icon size={21} aria-hidden="true" /></button>,
    header.actions,
  )
}

// Two bars, not three: the shorter menu mark, drawn a little heavier than
// a hairline hamburger so it reads as a control at the phone's bar size.
function MenuGlyph() {
  return (
    <svg className="ph-menu-glyph" width="20" height="14" viewBox="0 0 18 14" aria-hidden="true">
      <path d="M1.2 4.2h15.6M1.2 9.8h15.6" />
    </svg>
  )
}

/**
 * The phone's one header: the menu (or Back) on the left, the page's name,
 * and its actions on the right. The page shows through it.
 */
export default function PhoneHeader({ title, onMenu, menuOpen = false, onBack, onNewChat, onBrowser, browserOn = false, chatsInView = '' }) {
  const slots = useContext(Slots)
  return (
    <header className="ph">
      {onBack ? (
        <button type="button" className="ph-btn ph-round" onClick={onBack} aria-label="Back"><ArrowLeft size={22} /></button>
      ) : onMenu && (
        <button type="button" className="ph-btn ph-round ph-menu" onClick={onMenu} aria-expanded={menuOpen}
          aria-label={menuOpen ? 'Close the sidebar' : 'Open the sidebar'}>
          <MenuGlyph />
        </button>
      )}
      <div className="ph-title">
        <div className="ph-own" ref={slots?.setTitle} />
        <h1 className="ph-name">{title}</h1>
      </div>
      <NeedsYouMark visible={chatsInView} />
      <div className="ph-actions">
        <div className="ph-own" ref={slots?.setActions} />
        {onBrowser && (
          <button type="button" className="ph-btn" onClick={onBrowser} aria-label="Browser" aria-pressed={browserOn}><Globe size={21} /></button>
        )}
        {onNewChat && (
          <button type="button" className="ph-btn" onClick={onNewChat} aria-label="New chat"><NotePencil size={21} /></button>
        )}
      </div>
    </header>
  )
}
