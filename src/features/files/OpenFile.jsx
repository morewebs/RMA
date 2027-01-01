// One open file: its words to read and change, or what it looks like.

import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowClockwise, ArrowLeft, CaretLeft, CaretRight, DotsThree, X } from '@phosphor-icons/react'
import { PhoneBack, usePhoneHeader } from '../../phone/PhoneHeader.jsx'
import { renderMarkdown } from '../../markdown.js'
import { StrictPage } from '../../chat-media.jsx'
import PicturePreview from '../../PicturePreview.jsx'
import { isAway, readWhole, fileProblem } from './client.js'
import { drafts } from './drafts.js'
import { joinPath } from './paths.js'
import { kindOf, looksLike, mimeOf, readsAsText, sizeWord } from './rows.js'
import { swipeFile } from './swipe-file.js'
import { useStore } from './use-store.js'

const Editor = lazy(() => import('./Editor.jsx'))
const TEXT_MOST = 2 * 1024 * 1024
const PIECE = 256 * 1024
/** Loaded as soon as it is opened, and the most that is held to be shown at all. */
const AT_ONCE = { picture: 40 * 1024 * 1024, video: 8 * 1024 * 1024, sound: 8 * 1024 * 1024, pdf: 25 * 1024 * 1024 }
const HOLDS = 300 * 1024 * 1024
const AGAIN_MS = 4000

function useLate(on, ms = 300) {
  const [late, setLate] = useState(false)
  useEffect(() => {
    if (!on) { setLate(false); return undefined }
    const timer = setTimeout(() => setLate(true), ms)
    return () => clearTimeout(timer)
  }, [on, ms])
  return on && late
}

export function Loading({ on = true, children = 'Loading' }) {
  return useLate(on) ? <p className="fm-note" role="status">{children}</p> : null
}

const didNotAnswer = (error) => Boolean(error) && error !== 'none' && isAway(error)

/** A machine that is away is asked again until it answers. */
function useAgain(error, ask) {
  const away = didNotAnswer(error)
  const again = useRef(ask)
  again.current = ask
  useEffect(() => {
    if (!away) return undefined
    const timer = setInterval(() => again.current(), AGAIN_MS)
    return () => clearInterval(timer)
  }, [away])
}

/** Why a file is not shown. */
function Trouble({ error, machineName }) {
  if (!didNotAnswer(error)) return <p className="fm-note" role="alert">{fileProblem(error)}</p>
  return <div className="fm-note" role="status"><p><span className="pv">{machineName}</span> does not answer.</p><p className="fm-quiet">The file opens here as soon as it is back.</p></div>
}

