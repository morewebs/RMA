import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { ArrowDown } from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import { harnessName } from './harness-names.js'
import { renderMarkdown } from './markdown.js'
import { handleCodeCopy } from './md-copy.js'
import { useLanguage } from './i18n/react.jsx'
import './md-copy.css'
import { appendNativeHistory, shouldFollowLive } from './state/native-chats.js'
import './native-chats.css'

const EMPTY_HISTORY = { items: [], before: null, next: null, gaps: 0 }

const NativeMessage = memo(function NativeMessage({ item }) {
  const { lang } = useLanguage()
  const html = useMemo(() => item.role === 'assistant' ? renderMarkdown(item.text) : '', [item.role, item.text, lang])
  if (item.role === 'tool') return <p className="native-tool-item">Tool activity <span>· Details in the original App</span></p>
  return (
    <article className={'native-message native-message-' + item.role}>
      <span className="native-speaker">{item.role === 'user' ? 'You' : 'Assistant'}</span>
      {item.role === 'assistant'
        ? <div className="cv-agent pv" onClick={handleCodeCopy} dangerouslySetInnerHTML={{ __html: html }} />
        : <div className="native-message-text pv">{item.text}</div>}
      {item.limited && <small>Some content is only available in the original App.</small>}
    </article>
  )
})

export default function NativeChatTranscript({ api, row, revision }) {
  const [history, setHistory] = useState(EMPTY_HISTORY)
  const [error, setError] = useState(null)
  const [retry, setRetry] = useState(0)
  const [paging, setPaging] = useState(false)
  const [newMessages, setNewMessages] = useState(false)
  const rail = useRef(null)
  const applied = useRef(history)
  const scroll = useRef(null)
  const olderRequest = useRef(null)
  applied.current = history

  useEffect(() => () => olderRequest.current?.abort(), [])
  useEffect(() => {
    if (row.conflict) return undefined
    const controller = new AbortController()
    const { signal } = controller
    const options = { signal }
    async function read() {
      const after = applied.current.next
      let page
      let replace = !after
      try {
        page = await api.nativeChatHistory(row.id, { after }, options)
      } catch (err) {
        if (err.status !== 409 || signal.aborted) throw err
        page = await api.nativeChatHistory(row.id, {}, options)
        replace = true
      }
      let items = page.items
      let before = page.before
      let gaps = page.gaps
      let next = page.next
      // The latest persisted records may be bookkeeping only. Look a few
      // pages back on first open so there's usually something to read.
      for (let n = 0; replace && !items.length && before && n < 4; n += 1) {
        const older = await api.nativeChatHistory(row.id, { before }, options)
        items = older.items
        before = older.before
        gaps += older.gaps
      }
      for (let n = 0; !replace && page.more && n < 16; n += 1) {
        page = await api.nativeChatHistory(row.id, { after: next }, options)
        items = appendNativeHistory(items, page.items)
        next = page.next
        gaps += page.gaps
      }
      if (signal.aborted) return
      if (replace || (items.length && rail.current && shouldFollowLive(rail.current))) {
        scroll.current = { type: 'bottom' }
      } else if (items.length) {
        setNewMessages(true)
      }
      setError(null)
      setHistory((old) => ({
        items: replace ? items : appendNativeHistory(old.items, items),
        before: replace ? before : old.before,
        next,
        gaps: replace ? gaps : old.gaps + gaps,
      }))
      if (!replace && page.more) setRetry((value) => value + 1)
    }
    read().catch((err) => {
      if (!signal.aborted) setError(err.status === 404 ? 'missing' : 'unavailable')
    })
    return () => controller.abort()
  }, [api, row.id, row.conflict, revision, retry])

  useLayoutEffect(() => {
    const node = rail.current
    const action = scroll.current
    scroll.current = null
    if (!node || !action) return
    node.scrollTop = action.type === 'bottom'
      ? node.scrollHeight
      : action.top + node.scrollHeight - action.height
  }, [history.items])

  async function loadOlder() {
    const before = applied.current.before
    if (!before || olderRequest.current) return
    const controller = new AbortController()
    olderRequest.current = controller
    setPaging(true)
    try {
      const page = await api.nativeChatHistory(row.id, { before }, { signal: controller.signal })
      if (controller.signal.aborted || applied.current.before !== before) return
      const node = rail.current
      if (node) scroll.current = { type: 'preserve', top: node.scrollTop, height: node.scrollHeight }
      setHistory((old) => ({
        ...old, items: appendNativeHistory(old.items, page.items), before: page.before, gaps: old.gaps + page.gaps,
      }))
    } catch {
      if (!controller.signal.aborted) setError('unavailable')
    } finally {
      if (olderRequest.current === controller) {
        olderRequest.current = null
        if (!controller.signal.aborted) setPaging(false)
      }
    }
  }

  return (
    <section className="native-reader native-chats" aria-label="App chat transcript">
      <header className="native-reader-head">
        <div>
          <h2 className="pv">{row.title}</h2>
          <span><HarnessMark harness={row.app} size={13} /> {harnessName(row.app)} · {row.archived ? 'Archived in the original App' : 'Read only'}</span>
        </div>
      </header>
      <div className="native-transcript" ref={rail} onScroll={() => {
        if (newMessages && shouldFollowLive(rail.current)) setNewMessages(false)
      }}>
        <div className="native-transcript-inner">
          {row.conflict ? <div className="native-note">This App has different copies of the same chat. Open the original App to see its history.</div>
            : <>
              {error && <div className="native-note" role="status">
                {error === 'missing' ? 'This chat is no longer available on this device.' : 'Couldn’t refresh this chat.'}
                <button type="button" className="native-button" onClick={() => setRetry((v) => v + 1)}>Try again</button>
              </div>}
              {history.before && <button type="button" className="native-button native-older" disabled={paging} onClick={loadOlder}>
                {paging ? 'Loading messages…' : 'Load earlier messages'}
              </button>}
              {!history.next && !error && <div className="native-note" role="status">Reading messages…</div>}
              {history.next && !history.items.length && !error && <div className="native-note">No readable messages in this part of the chat yet.</div>}
              {history.items.map((item) => <NativeMessage item={item} key={item.id} />)}
              {history.gaps > 0 && <p className="native-note">Some saved records couldn’t be displayed.</p>}
            </>}
        </div>
      </div>
      {newMessages && <button type="button" className="native-button native-jump" onClick={() => {
        if (rail.current) rail.current.scrollTop = rail.current.scrollHeight
        setNewMessages(false)
      }}><ArrowDown size={14} /> Jump to latest</button>}
    </section>
  )
}
