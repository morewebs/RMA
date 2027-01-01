// Pictures in a chat - what the user attached, what another agent sent with
// its brief or report, what an agent's tool answered with (a screenshot of a
// page) - live in the blob store of the device that runs the chat, never in
// the transcript. Each is fetched with the token (an <img> can't send one)
// into an object URL that lasts as long as the console and is shared by
// every card showing it: a picture is named by its hash, so it never changes.

import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretLeft, CaretRight, ImageBroken, X } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import PicturePreview from './PicturePreview.jsx'
import { pictureKey, pictureMissing } from './chat-pictures.js'
import './devices.css'
import './chat-media.css'

const pictureCache = new Map()

function loadPicture(api, image, session) {
  const key = pictureKey(api.pictures ?? api.prefix, session, image.blob)
  let pending = pictureCache.get(key)
  if (!pending) {
    pending = api.blob(image.blob, { session, mime: image.mime, size: image.size }).then((bytes) => ({ bytes, url: URL.createObjectURL(bytes) }))
    // A picture that couldn't be fetched (its device offline) is asked
    // for again the next time it shows.
    pending.catch(() => pictureCache.delete(key))
    pictureCache.set(key, pending)
  }
  return pending
}

/**
 * A chat's picture: `{ url, bytes, failed }`, url null while it
 * loads, failed the sentence when it could not be fetched. A chat that runs
 * on another device is asked through that device (its chat-scoped route
 * answers only that chat's pictures).
 */
export function useChatImage(image, chat) {
  const { apiFor, thisDevice } = useConsole()
  const elsewhere = chat?.executor && chat.executor !== thisDevice ? chat.executor : null
  const [state, setState] = useState({ url: null, failed: null })
  useEffect(() => {
    let live = true
    setState({ url: null, failed: null })
    loadPicture(apiFor(elsewhere), image, elsewhere ? chat.id : null)
      .then((picture) => live && setState({ ...picture, failed: null }))
      .catch((err) => live && setState({ url: null, failed: pictureMissing(err, Boolean(elsewhere)) }))
    return () => {
      live = false
    }
    // The fetch follows the picture and where the chat runs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [image.blob, elsewhere, chat?.id, apiFor])
  return state
}

function Thumb({ image, chat, label, onOpen }) {
  const { url, failed } = useChatImage(image, chat)
  if (failed) {
    return (
      <span className="ci-missing" title={failed}>
        <ImageBroken size={14} />
        Picture unavailable
      </span>
    )
  }
  return (
    <button type="button" className="ci-thumb" onClick={onOpen} disabled={!url} title="See it large">
      {url ? <img className="pv" src={url} alt={label} draggable={false} /> : <span className="ci-wait" />}
    </button>
  )
}

/** One viewer for a draft, a sent picture and a tool's pictures or films. */
export function MediaViewer({ label, caption, at = 0, count = 1, onStep, onClose, children }) {
  const panelRef = useRef(null)
  useBack(true, onClose)
  useDialog(panelRef, onClose)
  const step = (by) => {
    if (at + by < 0 || at + by >= count) return
    // A focused image tool goes away when we step to the next item.
    if (document.activeElement.closest('.picture-tools')) panelRef.current.focus({ preventScroll: true })
    onStep(at + by)
  }
  const onKeyDown = (event) => {
    if (event.target.tagName === 'VIDEO') return
    if (event.key === 'ArrowLeft') step(-1)
    else if (event.key === 'ArrowRight') step(1)
  }
  // The stage fills the screen even for a narrow portrait. Only the actual
  // media, caption and controls should keep the viewer open.
  const dismiss = (event) => {
    if (!event.target.closest('img, video, button, .cm-viewer-head, .picture-tools, [role="alert"]')) onClose()
  }
  return createPortal(
    <div className="dv-modal-backdrop cm-viewer-back" onClick={dismiss}>
      <div className="cm-viewer" data-picture-keys="" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={label} onKeyDown={onKeyDown}>
        <div className="cm-viewer-head">
          <span className="cm-viewer-words pv" dir="auto">{caption || label}</span>
          {count > 1 && (
            <>
              <button type="button" onClick={() => step(-1)} aria-disabled={at === 0} aria-label="Previous" title="Previous (Left)"><CaretLeft size={18} aria-hidden="true" /></button>
              <span aria-live="polite">{at + 1} of {count}</span>
              <button type="button" onClick={() => step(1)} aria-disabled={at === count - 1} aria-label="Next" title="Next (Right)"><CaretRight size={18} aria-hidden="true" /></button>
            </>
          )}
          <button type="button" data-dialog-initial="" onClick={onClose} aria-label="Close" title="Close (Esc)"><X size={20} aria-hidden="true" /></button>
        </div>
        <div className="cm-viewer-stage" key={at}>{children}</div>
      </div>
    </div>,
    document.body,
  )
}

export function LargePicture({ image, chat, label }) {
  const { url, bytes, failed } = useChatImage(image, chat)
  if (failed) return <p role="alert">{failed}</p>
  return url && <PicturePreview key={url} src={url} alt={label} original={bytes} name={image.name} />
}

export function DraftViewer({ pictures, at, onSelect, onClose }) {
  const picture = pictures[at]
  const label = picture.name || picture.label || 'Attached picture'
  return (
    <MediaViewer label={label} at={at} count={pictures.length} onStep={(i) => onSelect(pictures[i].id)} onClose={onClose}>
      <PicturePreview key={picture.id} src={picture.dataUrl} alt={label} />
    </MediaViewer>
  )
}

/**
 * A row of a message's or a tool result's pictures, each opening large on
 * a click. `label` names them for screen readers ("Screenshot").
 */
export function ChatImages({ images, chat, label = 'Picture' }) {
  const [open, setOpen] = useState(null)
  if (!images?.length) return null
  return (
    <div className="ci-strip">
      {images.map((image, i) => (
        <Thumb
          key={`${image.blob}-${i}`}
          image={image}
          chat={chat}
          label={images.length > 1 ? `${label} ${i + 1}` : label}
          onOpen={() => setOpen(i)}
        />
      ))}
      {open != null && images[open] && (
        <MediaViewer label={label} at={open} count={images.length} onStep={setOpen} onClose={() => setOpen(null)}>
          <LargePicture key={images[open].blob} image={images[open]} chat={chat} label={label} />
        </MediaViewer>
      )}
    </div>
  )
}

/** The pictures of a message that is still on its way, from the box it left. */
export function HeldPictures({ items }) {
  const [preview, setPreview] = useState(null)
  const pictures = items.filter((item) => item.kind === 'image' && item.dataUrl)
  const at = pictures.findIndex((item) => item.id === preview)
  if (!pictures.length) return null
  return (
    <div className="ci-strip">
      {pictures.map((item) => (
        <button key={item.id} type="button" className="ci-thumb" onClick={() => setPreview(item.id)}>
          <img className="pv" src={item.dataUrl} alt={item.name || 'Attached picture'} />
        </button>
      ))}
      {at >= 0 && <DraftViewer pictures={pictures} at={at} onSelect={setPreview} onClose={() => setPreview(null)} />}
    </div>
  )
}

/** A kept picture as a data URL, for putting it back in a composer. */
export async function chatImageDataUrl(api, image, session = null) {
  const bytes = await api.blob(image.blob, { session, mime: image.mime })
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(reader.result)
    reader.onerror = () => reject(reader.error)
    reader.readAsDataURL(bytes)
  })
}