export default function OpenFile({ client, machine, machineName, folder, row, line, phone, compact, beside, gone, onClose, onLeave = null, onSaved, onAsk, onMenu, onDownload, among = null }) {
  const path = joinPath(folder, row.name)
  const text = readsAsText(row.name)
  const kind = kindOf(row.name)
  // The heading's buttons are the open file's own, so they come from it.
  const [tools, setTools] = useState(null)
  // In the list's place it takes the keyboard too, so Escape leads back.
  const section = useRef(null)
  useEffect(() => { if (!beside && !phone) section.current.focus({ preventScroll: true }) }, [beside, phone])
  const swipe = useRef(null)
  swipe.current = { among, onClose }
  useEffect(() => {
    if (!phone) return undefined
    return swipeFile(section.current, {
      near: () => { const { among: all } = swipe.current; return { before: all?.at > 0, after: Boolean(all) && all.at < all.count - 1 } },
      go: (by) => swipe.current.among?.step(by),
      back: () => swipe.current.onClose(),
    })
  }, [phone])
  const header = usePhoneHeader()
  // `among` says which of the folder's pictures this is, and leads to the others.
  const steps = among && (
    <span className="fm-steps">
      {!phone && <button type="button" className="fm-btn" aria-label="Previous picture" title="Previous picture (Left)" disabled={!among.at} onClick={() => among.step(-1)}><CaretLeft size={14} /></button>}
      <span>{among.at + 1} of {among.count}</span>
      {!phone && <button type="button" className="fm-btn" aria-label="Next picture" title="Next picture (Right)" disabled={among.at === among.count - 1} onClick={() => among.step(1)}><CaretRight size={14} /></button>}
    </span>
  )
  const actions = <button type="button" className={header ? 'ph-btn' : 'fm-btn'} aria-label={`Actions for ${row.name}`} title="File actions" aria-haspopup="menu" onClick={(event) => onMenu({ anchor: event.currentTarget }, row)}><DotsThree size={phone ? 20 : 16} weight="bold" /></button>
  return (
    <section className="fm-file" ref={section} tabIndex={-1} aria-label={row.name}>
      {header ? <>
        <PhoneBack onBack={onClose} />
        {createPortal(<h1 className="ph-name fm-ph-name pv">{row.name}</h1>, header.title)}
        {createPortal(<span className="fm fm--phone fm-ph-tools">{steps}{tools}{actions}</span>, header.actions)}
      </> : <header className="fm-file-head">
        {!beside && <button type="button" className="fm-btn" aria-label="Back to the folder" title="Back to the folder" onClick={onClose}><ArrowLeft size={phone ? 20 : 16} /></button>}
        <h2 className="pv" title={path}>{row.name}</h2>
        <span className="fm-file-tools">{steps}{tools}</span>
        {actions}
        {beside && <button type="button" className="fm-btn" aria-label="Close the file" title="Close the file" onClick={onClose}><X size={14} /></button>}
        {onLeave && <button type="button" className="fm-btn" aria-label="Close files" title="Close files" onClick={onLeave}><X size={phone ? 20 : 14} /></button>}
      </header>}
      {gone ? <p className="fm-note">{row.name} is not there any more.</p>
        : text || kind === 'text' ? (
          <TextFile key={path} client={client} machine={machine} machineName={machineName} path={path} row={row} line={line} phone={phone} compact={compact} setTools={setTools} onSaved={onSaved} onAsk={onAsk} onDownload={onDownload} onLeave={() => section.current?.focus({ preventScroll: true })} />
        ) : <Look key={path} client={client} machineName={machineName} path={path} row={row} kind={kind} onDownload={onDownload} among={among} />}
    </section>
  )
}

function useRaw(client, path, row, wanted) {
  const [state, setState] = useState({ url: null, part: 0, error: null })
  const [tries, setTries] = useState(0)
  const { size, modified_ms: modified, name } = row
  useEffect(() => {
    if (!wanted) return undefined
    const stop = new AbortController()
    let made = null
    setState((was) => ({ ...was, part: 0 }))
    readWhole(client, { path, size, modified_ms: modified }, { signal: stop.signal, onPart: (part) => !stop.signal.aborted && setState((was) => ({ ...was, part, error: null })) })
      .then((parts) => {
        if (stop.signal.aborted) return
        made = URL.createObjectURL(new Blob(parts, { type: mimeOf(name) }))
        setState({ url: made, part: size, error: null })
      }, (error) => { if (!stop.signal.aborted) setState({ url: null, part: 0, error }) })
    return () => { stop.abort(); if (made) setTimeout(() => URL.revokeObjectURL(made), 1000) }
  }, [client, path, size, modified, name, wanted, tries])
  useAgain(state.error, () => setTries((n) => n + 1))
  return state
}

function Picture({ url, row, among, onError }) {
  const box = useRef(null)
  useEffect(() => { box.current.focus({ preventScroll: true }) }, [])
  return (
    <div className="fm-look" data-picture-keys="" tabIndex={-1} ref={box} onKeyDown={(event) => {
      const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key]
      if (step && among) { event.preventDefault(); among.step(step) }
    }}><PicturePreview src={url} alt={row.name} onError={onError} /></div>
  )
}

