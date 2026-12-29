// What an agent puts in front of the user, drawn in the conversation: a
// picture, sound, film or document it showed, a link, an artifact, and the
// preview a file reference opens. The plain half is chat-shown.js.
//
// A file, sound or link is one line; pictures and films are tiles in one grid
// that open large. A tile has its size before its picture arrives, so nothing
// moves. They load near the screen; sound and large films only when asked for.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  CaretLeft, CaretRight, File, FileHtml, FilePdf, FileText, Globe, ImageSquare, Play, SquaresFour, X,
} from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { usePhoneLayout } from './phone-layout.js'
import LinkCard, { useLinkHover } from './link-card.jsx'
import { BLOB_PART } from './api/daemon.js'
import { errorCopy } from './error-copy.js'
import { renderMarkdown } from './markdown.js'
import { useChatImage } from './chat-images.jsx'
import { ARTIFACT_KINDS, ArtifactView, PAGE_SANDBOX_ATTR, PAGE_STRICT_CSP, buildSandboxedPageSrcDoc } from './ArtifactPanel.jsx'
import { fileAddress, linesAround, mediaKind, mediaWord, picturesOf, runsOf, sizeLabel } from './chat-shown.js'
import { pathOf, siteOf } from './chat-sources.js'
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

/** An object URL for a blob, given back when its holder goes. */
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

/** A kept sound or film, fetched once `wanted`: its URL, how far along it is
 *  (0 to 1, null when not loading), and why it could not be had. */
function useKept(media, chat, wanted) {
  const { api, elsewhere } = useChatApi(chat)
  const [state, setState] = useState({ blob: null, part: 0, failed: null })
  const session = elsewhere ? chat.id : null
  useEffect(() => {
    if (!wanted) return undefined
    const asked = new AbortController()
    setState({ blob: null, part: 0, failed: null })
    api.blob(media.blob, {
      session, mime: media.mime, size: media.size, signal: asked.signal,
      onPart: (part) => !asked.signal.aborted && setState((was) => ({ ...was, part })),
    }).then(
      (blob) => !asked.signal.aborted && setState({ blob, part: 1, failed: null }),
      (err) => !asked.signal.aborted && setState({ blob: null, part: 0, failed: errorCopy(err) }),
    )
    return () => asked.abort()
  }, [wanted, api, session, media.blob, media.mime, media.size])
  return { url: useBlobUrl(state.blob), part: state.part, failed: state.failed }
}

const UNPLAYABLE = 'This device can’t play this file.'
const labelOf = (media) => media.caption || media.name || 'Picture'
const detailOf = (media) => [mediaWord(media.mime), sizeLabel(media.size)].filter(Boolean).join(' · ')

// ---- One line: a file, a sound, a link ----

function Line({ icon: Icon, name, detail, caption, as: Tag = 'button', children = null, ...rest }) {
  return (
    <div className="cm-entry">
      <Tag {...(Tag === 'button' ? { type: 'button' } : {})} className="cm-line-item" {...rest}>
        <Icon size={16} aria-hidden="true" />
        <span className="cm-name pv" dir="auto">{name}</span>
        <span className="cm-quiet" dir="auto">{detail}</span>
      </Tag>
      {children}
      {caption && <p className="cm-caption pv" dir="auto">{caption}</p>}
    </div>
  )
}

/// What takes the place of the line that was pressed takes the keyboard too.
const takeFocus = (element) => element?.focus({ preventScroll: true })

function SoundLine({ media, chat }) {
  const [wanted, setWanted] = useState(false)
  const [broken, setBroken] = useState(false)
  const { url, part, failed } = useKept(media, chat, wanted)
  if (url && !broken) {
    return (
      <div className="cm-entry">
        <audio ref={takeFocus} className="cm-sound" src={url} controls autoPlay aria-label={labelOf(media)} onError={() => setBroken(true)} />
        {media.caption && <p className="cm-caption pv" dir="auto">{media.caption}</p>}
      </div>
    )
  }
  const why = broken ? UNPLAYABLE : failed
  return (
    <Line icon={Play} name={media.name} caption={media.caption} disabled={broken || (wanted && !why)} aria-label={`Play ${labelOf(media)}`}
      detail={why ? <span role="alert">{why}</span> : wanted ? `Loading ${Math.round(part * 100)}%` : detailOf(media)}
      onClick={() => {
        // A second press after a failure asks again.
        if (failed) { setWanted(false); requestAnimationFrame(() => setWanted(true)) } else setWanted(true)
      }} />
  )
}

