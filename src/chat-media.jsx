// What an agent puts in front of the user, drawn in the conversation: a
// picture, sound, film or document it showed, a link, an artifact, and the
// preview a file reference opens. The plain half is chat-shown.js.
//
// A card keeps the room its content will take from the start, so nothing
// below it moves while the content loads. Pictures load when they come near
// the screen; sound and film only when the user presses play.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  ArrowSquareOut, CaretRight, File, FileHtml, FilePdf, FileText, Globe, ImageBroken, ImageSquare, Play, SpeakerHigh, SquaresFour, X,
} from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import MotionFold from './MotionFold.jsx'
import { errorCopy } from './error-copy.js'
import { renderMarkdown } from './markdown.js'
import { ChatImages, ImageViewer, useChatImage } from './chat-images.jsx'
import { ARTIFACT_KINDS, ArtifactView, PAGE_SANDBOX_ATTR, PAGE_STRICT_CSP, buildSandboxedPageSrcDoc } from './ArtifactPanel.jsx'
import { fileAddress, linesAround, mediaKind, mediaWord, sizeLabel, stripOf } from './chat-shown.js'
import { siteOf } from './chat-sources.js'
import './devices.css'
import './composer-add.css'
import './chat-media.css'

// A web page is never among them: at a blob: address it would run as the
// console itself.
const playable = (type) => /^(image|audio|video)\//.test(type) || type === 'application/pdf'

/** The client that reaches the device a chat runs on. */
export function useChatApi(chat) {
  const { apiFor, thisDevice } = useConsole()
  const target = chat?.executor && chat.executor !== thisDevice ? chat.executor : null
  return useMemo(() => ({ api: apiFor(target), elsewhere: target != null }), [apiFor, target])
}

/** Whether an element has come near the screen yet. */
function useNear(ref) {
  const [near, setNear] = useState(typeof IntersectionObserver === 'undefined')
  useEffect(() => {
    if (near || !ref.current) return undefined
    const watch = new IntersectionObserver((seen) => {
      if (seen.some((entry) => entry.isIntersecting)) setNear(true)
    }, { rootMargin: '400px' })
    watch.observe(ref.current)
    return () => watch.disconnect()
  }, [near, ref])
  return near
}

/** An object URL for a blob, given back when the card goes. */
function useBlobUrl(blob) {
  const [held, setHeld] = useState(null)
  useEffect(() => {
    if (!blob) return undefined
    const url = playable(blob.type) ? URL.createObjectURL(blob) : null
    setHeld(url)
    return () => {
      setHeld(null)
      if (url) URL.revokeObjectURL(url)
    }
  }, [blob])
  return held
}

function Caption({ text }) {
  return text ? <figcaption className="cm-caption pv" dir="auto">{text}</figcaption> : null
}

// ---- Pictures ----

function LoadedPicture({ media, chat, label, onOpen }) {
  const { url, failed } = useChatImage(media, chat)
  if (failed) return <span className="cm-missing"><ImageBroken size={18} aria-hidden="true" />{failed}</span>
  return (
    <button type="button" className="cm-picture-open" onClick={onOpen} disabled={!url} aria-label={`${label}. See it large`}>
      {url && <img className="pv" src={url} alt="" draggable={false} />}
    </button>
  )
}

function PictureCard({ media, chat }) {
  const frame = useRef(null)
  const near = useNear(frame)
  const [open, setOpen] = useState(false)
  const label = media.caption || media.name
  return (
    <figure className="cm-card">
      <div className="cm-picture" ref={frame}>
        {near && <LoadedPicture media={media} chat={chat} label={label} onOpen={() => setOpen(true)} />}
      </div>
      <Caption text={media.caption} />
      {open && createPortal(
        <ImageViewer image={media} chat={chat} label={label} onClose={() => setOpen(false)} />,
        document.body,
      )}
    </figure>
  )
}

/** A picture on the web that a reply names. The site is asked, by the
 *  daemon, only when the user presses the card. */