function Look({ client, machineName, path, row, kind, onDownload, among }) {
  const shows = kind in AT_ONCE && row.size <= HOLDS
  const [asked, setAsked] = useState(false)
  const now = shows && (asked || row.size <= AT_ONCE[kind])
  const { url, part, error } = useRaw(client, path, row, now)
  const [broken, setBroken] = useState(false)
  if (!shows || broken) {
    return <Plain row={row} onDownload={onDownload}>{broken ? 'This device cannot show this file.' : kind in AT_ONCE ? 'This file is too large to show here.' : 'There is no preview for this kind of file.'}</Plain>
  }
  if (!now) return <div className="fm-note"><p>{sizeWord(row.size)}</p><button type="button" className="fm-act" onClick={() => setAsked(true)}>{kind === 'pdf' || kind === 'picture' ? 'Show it' : 'Play it'}</button></div>
  if (error) return <Trouble error={error} machineName={machineName} />
  if (!url) return <Loading>{row.size > 1024 * 1024 ? `Loading, ${sizeWord(part)} of ${sizeWord(row.size)}` : 'Loading'}</Loading>
  const failed = () => setBroken(true)
  if (kind === 'picture') return <Picture url={url} row={row} among={among} onError={failed} />
  if (kind === 'video') return <div className="fm-look"><video className="pv" src={url} controls playsInline autoPlay={asked} onError={failed} /></div>
  if (kind === 'sound') return <div className="fm-look fm-look--sound"><audio src={url} controls autoPlay={asked} onError={failed} /></div>
  if (navigator.pdfViewerEnabled === false) return <Plain row={row} onDownload={onDownload}>This device cannot show a PDF here.</Plain>
  return <iframe className="fm-page" src={url} title={row.name} />
}

function Plain({ row, onDownload, children }) {
  return (
    <div className="fm-note">
      <p>{children}</p>
      <p className="fm-quiet">{sizeWord(row.size)}</p>
      {onDownload && <button type="button" className="fm-act" onClick={onDownload}>Download</button>}
    </div>
  )
}

const lines = (text) => text.replace(/\r\n?/g, '\n')