// ---- Tiles: pictures and films, side by side ----

function PictureTile({ media, chat }) {
  const { url, failed } = useChatImage(media, chat)
  if (failed) return <span className="cm-quiet" title={failed}>Picture unavailable</span>
  // A picture smaller than its tile is shown as it is, never blown up.
  return url && <img className="pv" src={url} alt="" draggable={false}
    onLoad={(e) => { if (e.target.naturalWidth < e.target.clientWidth / 2) e.target.dataset.small = '' }} />
}

function FilmTile({ media, chat }) {
  const { url, failed } = useKept(media, chat, true)
  if (failed) return <span className="cm-quiet" title={failed}>Video unavailable</span>
  return url && (
    <>
      <video className="pv" src={url} muted playsInline preload="metadata" tabIndex={-1} />
      <Play className="cm-tile-mark" size={28} weight="fill" aria-hidden="true" />
    </>
  )
}

/** Pictures and films in one grid; each opens large, with the others a step
 *  away. `most` caps the tiles, and the last one says how many more there are. */
export function Tiles({ items, chat, large = false, most = Infinity }) {
  const grid = useRef(null)
  const near = useNear(grid)
  const [open, setOpen] = useState(null)
  const drawn = items.slice(0, most)
  const more = items.length - drawn.length
  return (
    <div className="cm-tiles" data-count={large ? Math.min(drawn.length, 3) : 3} ref={grid}>
      {drawn.map((media, i) => {
        const Tile = mediaKind(media.mime) === 'video' ? FilmTile : PictureTile
        const last = more > 0 && i === drawn.length - 1
        return (
          <button key={`${media.blob}-${i}`} type="button" className="cm-tile" onClick={() => setOpen(i)}
            aria-label={`Open ${labelOf(media)}${last ? `, and ${more} more` : ''}`} title={media.caption || undefined}>
            {near && <Tile media={media} chat={chat} />}
            {last && <span className="cm-tile-more">+{more}</span>}
          </button>
        )
      })}
      {open != null && <Viewer items={items} at={open} onStep={setOpen} chat={chat} onClose={() => setOpen(null)} />}
    </div>
  )
}

function LargePicture({ media, chat }) {
  const { url, failed } = useChatImage(media, chat)
  if (failed) return <p role="alert">{failed}</p>
  return url && <img className="pv" src={url} alt={labelOf(media)} />
}

function LargeFilm({ media, chat }) {
  const [broken, setBroken] = useState(false)
  const { url, part, failed } = useKept(media, chat, true)
  if (broken || failed) return <p role="alert">{broken ? UNPLAYABLE : failed}</p>
  if (!url) return <p role="status">Loading {Math.round(part * 100)}%</p>
  return <video className="pv" src={url} controls autoPlay playsInline aria-label={labelOf(media)} onError={() => setBroken(true)} />
}

