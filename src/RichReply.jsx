// A settled reply with everything it points at: the pictures and files it
// names as cards in their place, file references that open a preview, and web
// links that read as citations, with the list of sources under the reply.
// The words themselves are markdown.js's; this fills the places it leaves.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretRight } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { renderMarkdown } from './markdown.js'
import { copyCode } from './ReplyTools.jsx'
import { TRAIL_WORDS, siteOf, trailOf } from './chat-sources.js'
import { FilePreview, MediaCard, WebPictureCard, useChatApi } from './chat-media.jsx'
import { errorCopy } from './error-copy.js'
import { useEscLayer } from './esc-layer.js'

// Long enough that a pointer crossing the text asks no site anything.
const HOVER_MS = 350
const LEAVE_MS = 160
const CARD_WIDTH = 320

export default function RichReply({ item, chat, className }) {
  const { text, media, id } = item
  const body = useRef(null)
  const [slots, setSlots] = useState([])
  const [file, setFile] = useState(null)
  const hover = useLinkHover(body)
  const files = Boolean(chat.workspace)
  const { html, sources } = useMemo(() => {
    const cited = []
    return { html: renderMarkdown(text, { copy: true, pictures: true, media, files, sources: cited }), sources: cited }
  }, [text, media, files])
  useLayoutEffect(() => {
    setSlots([...body.current.querySelectorAll('[data-media], [data-picture]')])
  }, [html])

  const onClick = (event) => {
    const reference = event.target.closest?.('[data-file]')
    if (reference) {
      setFile(reference.dataset.file)
      return
    }
    // A tap on a source's number says what the source is; the words go there.
    const mark = event.target.closest?.('.md-cite')
    if (mark && hover.touched()) {
      event.preventDefault()
      hover.show(mark.closest('a'))
      return
    }
    void copyCode(event)
  }

  return (
    <>
      <p ref={body} className={className} data-search-message={id} tabIndex={-1} onClick={onClick} {...hover.on}
        dangerouslySetInnerHTML={{ __html: html }} />
      {slots.map((slot, i) => createPortal(
        slot.dataset.picture != null
          ? <WebPictureCard url={slot.dataset.picture} alt={slot.dataset.alt} chat={chat} />
          : media?.[Number(slot.dataset.media)] && <MediaCard media={media[Number(slot.dataset.media)]} chat={chat} />,
        slot,
        `slot-${i}`,
      ))}
      {sources.length > 1 && <Sources sources={sources} item={item} chat={chat} />}
      {hover.link && (
        <LinkCard key={hover.link.href} link={hover.link} chat={chat} trail={trailOf(chat.timeline, id, hover.link.href)}
          onKeep={hover.keep} onLeave={hover.leave} onClose={hover.close} />
      )}
      {file && <FilePreview address={file} chat={chat} onClose={() => setFile(null)} />}
    </>
  )
}

/** Which cited link the user is pointing at, by pointer, keyboard or tap. */
function useLinkHover(body) {
  const [link, setLink] = useState(null)
  const timer = useRef(null)
  const touch = useRef(false)
  const close = useCallback(() => {
    clearTimeout(timer.current)
    setLink(null)
  }, [])
  useEffect(() => () => clearTimeout(timer.current), [])
  // The card is placed by the link, so it goes when the page scrolls. So does
  // one whose link is no longer drawn.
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

/** What the page behind a link says it is, asked for when the card opens. */
function LinkCard({ link, chat, trail, onKeep, onLeave, onClose }) {
  const { api } = useChatApi(chat)
  const [state, setState] = useState({ page: null, failed: null })
  const card = useRef(null)
  useEscLayer(true, onClose)
  useEffect(() => {
    const asked = new AbortController()
    api.linkPreview(link.href, { signal: asked.signal }).then(
      (page) => !asked.signal.aborted && setState({ page, failed: null }),
      (err) => !asked.signal.aborted && setState({ page: null, failed: errorCopy(err) }),
    )
    return () => asked.abort()
  }, [api, link.href])
  useEffect(() => {
    const outside = (event) => { if (!card.current?.contains(event.target)) onClose() }
    document.addEventListener('pointerdown', outside)
    return () => document.removeEventListener('pointerdown', outside)
  }, [onClose])
  const { page, failed } = state
  // Above the link when there is more room there. It is held by the edge next
  // to the link, so its words arriving never move that edge.
  const above = link.top > window.innerHeight - link.bottom
  const place = {
    left: Math.max(8, Math.min(link.left, window.innerWidth - CARD_WIDTH - 8)),
    ...(above ? { bottom: window.innerHeight - link.top + 6 } : { top: link.bottom + 6 }),
  }
  return createPortal(
    <a ref={card} className="cm-hover" style={place} href={link.href} target="_blank" rel="noopener noreferrer"
      tabIndex={-1} onPointerEnter={onKeep} onPointerLeave={onLeave}>
      {page?.picture && <img className="pv" src={page.picture} alt="" />}
      <span className="cm-hover-site">{page?.site ?? siteOf(link.href)}</span>
      <span className="cm-hover-title pv" dir="auto">{page?.title ?? link.href.replace(/^https?:\/\//, '')}</span>
      <span className="cm-hover-words pv" dir="auto" role="status">{failed ?? (page ? page.description : 'Loading')}</span>
      {trail && <span className="cm-trail" data-trail={trail}>{TRAIL_WORDS[trail]}</span>}
    </a>,
    document.body,
  )
}

/** The pages a reply cites, and what the chat's record shows of each. */
function Sources({ sources, item, chat }) {
  const [open, setOpen] = useState(false)
  const first = chat.timeline?.[0]?.id
  // The steps before a settled reply are settled too, so the marks change
  // only when older history is loaded.
  const rows = useMemo(
    () => sources.map((source) => ({ ...source, trail: trailOf(chat.timeline, item.id, source.url) })),
    [sources, item.id, first],
  )
  const opened = rows.filter((row) => row.trail === 'opened').length
  return (
    <section className="cm-sources" aria-label="Sources">
      <button type="button" className="cm-sources-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span>{rows.length} sources{opened > 0 && `, ${opened} opened in this chat`}</span>
        <CaretRight size={12} aria-hidden="true" />
      </button>
      <MotionFold open={open}>
        <ol className="cm-sources-list">
          {rows.map((row) => (
            <li key={row.number}>
              <span className="cm-sources-number">{row.number}</span>
              <a className="pv" href={row.url} target="_blank" rel="noopener noreferrer" title={row.url}>
                <strong>{row.site}</strong>
                <span dir="ltr">{pathOf(row.url)}</span>
              </a>
              {row.trail && <span className="cm-trail" data-trail={row.trail}>{TRAIL_WORDS[row.trail]}</span>}
            </li>
          ))}
        </ol>
      </MotionFold>
    </section>
  )
}

function pathOf(url) {
  try {
    const { pathname, search } = new URL(url)
    const path = `${pathname}${search}`
    return path === '/' ? '' : decodeURI(path)
  } catch {
    return ''
  }
}