function TextFile({ client, machine, machineName, path, row, line, phone, compact, setTools, onSaved, onAsk, onDownload, onLeave }) {
  const looks = looksLike(row.name)
  const [held, setHeld] = useState(null)
  const [error, setError] = useState(null)
  const [round, setRound] = useState(0)
  const draft = useStore(drafts, () => drafts.read(machine, path))
  const [asText, setAsText] = useState(!looks || Boolean(line))
  const [editing, setEditing] = useState(!phone)
  const [saving, setSaving] = useState(false)
  const [saved, setSaved] = useState(false)
  const [problem, setProblem] = useState(null)
  // What the file holds now, when it is not what the draft began from.
  const [theirs, setTheirs] = useState(null)
  const [comparing, setComparing] = useState(false)
  const [picked, setPicked] = useState(null)
  const editor = useRef(null)
  const large = row.size > TEXT_MOST

  const read = useCallback(async (signal) => {
    try {
      const answer = await client.text(path, { signal })
      if (signal?.aborted) return
      const mine = drafts.read(machine, path)
      setHeld(answer)
      setError(null)
      if (mine && mine.stamp !== answer.stamp) setTheirs(answer)
      else setTheirs(null)
      setRound((n) => n + 1)
    } catch (err) {
      if (!signal?.aborted) setError(err)
    }
  }, [client, path, machine])
  // Read when it is opened, and again whenever the folder says it changed.
  const own = useRef(null)
  useEffect(() => {
    if (large || own.current === row.modified_ms) return undefined
    const stop = new AbortController()
    void read(stop.signal)
    return () => stop.abort()
  }, [read, row.modified_ms, large])
  useAgain(error, () => void read())
  // A save that nobody answered is told until the machine is back.
  useAgain(problem, () => { client.about(path).then(() => setProblem(null), () => {}) })
  // The button that was pressed goes away, and the keyboard goes back to the text.
  const settles = useRef(false)
  useEffect(() => {
    if (!settles.current || saving) return
    settles.current = false
    const at = document.activeElement
    if (at && at !== document.body && at.isConnected) return
    if (phone) onLeave()
    else editor.current?.focus()
  })

  const content = draft?.content ?? held?.content ?? ''
  const dirty = Boolean(draft)
  const change = (next) => {
    setSaved(false)
    setProblem(null)
    // The editor counts only \n; the machine gives the file its own line ends back.
    drafts.write(machine, path, next === lines(held.content) ? null : { content: next, stamp: drafts.read(machine, path)?.stamp ?? held.stamp })
  }
  const save = async (stamp) => {
    const mine = drafts.read(machine, path)
    if (!mine || saving) return
    setSaving(true)
    settles.current = true
    setProblem(null)
    try {
      const answer = await client.save(path, mine.content, stamp ?? mine.stamp)
      own.current = answer.modified_ms
      setHeld((was) => ({ ...was, ...answer, content: mine.content }))
      setTheirs(null)
      setComparing(false)
      // Letters typed while it was being saved are still to be saved.
      const now = drafts.read(machine, path)
      drafts.write(machine, path, now && now.content !== mine.content ? { ...now, stamp: answer.stamp } : null)
      setSaved(true)
      onSaved?.(answer)
    } catch (err) {
      if (err?.code === 'changed') await client.text(path).then(setTheirs, setProblem)
      else setProblem(err)
    } finally {
      setSaving(false)
    }
  }
  const useTheirs = () => {
    settles.current = true
    drafts.write(machine, path, null)
    setHeld(theirs)
    setTheirs(null)
    setComparing(false)
    setRound((n) => n + 1)
  }
  const readOnly = Boolean(held?.read_only) || (phone && !editing) || comparing

  const latest = useRef(null)
  latest.current = { save, setAsText, setEditing }
  useEffect(() => {
    setTools(
      <>
        {looks && held && <button type="button" className="fm-act fm-act--quiet" aria-pressed={asText} onClick={() => latest.current.setAsText(!asText)}>{asText ? 'Preview' : 'Text'}</button>}
        {held && phone && asText && !editing && !held.read_only && <button type="button" className="fm-act fm-act--quiet" onClick={() => { latest.current.setEditing(true); requestAnimationFrame(() => editor.current?.focus()) }}>Edit</button>}
        {(dirty || saving) && <button type="button" className="fm-act fm-act--main" disabled={saving || Boolean(theirs)} title="Ctrl+S" onMouseDown={(event) => event.preventDefault()} onClick={() => latest.current.save()}>{saving ? 'Saving' : 'Save'}</button>}
        {!dirty && !saving && saved && <span className="fm-quiet" role="status">Saved</span>}
      </>,
    )
    return () => setTools(null)
  }, [setTools, looks, held, phone, asText, editing, dirty, saving, saved, theirs])

  const preview = useMemo(() => (looks && !asText && kindOf(row.name) === 'words' ? renderMarkdown(content) : null), [looks, asText, row.name, content])

  if (large || error?.code === 'refused') return <LongText client={client} machineName={machineName} path={path} row={row} said={large ? null : fileProblem(error)} onDownload={onDownload} />
  if (!held) return error ? <Trouble error={error} machineName={machineName} /> : <Loading />
  const span = picked && (picked.from === picked.to ? `line ${picked.from}` : `lines ${picked.from} to ${picked.to}`)
  return (
    <>
      {theirs && (
        <div className="fm-bar" role="alert">
          <p>{comparing ? <><b data-bad="">Red</b> is on {machineName}. <b data-good="">Green</b> is yours.</> : `${row.name} changed on the machine while you were editing.`}</p>
          <span>
            <button type="button" className="fm-act" aria-pressed={comparing} onClick={() => { setAsText(true); setComparing((now) => !now) }}>{comparing ? 'Stop comparing' : 'Compare'}</button>
            <button type="button" className="fm-act" onClick={() => save(theirs.stamp)}>Keep mine</button>
            <button type="button" className="fm-act" onClick={useTheirs}>Use theirs</button>
          </span>
        </div>
      )}
      {(problem || (held.read_only && asText) || held.encoding) && (
        <p className="fm-bar fm-bar--quiet" role={problem ? 'alert' : undefined} data-bad={problem ? '' : undefined}>
          {problem ? `${fileProblem(problem, machineName)}${isAway(problem) ? ' Your changes are kept here.' : ''}` : held.read_only ? 'You can read this file, not change it.' : `This file is in ${held.encoding}, and stays that way when you save it.`}
        </p>
      )}
      {asText ? (
        <Suspense fallback={<Loading />}>
          <Editor handle={editor} name={row.name} value={content} round={round} readOnly={readOnly} against={comparing ? theirs.content : null} line={line} wrap={phone || compact || kindOf(row.name) === 'words'}
            label={`Text of ${row.name}`} onChange={change} onSave={() => (theirs ? null : save())} onSelect={setPicked} onLeave={onLeave} />
        </Suspense>
      ) : kindOf(row.name) === 'words' ? <div className="fm-words cv-agent pv" tabIndex={0} role="region" aria-label={row.name} dangerouslySetInnerHTML={{ __html: preview }} />
        : row.name.toLowerCase().endsWith('.svg') ? <Svg text={content} name={row.name} />
          : <StrictPage className="fm-page" html={content} title={row.name} />}
      {picked && asText && onAsk && (
        <button type="button" className="fm-act fm-ask" onMouseDown={(event) => event.preventDefault()} onClick={() => onAsk({ path, ...picked })}>Ask about {span}</button>
      )}
    </>
  )
}