export function WebPictureCard({ url, alt, chat }) {
  const { api } = useChatApi(chat)
  const [state, setState] = useState({ blob: null, busy: false, failed: null })
  const picture = useBlobUrl(state.blob)
  const load = async () => {
    setState({ blob: null, busy: true, failed: null })
    try {
      setState({ blob: await api.linkPicture(url), busy: false, failed: null })
    } catch (err) {
      setState({ blob: null, busy: false, failed: errorCopy(err) })
    }
  }
  return (
    <figure className="cm-card">
      <div className="cm-picture">
        {picture ? (
          <a className="cm-picture-open" href={url} target="_blank" rel="noopener noreferrer" aria-label={`${alt || 'Picture'}. Open it at ${siteOf(url)}`}>
            <img className="pv" src={picture} alt="" draggable={false} />
          </a>
        ) : (
          <button type="button" className="cm-load" onClick={load} disabled={state.busy}>
            <ImageSquare size={20} aria-hidden="true" />
            <span>{state.busy ? 'Loading picture' : state.failed ? 'Try again' : 'Load picture'}</span>
            <small role={state.failed ? 'alert' : undefined}>{state.failed ?? `From ${siteOf(url)}`}</small>
          </button>
        )}
      </div>
      <Caption text={alt} />
    </figure>
  )
}

// ---- Sound and film ----

function PlayCard({ media, chat }) {
  const film = mediaKind(media.mime) === 'video'
  const { api, elsewhere } = useChatApi(chat)
  const [state, setState] = useState({ blob: null, part: null, failed: null })
  const url = useBlobUrl(state.blob)
  const stop = useRef(null)
  useEffect(() => () => stop.current?.abort(), [])
  const load = async () => {
    const asked = new AbortController()
    stop.current = asked
    setState({ blob: null, part: 0, failed: null })
    try {
      const blob = await api.blob(media.blob, {
        session: elsewhere ? chat.id : null,
        mime: media.mime,
        size: media.size,
        signal: asked.signal,
        onPart: (part) => !asked.signal.aborted && setState((was) => ({ ...was, part })),
      })
      if (!asked.signal.aborted) setState({ blob, part: null, failed: null })
    } catch (err) {
      if (!asked.signal.aborted) setState({ blob: null, part: null, failed: errorCopy(err) })
    }
  }
  const unplayable = () => setState({ blob: null, part: null, failed: 'This device can’t play this file.' })
  const busy = state.part != null
  const label = media.caption || media.name
  let stage
  if (url) {
    stage = film
      ? <video className="pv" src={url} controls autoPlay playsInline aria-label={label} onError={unplayable} />
      : <audio src={url} controls autoPlay aria-label={label} onError={unplayable} />
  } else {
    stage = (
      <button type="button" className="cm-play" onClick={load} disabled={busy} aria-label={`Play ${label}`}>
        <span className="cm-play-mark">{film || busy || state.failed ? <Play size={18} weight="fill" aria-hidden="true" /> : <SpeakerHigh size={18} aria-hidden="true" />}</span>
        <span className="cm-play-words">
          <span className="cm-name pv">{media.name}</span>
          <small role={state.failed ? 'alert' : undefined}>
            {state.failed ?? (busy ? `Loading ${Math.round(state.part * 100)}%` : [mediaWord(media.mime), sizeLabel(media.size)].filter(Boolean).join(' · '))}
          </small>
        </span>
      </button>
    )
  }
  return (
    <figure className="cm-card">
      <div className={film ? 'cm-film' : 'cm-sound'}>{stage}</div>
      <Caption text={media.caption} />
    </figure>
  )
}

// ---- Documents and the file preview ----

const DOCUMENT_ICONS = { 'application/pdf': FilePdf, 'text/html': FileHtml, 'text/markdown': FileText, 'text/plain': FileText }

function DocumentCard({ media, chat }) {
  const { api, elsewhere } = useChatApi(chat)
  const [open, setOpen] = useState(false)
  const Icon = DOCUMENT_ICONS[media.mime] ?? File
  const load = useCallback(
    (signal) => api.blob(media.blob, { session: elsewhere ? chat.id : null, mime: media.mime, size: media.size, signal }),
    [api, elsewhere, chat.id, media.blob, media.mime, media.size],
  )
  return (
    <figure className="cm-card">
      <button type="button" className="cm-row" onClick={() => setOpen(true)}>
        <Icon size={20} aria-hidden="true" />
        <span className="cm-row-words">
          <span className="cm-name pv">{media.name}</span>
          <small>{[mediaWord(media.mime), sizeLabel(media.size)].filter(Boolean).join(' · ')}</small>
        </span>
        <CaretRight size={14} aria-hidden="true" />
      </button>
      <Caption text={media.caption} />
      {open && <PreviewDialog title={media.name} load={load} onClose={() => setOpen(false)} />}
    </figure>
  )
}

/** The preview a file reference in a reply opens. */
export function FilePreview({ address, chat, onClose }) {
  const { api } = useChatApi(chat)
  const { path, line } = useMemo(() => fileAddress(address), [address])
  const load = useCallback((signal) => api.sessionFile(chat.id, path, { signal }), [api, chat.id, path])
  return <PreviewDialog title={path.split(/[\\/]/).pop() || path} detail={path} line={line} load={load} onClose={onClose} />
}

