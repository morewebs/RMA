import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import ChatView from './ChatView.jsx'
import { moveAttachments } from './attachments.js'
import { composerDrafts } from './composer-drafts.js'
import { scopedComposerKey } from './composer-scope.js'
import { errorCopy } from './error-copy.js'
import { loadStoredPresets } from './settings.js'
import { ConsoleContext, useConsole } from './state/console.jsx'
import {
  alreadyRunning, canContinue, continueChat, mergeEvents, outsideApi, outsideChat, outsideNotice, outsideSettings, readState, recordOf,
} from './state/outside-chat.js'
import './outside-chat.css'

const UNREAD = { events: null, settings: null, before: null, next: null }
// Opening or closing a chat in another App changes no file RMA watches.
const LOOK_AGAIN_MS = 5_000
const OLDER_AT = 900

/**
 * A chat from another App, in the same view as RMA's own. Reading it changes
 * nothing; the first message makes it an RMA chat on the same conversation.
 */
export default function OutsideChat({ row, revision, focused, composerScope, onOpenPlugins, onContinued, searchMessage = null, onSearchMessageRevealed }) {
  const shell = useConsole()
  const { api } = shell
  const chatId = 'native-' + row.id
  const [history, setHistory] = useState(UNREAD)
  const [state, setState] = useState(null)
  const [failed, setFailed] = useState(null)
  const [picked, setPicked] = useState({})
  const [retry, setRetry] = useState(0)
  const [copying, setCopying] = useState(false)
  const [copyError, setCopyError] = useState(null)
  const box = useRef(null)
  const held = useRef(null)
  const paging = useRef(false)
  const now = useRef(null)
  now.current = history
  const sought = searchMessage?.message ?? null
  const lookedFor = useRef(null)

  const again = () => setRetry((value) => value + 1)

  useEffect(() => {
    if (row.conflict) return undefined
    const controller = new AbortController()
    const { signal } = controller
    const read = async () => {
      const { next: after, events: shown } = now.current
      // A message Search found can be further back than what is read. It is
      // looked for once: the log may no longer have it.
      const from = lookedFor.current === searchMessage ? null : recordOf(sought, shown)
      let page
      let fresh = !after || from != null
      try {
        page = await api.nativeChatHistory(row.id, from == null ? { after } : { from }, { signal })
      } catch (err) {
        // The log was replaced: what is shown is no longer its history.
        if (err.status !== 409 || signal.aborted) throw err
        page = await api.nativeChatHistory(row.id, {}, { signal })
        fresh = true
      }
      let events = page.events ?? []
      while (!fresh && page.more) {
        page = await api.nativeChatHistory(row.id, { after: page.next }, { signal })
        events = mergeEvents(events, page.events ?? [])
      }
      if (signal.aborted) return
      lookedFor.current = searchMessage
      setFailed(null)
      setHistory((old) => fresh
        ? { events, settings: page.settings ?? null, before: page.before, next: page.next }
        : { ...old, events: mergeEvents(old.events ?? [], events), next: page.next })
    }
    read().catch((err) => { if (!signal.aborted) setFailed(err.status === 404 ? 'missing' : 'unread') })
    return () => controller.abort()
  }, [api, row.id, row.conflict, revision, retry, searchMessage, sought])

  useEffect(() => {
    if (row.conflict) return undefined
    const controller = new AbortController()
    const look = () => {
      if (document.hidden) return
      readState(api, row.id, { signal: controller.signal })
        .then((next) => setState((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next)))
        .catch(() => { /* The history says when the chat cannot be read. */ })
    }
    look()
    const timer = setInterval(look, LOOK_AGAIN_MS)
    document.addEventListener('visibilitychange', look)
    return () => {
      controller.abort()
      clearInterval(timer)
      document.removeEventListener('visibilitychange', look)
    }
  }, [api, row.id, row.conflict, revision, retry])

  const scroller = () => box.current?.querySelector('.cv-scroll')
  const loadOlder = useCallback(async () => {
    const { before } = now.current
    if (!before || paging.current) return
    paging.current = true
    try {
      const page = await api.nativeChatHistory(row.id, { before })
      if (now.current.before !== before) return
      const node = scroller()
      held.current = node && { top: node.scrollTop, height: node.scrollHeight }
      setHistory((old) => ({ ...old, events: mergeEvents(page.events ?? [], old.events ?? []), before: page.before }))
    } catch {
      setFailed('unread')
    } finally {
      paging.current = false
    }
  }, [api, row.id])

  // What is on screen stays where it is when older messages come in over it.
  useLayoutEffect(() => {
    const node = scroller()
    const was = held.current
    held.current = null
    if (node && was) node.scrollTop = was.top + node.scrollHeight - was.height
  }, [history.events])

  // A short page does not fill the view, so nothing would ever scroll.
  useEffect(() => {
    const node = scroller()
    if (node && history.before && node.scrollTop < OLDER_AT) void loadOlder()
  }, [history.before, history.events, loadOlder])

  useEffect(() => {
    const view = box.current
    const near = (event) => {
      if (event.target.classList?.contains('cv-scroll') && event.target.scrollTop < OLDER_AT) void loadOlder()
    }
    // Scrolling does not bubble.
    view?.addEventListener('scroll', near, { capture: true, passive: true })
    return () => view?.removeEventListener('scroll', near, { capture: true })
  }, [loadOlder])

  const app = shell.capabilities?.harnesses?.find(({ id }) => id === row.app) ?? null
  const settings = useMemo(
    () => ({ ...outsideSettings(row, history.settings, app, { setups: loadStoredPresets() }), ...picked }),
    // Only the row's App decides here; its times and title change as it works.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [row.app, history.settings, app, picked],
  )
  const writable = canContinue(row, state)
  const chat = useMemo(
    () => outsideChat(row, history.events, settings),
    [row, history.events, settings],
  )

  const latest = useRef(null)
  latest.current = { shell, settings, onContinued }
  const value = useMemo(() => {
    const adopt = async (options) => {
      const { shell: at, settings: withThese } = latest.current
      const session = await continueChat(at.api, row.id, withThese, options)
      at.takeNewChat(session)
      return session
    }
    // Everything that changes the chat itself makes it RMA's first.
    const onRmaChat = (action) => async (_id, ...rest) => {
      const session = await adopt()
      const answer = await latest.current.shell[action](session.id, ...rest)
      latest.current.onContinued(session)
      return answer
    }
    const send = (action) => async (_id, ...rest) => {
      const session = await adopt()
      try {
        await latest.current.shell.resumeChat(session.id)
      } catch (err) {
        if (!alreadyRunning(err)) throw err
      }
      const answer = await latest.current.shell[action](session.id, ...rest)
      latest.current.onContinued(session)
      return answer
    }
    const own = outsideApi(api.device(null), chatId, {
      native: row.id,
      adopt: async () => {
        const session = await adopt()
        latest.current.onContinued(session)
        return session
      },
    })
    const actions = {
      sendPrompt: send('sendPrompt'),
      queueMessage: send('sendPrompt'),
      wakeChat: async () => {},
      resumeChat: async () => {},
      refreshChat: async () => again(),
      updateChatSettings: async (_id, change) => {
        setPicked((old) => ({ ...old, ...Object.fromEntries(Object.entries(change).map(([key, word]) =>
          [key === 'permission_mode' ? 'permissionMode' : key, word])) }))
      },
      apiFor: (device) => (device ? latest.current.shell.apiFor(device) : own),
    }
    for (const action of ['switchChatApp', 'setNextApp', 'setChatEndpoint', 'syncChat', 'renameChat']) actions[action] = onRmaChat(action)
    return { adopt, actions }
  }, [api, chatId, row.id])
  const context = useMemo(() => ({ ...shell, ...value.actions }), [shell, value])

  const copy = async () => {
    setCopying(true)
    setCopyError(null)
    try {
      const session = await value.adopt({ copy: true })
      const [from, to] = [chatId, session.id].map((id) => scopedComposerKey(id, composerScope))
      composerDrafts.write(to, composerDrafts.read(from))
      composerDrafts.write(from, '')
      moveAttachments(from, to)
      onContinued(session)
    } catch (err) {
      setCopyError(errorCopy(err))
    } finally {
      setCopying(false)
    }
  }

  const notice = outsideNotice(row, state, { failed })
  const shown = useRef(notice)
  if (notice) shown.current = notice
  const said = notice ?? shown.current
  const action = said?.action === 'copy' ? (
    <button type="button" onClick={copy} disabled={copying}>{copying ? 'Copying…' : 'Continue in a copy'}</button>
  ) : said?.action === 'again' ? <button type="button" onClick={again}>Try again</button> : null
  // Nothing of it can be shown, so there is no view to put a line over.
  if (notice && !history.events && (row.conflict || failed)) {
    return (
      <div className="oc" ref={box}>
        <div className="oc-none" role="status">
          <h2 className="pv">{row.title}</h2>
          <p>{notice.words}</p>
          {action}
        </div>
      </div>
    )
  }
  return (
    <div className="oc" ref={box} data-closed={writable ? undefined : 'true'}>
      <div className="oc-bar" data-open={notice ? 'true' : undefined} data-quiet={said?.quiet ? 'true' : undefined} role="status" inert={!notice}>
        <div className="oc-bar-fold">
          {said && <div className="oc-bar-line">
            <span>{copyError ?? said.words}</span>
            {action}
          </div>}
        </div>
      </div>
      <ConsoleContext.Provider value={context}>
        <ChatView chat={chat} focused={focused} onOpenPlugins={onOpenPlugins} composerScope={composerScope}
          searchMessage={searchMessage} onSearchMessageRevealed={onSearchMessageRevealed} />
      </ConsoleContext.Provider>
    </div>
  )
}