// As a picture an SVG runs nothing and fetches nothing.
function Svg({ text, name }) {
  const [url, setUrl] = useState(null)
  useEffect(() => {
    const made = URL.createObjectURL(new Blob([text], { type: 'image/svg+xml' }))
    setUrl(made)
    return () => URL.revokeObjectURL(made)
  }, [text])
  return <div className="fm-look" data-picture-keys="">{url && <PicturePreview key={url} src={url} alt={name} />}</div>
}

/** A log or a dump that is too long to edit here: its end, or its beginning. */
function LongText({ client, machineName, path, row, said, onDownload }) {
  const [part, setPart] = useState('end')
  const [state, setState] = useState({ text: null, error: null })
  const [tries, setTries] = useState(0)
  const box = useRef(null)
  useAgain(state.error, () => setTries((n) => n + 1))
  useEffect(() => {
    const stop = new AbortController()
    client.about(path, { signal: stop.signal }).then(async ({ size, modified_ms: modified }) => {
      const from = part === 'end' ? Math.max(0, size - PIECE) : 0
      const bytes = size ? await client.read(path, from, Math.min(PIECE, size), modified, stop.signal) : new Uint8Array(0)
      if (stop.signal.aborted) return
      // Only words: a stray zero byte says that it is something else.
      if (bytes.subarray(0, 4096).includes(0)) return setState({ text: null, error: 'none' })
      let text = new TextDecoder().decode(bytes)
      if (from > 0) text = text.slice(text.indexOf('\n') + 1)
      else if (size > PIECE) text = text.slice(0, text.lastIndexOf('\n') + 1)
      setState({ text, error: null, all: size <= PIECE })
      requestAnimationFrame(() => { if (box.current) box.current.scrollTop = part === 'end' ? box.current.scrollHeight : 0 })
    }).catch((error) => { if (!stop.signal.aborted) setState({ text: null, error }) })
    return () => stop.abort()
  }, [client, path, part, tries, row.modified_ms])
  if (didNotAnswer(state.error)) return <Trouble error={state.error} machineName={machineName} />
  if (state.error) return <Plain row={row} onDownload={onDownload}>{state.error === 'none' ? said ?? 'There is no preview for this kind of file.' : fileProblem(state.error)}</Plain>
  if (state.text === null) return <Loading />
  return (
    <>
      <div className="fm-bar fm-bar--quiet">
        <p>{state.all ? said : `${sizeWord(row.size)}. This is the ${part === 'end' ? 'end' : 'beginning'} of it.`}</p>
        {!state.all && (
          <span>
            <button type="button" className="fm-act fm-act--quiet" onClick={() => setPart(part === 'end' ? 'start' : 'end')}>{part === 'end' ? 'Show the beginning' : 'Show the end'}</button>
            <button type="button" className="fm-btn" aria-label="Read it again" title="Read it again" onClick={() => setTries((n) => n + 1)}><ArrowClockwise size={14} /></button>
          </span>
        )}
      </div>
      <pre className="fm-long pv" ref={box} tabIndex={0} dir="ltr">{state.text}</pre>
    </>
  )
}