function PreviewDialog({ title, detail, line = null, load, onClose }) {
  const [state, setState] = useState({ blob: null, failed: null })
  useEffect(() => {
    const asked = new AbortController()
    setState({ blob: null, failed: null })
    load(asked.signal).then(
      (blob) => !asked.signal.aborted && setState({ blob, failed: null }),
      (err) => !asked.signal.aborted && setState({ blob: null, failed: errorCopy(err) }),
    )
    return () => asked.abort()
  }, [load])
  return (
    <Dialog title={title} detail={detail} onClose={onClose}>
      {state.failed ? <p className="cm-preview-note" role="alert">{state.failed}</p>
        : state.blob ? <PreviewBody blob={state.blob} title={title} line={line} />
          : <p className="cm-preview-note" role="status">Loading</p>}
    </Dialog>
  )
}

function Dialog({ title, detail = null, onClose, children }) {
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  useBack(true, onClose)
  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className="dv-modal ca-document-preview cm-preview" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={`Preview ${title}`}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title pv" title={detail ?? undefined}>{title}</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} aria-label="Close preview"><X size={18} /></button>
        </div>
        <div className="cm-preview-body">{children}</div>
      </div>
    </div>,
    document.body,
  )
}

function PreviewBody({ blob, title, line }) {
  const type = blob.type.split(';')[0]
  const url = useBlobUrl(blob)
  const [text, setText] = useState(null)
  const words = type.startsWith('text/')
  useEffect(() => {
    let live = true
    if (words) blob.text().then((read) => live && setText(read))
    return () => { live = false }
  }, [blob, words])
  if (type.startsWith('image/')) return url && <img className="cm-preview-picture pv" src={url} alt={title} />
  if (type === 'application/pdf') {
    if (navigator.pdfViewerEnabled === false) return <p className="cm-preview-note">This device can’t show a PDF here. Open the chat on a computer to read it.</p>
    return url && <iframe className="cm-preview-page" src={url} title={title} />
  }
  if (!words) return <p className="cm-preview-note">There is no preview for this kind of file.</p>
  if (text == null) return null
  if (type === 'text/html' && !line) return <StrictPage className="cm-preview-page" html={text} title={title} />
  if (type === 'text/markdown' && !line) {
    return <div className="cm-preview-words cv-agent pv" dangerouslySetInnerHTML={{ __html: renderMarkdown(text) }} />
  }
  return <TextLines text={text} line={line} />
}

function TextLines({ text, line }) {
  const { lines, from, total } = useMemo(() => linesAround(text, line), [text, line])
  const marked = useRef(null)
  useEffect(() => { marked.current?.scrollIntoView({ block: 'center' }) }, [])
  return (
    <>
      {lines.length < total && <p className="cm-preview-note">Lines {from} to {from + lines.length - 1} of {total}</p>}
      <pre className="cm-lines pv" dir="ltr" style={{ '--cm-digits': String(from + lines.length).length }}>
        {lines.map((words, i) => (
          <span key={i} className="cm-line" data-line={from + i} ref={from + i === line ? marked : undefined}
            aria-current={from + i === line ? 'location' : undefined}>{words}{'\n'}</span>
        ))}
      </pre>
    </>
  )
}

/** A page an agent wrote, kept from the console and from the network. The
 *  rule stands before the page's first byte, so nothing in it runs ahead. */
function StrictPage({ html, title, className }) {
  const doc = useMemo(() => `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${PAGE_STRICT_CSP}">${html}`, [html])
  return <iframe className={className} title={title} sandbox={PAGE_SANDBOX_ATTR} referrerPolicy="no-referrer" srcDoc={doc} />
}

// ---- Links ----

