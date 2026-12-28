import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowLeft, CaretDown } from '@phosphor-icons/react'
import ChatView from './ChatView.jsx'
import PickerMenu from './PickerMenu.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { continueShared } from './continue-shared.js'
import { errorCopy } from './error-copy.js'
import { harnessLabel } from './harness-names.js'
import { usePhoneHeader } from './phone/PhoneHeader.jsx'
import { ConsoleContext, useConsole } from './state/console.jsx'
import { mergeEvents } from './state/outside-chat.js'
import { followShared, shareOwner, shareState, sharedApi, sharedChat, sharedChatId, sharedPicture } from './state/shared-chat.js'
import { useBack } from './use-back.js'
import './shared-chat.css'

const OLDER_AT = 900

const visible = () => new Promise((done) => {
  if (!document.hidden) return done()
  const look = () => {
    if (document.hidden) return
    document.removeEventListener('visibilitychange', look)
    done()
  }
  document.addEventListener('visibilitychange', look)
  return undefined
})

/**
 * A chat somebody on the team shares, in the same view as your own chats and
 * live. There is no message box: what takes its place starts a chat of your
 * own with everything said here.
 *
 * `computer` is where that chat will run: { id, name, items, choose }. A null
 * id is this computer.
 */
export default function SharedChat({ team, row, ask, computer, synced = false, onBack, onStop, onOpenChat }) {
  const shell = useConsole()
  const { capabilitiesFor } = shell
  const phone = usePhoneHeader()
  const viewer = team.role === 'viewer'
  const who = shareOwner(row)
  const chatId = sharedChatId(row.id)
  const [live, setLive] = useState(null)
  const [problem, setProblem] = useState(null)
  const [busy, setBusy] = useState('')
  const [failure, setFailure] = useState(null)
  const [choosing, setChoosing] = useState(false)
  const box = useRef(null)
  const opener = useRef(null)
  const held = useRef(null)
  const paging = useRef(false)
  const now = useRef(null)
  now.current = live
  const asked = useRef(null)
  asked.current = (question, signal) => ask(team.id, row, question, signal)
  const question = useCallback((...said) => asked.current(...said), [])
  useBack(true, onBack)

  useEffect(() => {
    const controller = new AbortController()
    void followShared(question, {
      who,
      signal: controller.signal,
      ready: visible,
      onProblem: setProblem,
      onPage: (page, first) => {
        setProblem(null)
        setLive((old) => {
          const at = { title: page.title, app: page.app, working: page.working }
          return first ? { ...at, events: page.events, before: page.before }
            : { ...at, events: mergeEvents(old.events, page.events), before: old.before }
        })
      },
    })
    return () => controller.abort()
  }, [question, who, row.id])

  const scroller = () => box.current?.querySelector('.cv-scroll')
  const loadOlder = useCallback(async () => {
    const before = now.current?.before
    if (before == null || paging.current) return
    paging.current = true
    try {
      const page = await question({ q: 'read', before })
      if (now.current?.before !== before) return
      const node = scroller()
      held.current = node && { top: node.scrollTop, height: node.scrollHeight }
      setLive((old) => ({ ...old, events: mergeEvents(page.events, old.events), before: page.before }))
    } catch {
      // Scrolling up again asks again.
    } finally {
      paging.current = false
    }
  }, [question])

  // What is on screen stays where it is when older messages come in over it.
  useLayoutEffect(() => {
    const node = scroller()
    const was = held.current
    held.current = null
    if (node && was) node.scrollTop = was.top + node.scrollHeight - was.height
  }, [live?.events])

  // A short page does not fill the view, so nothing would ever scroll.
  useEffect(() => {
    const node = scroller()
    if (node && live?.before != null && node.scrollTop < OLDER_AT) void loadOlder()
  }, [live?.before, live?.events, loadOlder])

  useEffect(() => {
    const view = box.current
    const near = (event) => {
      if (event.target.classList?.contains('cv-scroll') && event.target.scrollTop < OLDER_AT) void loadOlder()
    }
    // Scrolling does not bubble.
    view?.addEventListener('scroll', near, { capture: true, passive: true })
    return () => view?.removeEventListener('scroll', near, { capture: true })
  }, [loadOlder])

  const chat = useMemo(() => sharedChat(row, live), [row.id, row.title, row.app, live]) // eslint-disable-line react-hooks/exhaustive-deps
  const console = useMemo(() => {
    const pictures = new Map()
    const picture = (blob) => {
      if (!pictures.has(blob)) {
        pictures.set(blob, sharedPicture(question, blob).catch((error) => {
          pictures.delete(blob)
          throw error
        }))
      }
      return pictures.get(blob)
    }
    const own = sharedApi(shell.apiFor(null), chatId, picture)
    const nothing = async () => {}
    return {
      ...shell,
      apiFor: (device) => (device ? shell.apiFor(device) : own),
      sendPrompt: nothing, queueMessage: nothing, wakeChat: nothing, resumeChat: nothing, refreshChat: nothing, updateChatSettings: nothing,
    }
  }, [shell, chatId, question])

  const canContinue = !row.mine && !viewer
  const go = async () => {
    if (busy || !live) return undefined
    setBusy('continue')
    setFailure(null)
    const refuse = (words) => {
      setFailure(words)
      setBusy('')
    }
    try {
      const apps = (await capabilitiesFor(computer.id))?.harnesses
      if (!apps) return refuse(`${computer.id ? computer.name : 'This computer'} did not answer. Try again.`)
      const { session, refused } = await continueShared({ ask: question, row, live: now.current, api: shell.apiFor(computer.id), apps, synced })
      if (refused) return refuse(refused)
      shell.takeNewChat?.(session)
      return onOpenChat(session.id, session)
    } catch (error) {
      return refuse(errorCopy(error))
    }
  }
  const stop = async () => {
    if (busy) return
    setBusy('stop')
    setFailure(null)
    try {
      await onStop(row)
      onBack()
    } catch (error) {
      setFailure(errorCopy(error))
      setBusy('')
    }
  }

  const title = live?.title ?? row.title
  const app = live?.app ?? row.app
  const state = live && !problem ? (live.working ? 'Working' : shareState({ ...row, online: true, working: false })) : shareState(row)
  const line = (
    <>
      <span className={row.mine ? undefined : 'pv'}>{who}</span>
      <span className="sc-app">{harnessLabel(app)}</span>
      {state && <span>{state}</span>}
    </>
  )
  const where = computer.id ? computer.name : 'this computer'
  const nowhere = canContinue && computer.id === undefined

  return (
    <div className="sc" ref={box}>
      <header className="sc-head" data-phone={phone ? '' : undefined}>
        <button type="button" className="sc-back" onClick={onBack} aria-label={`Back to ${team.name}`} title={`Back to ${team.name}`}>
          <ArrowLeft size={18} aria-hidden="true" />{phone && <span className="pv">{team.name}</span>}
        </button>
        {phone?.title ? createPortal(
          <div className="ph-chat"><h1 className="ph-chat-name sc-name pv" dir="auto">{title}</h1><div className="ph-chat-line sc-line">{line}</div></div>,
          phone.title,
        ) : (
          <>
            <HarnessMark harness={app} size={16} />
            <div className="sc-about">
              <h1 className="sc-name pv" dir="auto">{title}</h1>
              <p className="sc-line">{line}</p>
            </div>
          </>
        )}
        {row.can_stop && !problem?.over && (
          <button type="button" className="sc-stop" onClick={stop} disabled={Boolean(busy)}>{busy === 'stop' ? 'Stopping...' : 'Stop sharing'}</button>
        )}
      </header>
      {live ? (
        <ConsoleContext.Provider value={console}>
          <ChatView chat={chat} focused={false} popoutHeader />
        </ConsoleContext.Provider>
      ) : (
        <p className="sc-none" role="status">{problem ? problem.words : 'Opening the chat...'}</p>
      )}
      {live && (
        <footer className="sc-foot">
          <p className="sc-said" role="status" data-problem={failure ? '' : undefined}>
            {failure ?? problem?.words
              ?? (row.mine ? `This is what ${team.name} sees.`
                : viewer ? 'You can read this chat. Members of the team can also continue it.'
                  : nowhere ? 'To continue this chat, open RMA on a computer signed in to your account.'
                    : 'Continues in a chat of your own, with your App sign-in. Pictures stay here.')}
          </p>
          {canContinue && !nowhere && (
            <div className="sc-go">
              <button type="button" className="teams-btn is-primary" onClick={go} disabled={Boolean(busy)}>
                {busy === 'continue' ? 'Continuing...' : <>Continue on <span className={computer.id ? 'pv' : undefined}>{where}</span></>}
              </button>
              {computer.items?.length > 1 && (
                <button ref={opener} type="button" className="teams-btn" aria-label="Choose the computer" title="Choose the computer" data-picker="shared-computer"
                  aria-haspopup="listbox" aria-expanded={choosing} disabled={Boolean(busy)} onClick={() => setChoosing((open) => !open)}>
                  <CaretDown size={13} weight="bold" aria-hidden="true" />
                </button>
              )}
              {choosing && (
                <PickerMenu label="Continue on" hideSearch portal align="right" place="above" opener={opener.current} selectedId={computer.id}
                  items={computer.items.map((machine) => ({ id: machine.id, name: machine.name, veiled: true, disabled: !machine.online, detail: machine.online ? undefined : 'Offline' }))}
                  onClose={() => setChoosing(false)} onChoose={(id) => { computer.choose(id); setChoosing(false) }} />
              )}
            </div>
          )}
        </footer>
      )}
    </div>
  )
}
