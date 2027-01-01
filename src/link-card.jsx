// The card a web link opens on hover, focus or a tap: what the page behind it
// says it is. The daemon asks the site, and only then.

import { useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { webLinkTarget } from './platform.js'
import { TRAIL_WORDS, siteOf } from './chat-sources.js'
import { errorCopy } from './error-copy.js'
import { useEscLayer } from './esc-layer.js'

// Long enough that a pointer crossing the text asks no site anything.
const HOVER_MS = 350
const LEAVE_MS = 160
const CARD_WIDTH = 320

/** Which cited link inside `body` the user is pointing at. */
export function useLinkHover(body) {
  const [link, setLink] = useState(null)
  const timer = useRef(null)
  const touch = useRef(false)
  const close = useCallback(() => {
    clearTimeout(timer.current)
    setLink(null)
  }, [])
  useEffect(() => () => clearTimeout(timer.current), [])
  // The card is placed by the link, so it goes when the page scrolls.
  useEffect(() => {
    if (!link) return undefined
    window.addEventListener('scroll', close, true)
    window.addEventListener('resize', close)
    return () => {
      window.removeEventListener('scroll', close, true)
      window.removeEventListener('resize', close)
    }
  }, [link, close])
  const show = (anchor, after = 0) => {
    clearTimeout(timer.current)
    if (!anchor) return
    timer.current = setTimeout(() => {
      if (!body.current?.contains(anchor)) return
      const { left, top, bottom } = anchor.getBoundingClientRect()
      setLink({ href: anchor.href, left, top, bottom })
    }, after)
  }
  const keep = () => clearTimeout(timer.current)
  const leave = () => {
    clearTimeout(timer.current)
    timer.current = setTimeout(() => setLink(null), LEAVE_MS)
  }
  const cited = (event) => event.target.closest?.('a[data-cite]')
  return {
    link, show, keep, leave, close,
    touched: () => touch.current,
    on: {
      onPointerDown: (event) => { touch.current = event.pointerType === 'touch' },
      onPointerOver: (event) => {
        if (event.pointerType !== 'touch' && cited(event)) show(cited(event), HOVER_MS)
      },
      onPointerOut: (event) => {
        if (event.pointerType !== 'touch' && cited(event)) leave()
      },
      onFocus: (event) => {
        if (cited(event)?.matches(':focus-visible')) show(cited(event), HOVER_MS)
      },
      onBlur: (event) => { if (cited(event)) leave() },
    },
  }
}

export default function LinkCard({ hover, api, chat, trail = null }) {
  const { link, keep, leave, close } = hover
  const [state, setState] = useState({ page: null, failed: null })
  const card = useRef(null)
  useEscLayer(true, close)
  useEffect(() => {
    const asked = new AbortController()
    api.linkPreview(link.href, chat.id, { signal: asked.signal }).then(
      (page) => !asked.signal.aborted && setState({ page, failed: null }),
      (err) => !asked.signal.aborted && setState({ page: null, failed: errorCopy(err) }),
    )
    return () => asked.abort()
  }, [api, chat.id, link.href])
  useEffect(() => {
    const outside = (event) => { if (!card.current?.contains(event.target)) close() }
    document.addEventListener('pointerdown', outside)
    return () => document.removeEventListener('pointerdown', outside)
  }, [close])
  const { page, failed } = state
  // Above the link when there is more room there. It is held by the edge next
  // to the link, so its words arriving never move that edge.
  const above = link.top > window.innerHeight - link.bottom
  const place = {
    left: Math.max(8, Math.min(link.left, window.innerWidth - CARD_WIDTH - 8)),
    ...(above ? { bottom: window.innerHeight - link.top + 6 } : { top: link.bottom + 6 }),
  }
  return createPortal(
    <a ref={card} className="cm-hover" style={place} href={link.href} target={webLinkTarget} rel="noopener noreferrer"
      tabIndex={-1} onPointerEnter={keep} onPointerLeave={leave}>
      {page?.picture && <img className="pv" src={page.picture} alt="" />}
      <span className="cm-quiet">{page?.site ?? siteOf(link.href)}</span>
      <span className="cm-hover-title pv" dir="auto">{page?.title ?? link.href.replace(/^https?:\/\//, '')}</span>
      <span className="cm-hover-words pv" dir="auto" role="status">{failed ?? (page ? page.description : 'Loading')}</span>
      {trail && <span className="cm-quiet" data-trail={trail}>{TRAIL_WORDS[trail]}</span>}
    </a>,
    document.body,
  )
}