function LinkCard({ card, chat }) {
  const { api } = useChatApi(chat)
  const [state, setState] = useState({ page: null, busy: false, failed: null })
  const look = async () => {
    setState({ page: null, busy: true, failed: null })
    try {
      setState({ page: await api.linkPreview(card.url), busy: false, failed: null })
    } catch (err) {
      setState({ page: null, busy: false, failed: errorCopy(err) })
    }
  }
  const { page } = state
  return (
    <figure className="cm-card">
      <div className="cm-row cm-link">
        <Globe size={20} aria-hidden="true" />
        <a className="cm-row-words" href={card.url} target="_blank" rel="noopener noreferrer" title={card.url}>
          <span className="cm-name pv" dir="auto">{page?.title ?? siteOf(card.url)}</span>
          <small className="pv" dir="ltr">{card.url.replace(/^https?:\/\//, '')}</small>
        </a>
        {!page && <button type="button" className="cm-look" onClick={look} disabled={state.busy}>{state.busy ? 'Loading' : 'Preview'}</button>}
        <ArrowSquareOut size={14} aria-hidden="true" />
      </div>
      {page?.picture && <img className="cm-link-picture pv" src={page.picture} alt="" />}
      {page?.description && <p className="cm-link-words pv" dir="auto">{page.description}</p>}
      {state.failed && <p className="cm-link-words" role="alert">{state.failed}</p>}
      <Caption text={card.caption} />
    </figure>
  )
}

// ---- Artifacts ----

function ArtifactFace({ bundle }) {
  const { meta, content } = bundle
  const page = useMemo(() => (meta.kind === 'page' ? buildSandboxedPageSrcDoc(content, meta.title) : null), [meta, content])
  if (page != null) return <StrictPage className="cm-artifact-page" html={page} title={meta.title} />
  return <ArtifactView meta={meta} content={content} />
}

function ArtifactCard({ card, chat, onArtifact }) {
  const { api, elsewhere } = useChatApi(chat)
  const frame = useRef(null)
  const near = useNear(frame)
  const [bundle, setBundle] = useState(null)
  const [failed, setFailed] = useState(null)
  const [open, setOpen] = useState(false)
  useEffect(() => {
    if (!near) return undefined
    const asked = new AbortController()
    api.call('GET', `/artifacts/${encodeURIComponent(card.id)}`, null, { signal: asked.signal }).then(
      (answer) => {
        if (asked.signal.aborted) return
        setBundle(answer?.artifact ?? null)
        setFailed(answer?.artifact ? null : 'This artifact is no longer kept.')
      },
      (err) => !asked.signal.aborted && setFailed(err?.status === 404 ? 'This artifact is no longer kept.' : errorCopy(err)),
    )
    return () => asked.abort()
    // A new version is a new look at the same artifact.
  }, [near, api, card.id, card.version])
  const title = bundle?.meta.title ?? card.title
  const kind = ARTIFACT_KINDS.find((row) => row.id === card.kind)?.label ?? 'Artifact'
  // The canvas works on this device's artifacts; another device's is read here.
  const openIt = () => (elsewhere || !onArtifact ? setOpen(true) : onArtifact(card))
  return (
    <figure className="cm-card" ref={frame}>
      <button type="button" className="cm-artifact" onClick={openIt} disabled={Boolean(failed)} aria-label={`Open ${title}`}>
        <span className="cm-artifact-head">
          <SquaresFour size={18} aria-hidden="true" />
          <span className="cm-name pv" dir="auto">{title}</span>
          <small>{kind}</small>
        </span>
      </button>
      <div className="cm-artifact-face" inert aria-hidden="true">
        {failed ? <span className="cm-missing">{failed}</span> : bundle && <div className="cm-artifact-scale pv"><ArtifactFace bundle={bundle} /></div>}
      </div>
      <Caption text={card.caption} />
      {open && bundle && <Dialog title={title} onClose={() => setOpen(false)}><ArtifactFace bundle={bundle} /></Dialog>}
    </figure>
  )
}

/** One kept file as the card its type asks for. */
export function MediaCard({ media, chat }) {
  const kind = mediaKind(media.mime)
  if (kind === 'picture') return <PictureCard media={media} chat={chat} />
  if (kind === 'document') return <DocumentCard media={media} chat={chat} />
  return <PlayCard media={media} chat={chat} />
}

/** The last pictures a run of steps came back with, under its closed row. */
export function WorkStrip({ items, chat, shown }) {
  const row = useRef(null)
  const near = useNear(row)
  const { pictures, more } = stripOf(items)
  return (
    <div ref={row}>
      {pictures.length > 0 && (
        <MotionFold open={shown}>
          <div className="cm-strip">
            {near && <ChatImages images={pictures} chat={chat} label="Screenshot from this work" />}
            {more > 0 && <span className="cm-strip-more">{more} more</span>}
          </div>
        </MotionFold>
      )}
    </div>
  )
}

/** What one step put in front of the user, in the conversation itself. */
export function ShownCards({ cards, chat, onArtifact }) {
  return (
    <div className="cv-node cm-cards">
      {cards.map((card, i) => {
        if (card.type === 'media') return <MediaCard key={i} media={card} chat={chat} />
        if (card.type === 'link') return <LinkCard key={i} card={card} chat={chat} />
        return <ArtifactCard key={card.id} card={card} chat={chat} onArtifact={onArtifact} />
      })}
    </div>
  )
}