function Viewer({ items, at, onStep, chat, onClose }) {
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  useBack(true, onClose)
  const media = items[at]
  const film = mediaKind(media.mime) === 'video'
  const Large = film ? LargeFilm : LargePicture
  const step = (by) => { if (items[at + by]) onStep(at + by) }
  const onKeyDown = (e) => {
    // A film's own arrows seek.
    if (film && e.target.tagName === 'VIDEO') return
    if (e.key === 'ArrowLeft') step(-1)
    else if (e.key === 'ArrowRight') step(1)
  }
  return createPortal(
    <div className="dv-modal-backdrop cm-viewer-back" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className="cm-viewer" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={labelOf(media)} onKeyDown={onKeyDown}>
        <div className="cm-viewer-stage"><Large key={media.blob} media={media} chat={chat} /></div>
        <div className="cm-viewer-foot">
          <span className="cm-viewer-words pv" dir="auto">{media.caption || media.name}</span>
          {items.length > 1 && (
            <>
              <button type="button" onClick={() => step(-1)} aria-disabled={at === 0} aria-label="Previous"><CaretLeft size={18} aria-hidden="true" /></button>
              <span aria-live="polite">{at + 1} of {items.length}</span>
              <button type="button" onClick={() => step(1)} aria-disabled={at === items.length - 1} aria-label="Next"><CaretRight size={18} aria-hidden="true" /></button>
            </>
          )}
          <button type="button" onClick={onClose} aria-label="Close"><X size={18} aria-hidden="true" /></button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

/** A film too large to fetch unasked: a line that opens it. */
function FilmLine({ media, chat }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <Line icon={Play} name={media.name} detail={detailOf(media)} caption={media.caption} onClick={() => setOpen(true)} />
      {open && <Viewer items={[media]} at={0} onStep={() => {}} chat={chat} onClose={() => setOpen(false)} />}
    </>
  )
}

/** A picture on the web that a reply names. The site is asked, by the
 *  daemon, only when the user presses the line. */
export function WebPicture({ url, alt, chat }) {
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
  if (picture) {
    return (
      <div className="cm-tiles" data-count={1}>
        <a ref={takeFocus} className="cm-tile" href={url} target="_blank" rel="noopener noreferrer" aria-label={`${alt || 'Picture'}. Open it at ${siteOf(url)}`}>
          <img className="pv" src={picture} alt="" draggable={false} />
        </a>
      </div>
    )
  }
  return <Line icon={ImageSquare} name={alt || 'Picture'} onClick={load} disabled={state.busy}
    detail={state.failed ? <span role="alert">{state.failed}</span> : state.busy ? 'Loading' : `Load from ${siteOf(url)}`} />
}

// ---- Documents and the file preview ----

const DOCUMENT_ICONS = { 'application/pdf': FilePdf, 'text/html': FileHtml, 'text/markdown': FileText, 'text/plain': FileText }

function DocumentLine({ media, chat }) {
  const { api, elsewhere } = useChatApi(chat)
  const [open, setOpen] = useState(false)
  const Icon = DOCUMENT_ICONS[media.mime] ?? File
  const load = useCallback(
    (signal) => api.blob(media.blob, { session: elsewhere ? chat.id : null, mime: media.mime, size: media.size, signal }),
    [api, elsewhere, chat.id, media.blob, media.mime, media.size],
  )
  return (
    <>
      <Line icon={Icon} name={media.name} detail={detailOf(media)} caption={media.caption} onClick={() => setOpen(true)} />
      {open && <PreviewDialog title={media.name} load={load} onClose={() => setOpen(false)} />}
    </>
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
  const phone = usePhoneLayout()
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  useBack(true, onClose)
  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className="dv-modal cm-preview" data-phone-screen={phone ? '' : undefined} ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={`Preview ${title}`}>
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
// `still` is a small preview: it shows the top of the page and no scrollbar.
export function StrictPage({ html, title, className, still = false }) {
  const doc = useMemo(() => `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${PAGE_STRICT_CSP}">${html}`, [html])
  return <iframe className={className} title={title} sandbox={PAGE_SANDBOX_ATTR} referrerPolicy="no-referrer" scrolling={still ? 'no' : undefined} srcDoc={doc} />
}

// ---- Links ----

function LinkLine({ card, chat }) {
  const { api } = useChatApi(chat)
  const row = useRef(null)
  const hover = useLinkHover(row)
  return (
    <div ref={row} {...hover.on}>
      <Line as="a" icon={Globe} name={siteOf(card.url)} detail={<span dir="ltr">{pathOf(card.url)}</span>} caption={card.caption}
        href={card.url} target="_blank" rel="noopener noreferrer" data-cite="" />
      {hover.link && <LinkCard hover={hover} api={api} chat={chat} />}
    </div>
  )
}

// ---- Artifacts ----

// These are something to look at. A document or a sheet is something to open.
const LOOKED_AT = new Set(['page', 'slides', 'dashboard', 'diagram'])

function ArtifactFace({ bundle, still }) {
  const { meta, content } = bundle
  const page = useMemo(() => (meta.kind === 'page' ? buildSandboxedPageSrcDoc(content, meta.title) : null), [meta, content])
  if (page != null) return <StrictPage className="cm-artifact-page" html={page} title={meta.title} still={still} />
  return <ArtifactView meta={meta} content={content} />
}

const GONE = 'No longer kept'

// The chats that draw no page unasked, as their daemon last said: such a
// page's tile takes no room while its answer is on the way.
const quietChats = new Set()

function ArtifactEntry({ card, chat, onArtifact }) {
  const { api, elsewhere } = useChatApi(chat)
  const entry = useRef(null)
  const near = useNear(entry)
  const [{ bundle, onClick }, setFound] = useState({ bundle: null, onClick: null })
  const [failed, setFailed] = useState(null)
  const [open, setOpen] = useState(false)
  const [asks, setAsks] = useState(0)
  const gone = failed === GONE
  useEffect(() => {
    if (!near) return undefined
    const asked = new AbortController()
    setFailed(null)
    api.call('GET', `/artifacts/${encodeURIComponent(card.id)}?chat=${encodeURIComponent(chat.id)}`, null, { signal: asked.signal }).then(
      (answer) => {
        if (asked.signal.aborted) return
        // A page can reach the web once it is drawn, so the daemon says
        // whether this one waits for a click.
        const onClick = answer?.page_on_click !== false
        if (onClick) quietChats.add(chat.id)
        else quietChats.delete(chat.id)
        setFound({ bundle: answer?.artifact ?? null, onClick })
        setFailed(answer?.artifact ? null : GONE)
      },
      (err) => !asked.signal.aborted && setFailed(err?.status === 404 ? GONE : errorCopy(err)),
    )
    return () => asked.abort()
    // A new version is a new look at the same artifact.
  }, [near, api, chat.id, card.id, card.version, asks])
  const title = bundle?.meta.title ?? card.title
  const page = (bundle?.meta.kind ?? card.kind) === 'page'
  const tile = LOOKED_AT.has(card.kind) && !failed && !(page && (onClick ?? quietChats.has(chat.id)))
  const kind = ARTIFACT_KINDS.find((row) => row.id === card.kind)?.label ?? 'Artifact'
  // The canvas works on this device's artifacts; another device's is read here.
  const openIt = () => (failed ? setAsks(asks + 1) : elsewhere || !onArtifact ? setOpen(true) : onArtifact(card))
  return (
    <div ref={entry}>
      <Line icon={SquaresFour} name={title} detail={failed ?? kind} caption={card.caption} onClick={openIt} disabled={gone}>
        {tile && (
          <div className="cm-tiles" data-count={1}>
            <button type="button" className="cm-tile" onClick={openIt} aria-label={`Open ${title}`} tabIndex={-1}>
              <span className="cm-artifact-scale pv" inert aria-hidden="true">{bundle && <ArtifactFace bundle={bundle} still />}</span>
            </button>
          </div>
        )}
      </Line>
      {open && bundle && <Dialog title={title} onClose={() => setOpen(false)}><ArtifactFace bundle={bundle} /></Dialog>}
    </div>
  )
}

// ---- Everything together ----

/** Whether a kept file is a tile: a picture, or a film small enough to fetch
 *  before anyone asks to see it. */
export function isTile(media) {
  const kind = mediaKind(media.mime)
  return kind === 'picture' || (kind === 'video' && media.size <= BLOB_PART)
}

/** Kept files in the order given, neighbours that are tiles in one grid. */
export function MediaEntries({ items, chat }) {
  return runsOf(items, isTile).map((run, i) => {
    if (run.tiles) {
      return (
        <div key={i} className="cm-entry">
          <Tiles items={run.items} chat={chat} large />
          {run.items.length === 1 && run.items[0].caption && <p className="cm-caption pv" dir="auto">{run.items[0].caption}</p>}
        </div>
      )
    }
    const media = run.items[0]
    const Entry = { audio: SoundLine, video: FilmLine }[mediaKind(media.mime)] ?? DocumentLine
    return <Entry key={i} media={media} chat={chat} />
  })
}

/// How many tiles a work row shows before it counts the rest.
const WORK_TILES = 6

/** The pictures a run of steps came back with, under its row. */
export function WorkTiles({ items, chat }) {
  const pictures = picturesOf(items)
  if (!pictures.length) return null
  return <Tiles items={pictures} chat={chat} most={WORK_TILES} />
}

/** What the agent put in front of the user, in the conversation itself. */
export function ShownCards({ cards, chat, onArtifact }) {
  return (
    <div className="cv-node cm-shown">
      {runsOf(cards, (card) => card.type === 'media').map((run, i) => {
        if (run.tiles) return <MediaEntries key={i} items={run.items} chat={chat} />
        const card = run.items[0]
        return card.type === 'link' ? <LinkLine key={i} card={card} chat={chat} />
          : <ArtifactEntry key={card.id} card={card} chat={chat} onArtifact={onArtifact} />
      })}
    </div>
  )
}
