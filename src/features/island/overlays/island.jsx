// The island window's page: the console's own page at ?window=island. It draws
// one shape that hangs from the top of a fixed panel; the shell owns the window
// and tells it where the pointer is. In a plain browser (the mock preview) the
// page's own mouse events stand in for the shell.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { CaretUp, GearSix, PushPin, PushPinSlash, SpeakerHigh, SpeakerSlash } from '@phosphor-icons/react'
import { DaemonApi, loadConnection } from '../../../api/daemon.js'
import { loadArchived } from '../../../archive.js'
import { useEscLayer } from '../../../esc-layer.js'
import { harnessName } from '../../../harness-names.js'
import { t, tn } from '../../../i18n/index.js'
import { useLanguage } from '../../../i18n/react.jsx'
import { hasTauri } from '../../../platform.js'
import { loadOverrides, typesIn } from '../../../shortcuts.js'
import { applyPrivacyMode, applyReduceMotion, loadPrefs } from '../../../settings.js'
import { motionAllowed } from '../../../workspace-motion.js'
import { createNotifyStore, isQuietAt } from '../../notify/prefs.js'
import { playCue, soundStore, soundsAvailable, toggleSounds } from '../../sounds/sounds.js'
import { createIslandController } from '../controller.js'
import { RETRY_MS, createIslandFeed } from '../feed.js'
import {
  COUNTDOWN_WIDTH, FOLDED, PANEL, contentHeight, countdownFraction, insideShape, shapeRect, shouldPushRect, shrinkDelay, targetSize,
} from '../geometry.js'
import { DEFAULT_PREFS, listenIsland, shell } from '../island-ipc.js'
import { isEngineKey, islandKeyAction } from '../keys.js'
import { dateTimeText, foldedStyle, foldedText, foldedWidth } from '../folded.js'
import { decisionItem, requestOf, slotName } from '../model.js'
import {
  cycleSlot, islandSlots, openingView, otherSlots, pressSlot, requestFocus, restoreFocus,
  slotByNumber, slotIdOf,
} from '../slots.js'
import { usageView } from '../../../app-usage.js'
import { turnChanges } from '../changes.js'
import { isOutside } from '../outside.js'
import { appUsage, trayLines, usageCadence } from '../usage.js'
import { Gauge, UsageCard, UsagePills } from '../views/Usage.jsx'
import Changes from '../views/Changes.jsx'
import Compact from '../views/Compact.jsx'
import Folded from '../views/Folded.jsx'
import Overview, { Empty } from '../views/Overview.jsx'
import QuickSettings from '../views/QuickSettings.jsx'
import NewChat from '../views/NewChat.jsx'
import Drop from '../views/Drop.jsx'
import Email from '../views/Email.jsx'
import { Arc, Tile } from '../views/Corner.jsx'
import { ARC_MAX, isCorner, placement } from '../corner.js'
import { mailError, mailMessage } from '../mail.js'
import { useDrop } from '../use-drop.js'
import { dropTargets } from '../upload.js'
import { viewOnOpen } from '../opening.js'
import Request from '../views/Request.jsx'
import { chatQuestion } from '../../../chat-question.js'
import '../island.css'

const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform)
const TEXT_STYLES = ['time', 'datetime', 'usage', 'playing']
const EMPTY_DRAFT = { harness: null, folder: null, text: '', chatId: null, file: null }
// The views that are typed into take the keyboard while they are up.
const TYPING = ['new', 'email']
// A mail app can be opened with the file attached on Windows alone.
const CAN_MAIL = typeof navigator !== 'undefined' && /Win/i.test(navigator.platform)

// Quiet hours are set in the main window; the stored setting is read as it is.
const notifyPrefs = createNotifyStore({ storage: typeof localStorage === 'undefined' ? null : localStorage })
const quietNow = () => isQuietAt(notifyPrefs.read().quiet, new Date())

async function connect() {
  const info = hasTauri ? await shell.daemonInfo() : loadConnection()
  return info?.url && info?.token ? new DaemonApi(info.url, info.token) : null
}

// The preview reads its preferences from storage, so a state can be set up.
function previewPrefs() {
  try {
    return { ...DEFAULT_PREFS, ...JSON.parse(localStorage.getItem('openremote-island-preview') ?? '{}') }
  } catch {
    return DEFAULT_PREFS
  }
}

// The folded line speaks for the App the compact gauge is set to.
function usageOf(prefs, accounts) {
  const { left } = appUsage(accounts, prefs.usageApp)
  return left == null ? null : { app: harnessName(prefs.usageApp), used: 100 - left }
}

// Reduce motion and Privacy mode follow the main window as they change there.
function useMainWindowPrefs() {
  useEffect(() => {
    const follow = () => {
      const prefs = loadPrefs()
      applyReduceMotion(document, prefs.reduce_motion)
      applyPrivacyMode(document, prefs.privacy_mode)
    }
    window.addEventListener('storage', follow)
    return () => window.removeEventListener('storage', follow)
  }, [])
}

// The zoom is the shell's: a person zooming here would clip the island.
function useFixedZoom() {
  useEffect(() => {
    const wheel = (event) => { if (event.ctrlKey) event.preventDefault() }
    const keys = (event) => {
      const zoom = (event.ctrlKey || event.metaKey) && ['+', '-', '=', '0'].includes(event.key)
      if (zoom || isEngineKey(event)) event.preventDefault()
    }
    window.addEventListener('wheel', wheel, { passive: false })
    window.addEventListener('keydown', keys, true)
    let media = null
    const fit = () => {
      media?.removeEventListener('change', fit)
      media = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`)
      media.addEventListener('change', fit)
      if (hasTauri) shell.fitZoom(window.devicePixelRatio).catch(() => {})
    }
    fit()
    return () => {
      window.removeEventListener('wheel', wheel)
      window.removeEventListener('keydown', keys, true)
      media?.removeEventListener('change', fit)
    }
  }, [])
}

function useIsland() {
  const [island] = useState(() => createIslandController({
    play: (name) => { playCue(name)?.catch?.(() => {}) },
    hushed: quietNow,
  }))
  const view = useSyncExternalStore(island.subscribe, island.snapshot)
  const [prefs, setPrefs] = useState(null)
  const [chats, setChats] = useState({ connected: null, chats: [], rows: [], waiting: 0, working: 0 })
  // Null until the list is read, so no Bot's slot is taken for a deleted one.
  const [bots, setBots] = useState(null)
  const [accounts, setAccounts] = useState([])
  const [turn, setTurn] = useState(null)
  const feed = useRef(null)
  const pointer = useRef(null)
  const shape = useRef(shapeRect('folded'))
  // The New chat shortcut, heard here and answered by the page.
  const newChat = useRef(null)

  useEffect(() => {
    const next = createIslandFeed({
      connect,
      archived: loadArchived,
      onSnapshot: setChats,
      onWork: island.reveal,
      onBots: setBots,
      onUsage: setAccounts,
      onTurn: (next) => setTurn({ ...next }),
    })
    feed.current = next
    return () => next.stop()
  }, [island])

  useEffect(() => {
    let gone = false
    const disposers = []
    const moved = (point) => {
      pointer.current = point
      island.pointer(insideShape(point, shape.current))
    }
    if (hasTauri) {
      const listen = (name, fn) => listenIsland(name, fn).then((dispose) => (gone ? dispose() : disposers.push(dispose)))
      Promise.all([
        listen('island:cursor', moved),
        listen('island:folded-hover', () => island.wake()),
        listen('island:prefs', (value) => setPrefs(value)),
        listen('island:toggle', () => shell.focus(island.toggle()).catch(() => {})),
        listen('island:new-chat', () => newChat.current?.()),
        listen('island:screen-changed', () => shell.fitZoom(window.devicePixelRatio).catch(() => {})),
      ])
        // Listening first, so nothing said while the window shows is lost.
        .then(() => shell.hello())
        // Only now may a request open the island: the shell's first placement
        // folds the window, and would fold it under an open card.
        .then((value) => {
          if (gone) return
          setPrefs(value)
          feed.current?.start()
        })
        .catch((error) => console.error('RMA: the island could not start', error))
    } else {
      setPrefs(previewPrefs())
      feed.current?.start()
      // The panel is centred in whatever width the preview has.
      const move = (event) => moved({ x: event.clientX - (window.innerWidth - PANEL.w) / 2, y: event.clientY })
      const out = (event) => { if (!event.relatedTarget) moved({ x: -10_000, y: -10_000 }) }
      window.addEventListener('mousemove', move)
      window.addEventListener('mouseout', out)
      disposers.push(() => {
        window.removeEventListener('mousemove', move)
        window.removeEventListener('mouseout', out)
      })
    }
    return () => {
      gone = true
      for (const dispose of disposers) dispose()
      island.dispose()
    }
  }, [island])

  useEffect(() => { if (prefs) island.setPrefs(prefs) }, [island, prefs])
  useEffect(() => { feed.current?.setOpen(view.state === 'open') }, [view.state])

  return { island, view, prefs, setPrefs, chats, bots, accounts, turn, feed, shape, newChat }
}

// The state the page draws. It lags the machine in one direction: the window
// grows back to the panel before the island animates out of the fold.
function useDrawnState(state, flags, shape) {
  const { wake, foldedWidth: width, view, picker, clock, gauge, menu, position, bubbles } = flags
  const [drawn, setDrawn] = useState({ state, motion: 'close' })
  // The shell first shows the window already folded.
  const last = useRef({ state: 'folded', rect: null, shrunk: true, size: FOLDED })

  useEffect(() => {
    let gone = false
    const rect = shapeRect(state, { wake, foldedWidth: width, view, picker, clock, gauge, menu, position, bubbles })
    const order = ['folded', 'compact', 'open']
    const motion = order.indexOf(state) > order.indexOf(last.current.state) ? 'open' : 'close'
    last.current.state = state
    shape.current = rect
    const draw = () => { if (!gone) setDrawn({ state, motion }) }
    let timer = null
    const push = () => {
      if (!hasTauri || !shouldPushRect(last.current.rect, rect)) return
      last.current.rect = rect
      shell.setRect(rect).catch(() => {})
    }
    if (state === 'folded') {
      draw()
      const size = targetSize('folded', { wake, foldedWidth: width, position })
      timer = setTimeout(() => {
        last.current.shrunk = true
        last.current.size = size
        if (hasTauri) shell.setFolded(true, size).catch(() => {})
      }, shrinkDelay(last.current.shrunk, last.current.size, size))
    } else if (hasTauri && last.current.shrunk) {
      last.current.shrunk = false
      push()
      shell.setFolded(false, rect).then(draw, draw)
    } else {
      push()
      draw()
    }
    return () => {
      gone = true
      if (timer !== null) clearTimeout(timer)
    }
  }, [state, wake, width, view, picker, clock, gauge, menu, position, bubbles, shape])

  return drawn
}

function Countdown({ dueAt, delay }) {
  const line = useRef(null)
  useLayoutEffect(() => {
    // No line with motion reduced, so no timer and no frames for one.
    if (dueAt == null || !motionAllowed()) return undefined
    let frame = null
    const draw = () => {
      const left = motionAllowed() ? countdownFraction(performance.now(), dueAt, delay) : null
      // Switched off mid-countdown: the loop ends with the line at nothing.
      if (line.current) line.current.style.width = `${(left ?? 0) * COUNTDOWN_WIDTH}px`
      if (performance.now() < dueAt && motionAllowed()) frame = requestAnimationFrame(draw)
    }
    // Asleep until the line is due: an open island waiting burns no frames.
    const wait = Math.max(0, dueAt - performance.now() - Math.min(10, delay * 0.6) * 1000)
    const timer = setTimeout(draw, wait)
    return () => {
      clearTimeout(timer)
      cancelAnimationFrame(frame)
      if (line.current) line.current.style.width = '0px'
    }
  }, [dueAt, delay])
  return <div className="isl-countdown" ref={line} aria-hidden="true" />
}

function headline({ connected }) {
  if (connected === null) return ''
  return connected ? t('Nothing is running right now.') : t('Connecting to RMA')
}

function SoundButton() {
  const sounds = useSyncExternalStore(soundStore.subscribe, soundStore.read)
  const label = sounds.on ? t('Turn sound off') : t('Turn sound on')
  return soundsAvailable && (
    <button type="button" className="isl-button" aria-label={label} title={label} onClick={() => toggleSounds()}>
      {sounds.on ? <SpeakerHigh aria-hidden="true" /> : <SpeakerSlash aria-hidden="true" />}
    </button>
  )
}

// The request card's own head takes this row's place.
function Header({ island, pinned, waiting, onShowCard, page, onPage, onQuick, usage, narrow }) {
  const pinLabel = pinned ? t('Let it fold') : t('Keep open')
  const tabs = [['overview', t('Overview')], ['drop', t('Drop')], ['new', t('New chat')]]
  return (
    <div className="isl-head">
      <div className="isl-tabs" role="tablist">
        {tabs.map(([id, label]) => (
          <button key={id} type="button" role="tab" className="isl-tab"
            aria-selected={page === id || (id === 'overview' && page === 'empty')} onClick={() => onPage(id)}>
            {label}
          </button>
        ))}
      </div>
      {usage}
      <button type="button" className="isl-button isl-gear" aria-pressed={page === 'quick'} aria-label={t('Quick settings')}
        title={t('Quick settings')} onClick={onQuick}>
        <GearSix aria-hidden="true" />
      </button>
      {!narrow && <SoundButton />}
      {waiting && (
        <button type="button" className="isl-text-button isl-back" onClick={onShowCard}>{t('Needs you')}</button>
      )}
      {/* A waiting request holds the island: its card has its own way out. */}
      {!waiting && (
        <>
          <button type="button" className="isl-button isl-pin" aria-pressed={pinned} aria-label={t('Keep open')}
            title={pinLabel} onClick={() => island.setPinned(!pinned)}>
            {pinned ? <PushPinSlash aria-hidden="true" /> : <PushPin aria-hidden="true" />}
          </button>
          <button type="button" className="isl-button" aria-label={t('Fold')} title={t('Fold')}
            onClick={() => island.collapse()}>
            <CaretUp aria-hidden="true" />
          </button>
        </>
      )}
    </div>
  )
}

// A clock that ticks only while something shows it.
function useNow(on) {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    if (!on) return undefined
    setNow(new Date())
    const timer = setInterval(() => setNow(new Date()), 10_000)
    return () => clearInterval(timer)
  }, [on])
  return now
}

// Measured by the page rather than a canvas, which cannot set the folded
// line's even-width figures and cut the last letters off.
let ruler = null
function textWidth(text) {
  if (!ruler) {
    ruler = document.body.appendChild(document.createElement('span'))
    ruler.className = 'isl-ruler'
    ruler.setAttribute('aria-hidden', 'true')
  }
  ruler.textContent = text
  return ruler.offsetWidth + 1
}

// A line measured before the font arrives is a few letters short: draw again
// when it lands.
function useFontsLanded() {
  const [, setLanded] = useState(0)
  useEffect(() => {
    const again = () => setLanded((n) => n + 1)
    document.fonts.addEventListener('loadingdone', again)
    document.fonts.ready.then(again)
    return () => document.fonts.removeEventListener('loadingdone', again)
  }, [])
}

/** The request holding the card, its decision, and the face that was in front before it. */
function useRequest({ island, chats, feed, focus, setFocus, slots, setView }) {
  const held = useRef({ key: null, remembered: null })
  const request = requestOf(chats.chats, held.current.key)
  const key = request?.key ?? null
  const [loaded, setLoaded] = useState({ key: null, item: null, failed: false })
  const latest = useRef(null)
  latest.current = { request, focus, slots, chats }

  useEffect(() => {
    const before = held.current
    const { request: now, focus: front, slots: shown } = latest.current
    if (before.key === key) return
    // A list that could not be read says nothing about the request.
    if (!key && latest.current.chats.connected === false) return
    if (key) {
      const next = requestFocus({ focus: front, remembered: before.remembered }, slotIdOf(now.chat))
      held.current = { key, remembered: next.remembered }
      setFocus(next.focus)
      setView('request')
      island.alert()
    } else {
      const back = restoreFocus({ focus: front, remembered: before.remembered }, shown)
      held.current = { key: null, remembered: null }
      setFocus(back.focus)
      setView(openingView({ request: null, slots: shown }))
      island.endAlert()
    }
  }, [key, island, setFocus, setView])

  const chatId = request?.chat.id ?? null
  const wanted = request?.chat.attention.id ?? null
  useEffect(() => {
    if (!key) return undefined
    let gone = false
    let again = null
    const read = async () => {
      let item = null
      try {
        item = decisionItem(chatId, await feed.current?.decisions(chatId), wanted)
      } catch {
        // Read again below.
      }
      if (gone) return
      setLoaded({ key, item, failed: !item })
      if (!item) again = setTimeout(read, RETRY_MS)
    }
    read()
    return () => {
      gone = true
      clearTimeout(again)
    }
  }, [key, chatId, wanted, feed])

  return { request, item: loaded.key === key ? loaded.item : null, failed: loaded.key === key && loaded.failed }
}

export default function Island() {
  useLanguage()
  useFontsLanded()
  useMainWindowPrefs()
  useFixedZoom()
  const { island, view, prefs: stored, setPrefs, chats, bots, accounts, turn, feed, shape, newChat } = useIsland()
  const prefs = stored ?? DEFAULT_PREFS
  const [front, setFront] = useState(null)
  const [draft, setDraft] = useState(EMPTY_DRAFT)
  const [menu, setMenu] = useState(false)
  const [page, setPage] = useState('empty')

  // A Bot that was deleted is dropped from the slots, not drawn as its id.
  const known = bots ? (id) => !id.startsWith('bot:') || bots.some((bot) => `bot:${bot.id}` === id) : undefined
  const slots = islandSlots(prefs, chats.chats, { front, known })
  const focused = slots.find((slot) => slot.id === front) ?? slots[0]
  const position = placement(prefs.position)
  const corner = isCorner(position)
  const others = otherSlots(slots, focused?.id)
  const { request, item, failed } = useRequest({
    island, chats, feed, focus: focused?.id ?? null, setFocus: setFront, slots, setView: setPage,
  })

  const open = view.state === 'open'
  const busy = slots.some((slot) => slot.state !== 'idle')
  // A card that has gone, or an empty page with work on it, moves on by itself.
  const shownPage = page === 'changes' && !focused?.chat ? 'overview' : page === 'request' && !request ? openingView({ request: null, slots })
    : page === 'empty' && busy ? 'overview' : page

  // What the island opens on is decided as it opens.
  const opening = useRef(null)
  opening.current = openingView({ request, slots })
  const dropping = useRef(null)
  const wantsNew = useRef(false)
  newChat.current = () => {
    // Already open, there is no opening to decide it.
    if (open) setPage('new')
    else wantsNew.current = true
    island.openNow()
  }
  useLayoutEffect(() => {
    // A closed island keeps no page: one left on a typing view would take the
    // keyboard for a moment each time the island opened again.
    if (!open) setPage('empty')
    else {
      const asked = wantsNew.current
      wantsNew.current = false
      setPage(asked ? 'new' : viewOnOpen({
        opening: opening.current, dragging: dropping.current?.isDragging(), holding: dropping.current?.holding(),
      }))
    }
  }, [open])
  // The keyboard goes back when the island is left, and when the card it was
  // typed into goes.
  const typing = useRef(false)
  useEffect(() => {
    if (open || !hasTauri || !stored) return
    typing.current = false
    shell.focus(false).catch(() => {})
  }, [open])
  const card = shownPage === 'request' ? request?.key ?? null : null
  useEffect(() => {
    if (!typing.current) return
    typing.current = false
    if (hasTauri) shell.focus(false).catch(() => {})
  }, [card])

  const style = foldedStyle(prefs.foldedStyle)
  const wake = style === 'nothing'
  // A corner island rests as a tile, so it has no folded line or clock to keep.
  const now = useNow(!corner && ((view.state === 'folded' && TEXT_STYLES.includes(style)) || (view.state === 'compact' && prefs.compactClock)))
  const usage = style === 'usage' ? usageOf(prefs, accounts) : null
  const content = TEXT_STYLES.includes(style) ? foldedText(style, { now, usage }) : null
  const width = content ? foldedWidth(textWidth(content.text), content.dot ? 12 : content.note ? 16 : 0) : FOLDED.w
  const picker = shownPage === 'request' && Boolean(item && chatQuestion(item)?.fields.some((f) => f.options.length))

  // The usage card stands in for the left card until the view, the island's
  // state or the face in front changes.
  const [usageCard, setUsageCard] = useState(null)
  const wanted = useRef(null)
  const cadence = usageCadence({ ...prefs, foldedStyle: style }, view.state, Boolean(usageCard))
  useEffect(() => { feed.current?.setUsage(cadence) }, [cadence, feed])
  const tray = prefs.usageTray ? trayLines(usageView(accounts, null)) : []
  const trayText = tray.join('\n')
  useEffect(() => {
    if (hasTauri && stored) shell.trayUsage(trayText ? trayText.split('\n') : []).catch(() => {})
  }, [trayText, Boolean(stored)])
  const watching = open && (shownPage === 'overview' || shownPage === 'changes') ? focused?.chat?.id ?? null : null
  useEffect(() => { feed.current?.watchChat(watching) }, [watching, feed])

  useEffect(() => {
    // Opened from the gauge: the card is what was asked for.
    if (open && wanted.current && !request) {
      setUsageCard(wanted.current)
      setPage('overview')
    }
    wanted.current = null
    if (!open) setUsageCard(null)
  }, [open])
  useEffect(() => { if (shownPage !== 'overview' && shownPage !== 'empty') setUsageCard(null) }, [shownPage])

  const leaveDrop = useCallback(() => {
    setPage((now) => (now === 'drop' ? opening.current : now))
  }, [])
  const changes = turn && turn.chatId === focused?.chat?.id ? turnChanges(turn.chat) : null
  const drop = useDrop({ island, hushed: quietNow, show: setPage, leave: leaveDrop })
  dropping.current = drop
  // What a start or a sent mail that lands late may still move.
  const shownRef = useRef(shownPage)
  shownRef.current = shownPage
  const asked = useRef(null)
  asked.current = request
  const askAbout = (file) => {
    setDraft({ ...EMPTY_DRAFT, file: { token: file.token, name: file.name } })
    drop.cancel()
    setPage('new')
  }

  // The message being written about a dropped file.
  const [mail, setMail] = useState(null)
  // The file stays on the island until the mail has gone, so Cancel comes back to
  // it, and picking it again finds what was already typed.
  const writeMail = (file) => {
    setMail((value) => (value?.file.token === file.token ? value
      : { file: { token: file.token, name: file.name }, to: '', subject: file.name, body: '' }))
    setPage('email')
  }
  const onMail = (patch) => setMail((value) => value && { ...value, ...patch })
  const sendMail = async () => {
    if (mail.busy) return
    const { token, name } = mail.file
    const message = mailMessage(mail, name)
    if (message.error) return onMail({ error: message.error })
    // The mail app may answer long after another message has taken this one's place.
    const answer = (patch) => setMail((value) => (value?.file.token === token ? { ...value, ...patch } : value))
    answer({ busy: true, error: null })
    try {
      const sent = hasTauri ? await shell.mail(token, message) : true
      if (!sent) return answer({ busy: false })
      answer({ busy: false, done: true })
      if (!quietNow()) playCue('send')?.catch?.(() => {})
    } catch (code) {
      answer({ busy: false, error: mailError(code) })
    }
  }
  // It says so for two seconds, then the island folds.
  useEffect(() => {
    if (!mail?.done) return undefined
    const timer = setTimeout(() => {
      drop.used(mail.file.token)
      setMail(null)
      // Not over a request, or whatever else was opened while it said so.
      if (shownRef.current !== 'email') return
      setPage('overview')
      island.collapse()
    }, 2000)
    return () => clearTimeout(timer)
  }, [mail?.done, island])

  const gauge = prefs.usageCompact
  // In a corner the others come out of the tile while the pointer is on it.
  const peek = corner && view.state === 'compact' && view.inside
  const [picked, setPicked] = useState(null)
  useEffect(() => { if (view.state === 'folded') setPicked(null) }, [view.state])
  const sizing = {
    position, bubbles: peek ? others.length : 0,
    wake, foldedWidth: width, view: shownPage, picker, clock: Boolean(prefs.compactClock), gauge,
    menu: menu && view.state === 'open',
  }
  const drawn = useDrawnState(view.state, sizing, shape)

  const typingView = open && TYPING.includes(shownPage)
  useEffect(() => {
    if (!typingView) return undefined
    const field = () => document.querySelector('.isl-autofocus')?.focus()
    if (hasTauri) shell.focus(true).then(field, () => {})
    else field()
    return () => { if (hasTauri) shell.focus(false).catch(() => {}) }
  }, [typingView])

  const openChat = useCallback((chatId, popout) => {
    if (hasTauri) shell.openChat(chatId, Boolean(popout) && !isOutside({ id: chatId })).catch((error) => console.error('RMA: the chat could not open', error))
  }, [])

  const blip = () => { if (!quietNow()) playCue('blip')?.catch?.(() => {}) }
  const show = (slot, heard = false) => {
    setUsageCard(null)
    setFront(slot.id)
    if (slot.chat?.id && slot.chat.badge) feed.current?.seen(slot.chat.id)
    if (!heard) blip()
  }
  // `heard`: the swap around a corner has already made its sound.
  const press = (slot, shift, heard) => {
    const next = pressSlot(slot, { requestChatId: request?.chat.id, clickOpens: prefs.clickOpens, shift })
    // Opened before its badge clears, which can take the chat out of the slot.
    if (next.open) openChat(slot.chat.id, next.open.popout)
    show(slot, heard)
    setPage(next.view)
  }
  const later = () => island.collapse({ requestWaiting: true })
  // The gear opens its card over whatever was there, and closes it again.
  const behind = useRef('overview')
  const toggleQuick = () => {
    if (shownPage === 'quick') return setPage(behind.current)
    behind.current = shownPage
    setPage('quick')
  }
  const readCloud = useCallback(async () => (await feed.current?.cloud())?.state ?? null, [feed])
  const saveAutoFold = (seconds) => {
    if (hasTauri) shell.setAutoFold(seconds).catch((error) => console.error('RMA: the setting could not be saved', error))
    else setPrefs((value) => ({ ...value, autoFoldSeconds: seconds }))
  }
  const openSettings = () => { if (hasTauri) shell.openSettings().catch(() => {}) }
  const showPage = (next) => setPage(next === 'overview' ? openingView({ request: null, slots }) === 'empty' ? 'empty' : 'overview' : next)
  const onDraft = useCallback((patch) => setDraft((value) => ({ ...value, ...patch })), [])
  // A refused start answers the draft it was sent from, not one begun since.
  const onSettle = useCallback((patch) => setDraft((value) => (value.sending ? { ...value, ...patch, sending: false } : value)), [])
  // A field clicked after the keyboard went to another app asks for it again,
  // or what is typed next lands in that app.
  const takeKeyboard = useCallback((field) => {
    if (hasTauri) shell.focus(true).then(() => field?.focus(), () => {})
  }, [])
  const holdOpen = useCallback((on) => island.holdOpen(on), [island])
  // A new chat takes its App's slot and the front; the island folds back.
  const started = (harness) => {
    setDraft((value) => (value.sending ? EMPTY_DRAFT : value))
    if (!asked.current) setFront(`app:${harness}`)
    // A start can take long enough for a request to take the card's place.
    if (shownRef.current !== 'new') return
    setPage('overview')
    island.collapse()
  }

  const act = useRef(null)
  act.current = (event) => {
    const action = islandKeyAction(event, {
      open, view: shownPage, pinned: view.pinned, requestWaiting: Boolean(request), mac,
      inTextField: typesIn(event.target), overrides: loadOverrides(), sending: Boolean(draft.sending),
    })
    if (!action) return false
    if (action.kind === 'cycle' || action.kind === 'slot') {
      const id = action.kind === 'cycle' ? cycleSlot(slots, focused?.id, action.delta) : slotByNumber(slots, action.number)
      const slot = slots.find((s) => s.id === id)
      if (slot) {
        show(slot)
        setPage('overview')
      }
    } else if (action.kind === 'changes') {
      setPage(shownPage === 'changes' ? 'overview' : 'changes')
    } else if (action.kind === 'newChat') {
      setDraft(EMPTY_DRAFT)
    } else if (action.kind === 'settings') {
      openSettings()
    } else if (action.kind === 'pin') island.setPinned(!view.pinned)
    else if (action.kind === 'collapse') island.collapse()
    else later()
    return true
  }
  useEffect(() => {
    const onKey = (event) => {
      if (event.key === 'Escape' || !act.current(event)) return
      event.preventDefault()
      event.stopPropagation()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [])
  // Esc goes through the layer stack, so anything opened over the island closes first.
  useEscLayer(open, () => act.current({ key: 'Escape' }))

  // A corner island always rests with its face showing.
  const hidden = drawn.state === 'folded' && wake && !corner
  // The face in front sits in the corner, with the others around it.
  const around = corner && drawn.state === 'open' && (shownPage === 'overview' || shownPage === 'empty') && !usageCard
  const size = targetSize(drawn.state, sizing)
  const faces = { prefs, bots: bots ?? [] }
  const asking = shownPage === 'request'
  return (
    <div className="isl">
      <div className={`isl-shape is-${drawn.state}${hidden ? ' is-hidden' : ''}${corner ? ` is-corner at-${position}` : ''}`}
        data-motion={drawn.motion}
        style={{ width: size.w, height: size.h }}
        onPointerDown={(event) => { if (event.button === 0) island.press() }}>
        {corner && drawn.state !== 'open' && (
          <Tile slot={focused} others={others} position={position} {...faces}
            peek={peek && drawn.state === 'compact'} onOpen={island.press} onPick={setPicked} />
        )}
        {!corner && drawn.state === 'folded' && !wake && (
          <Folded content={content} empty={style === 'empty'} slot={focused} {...faces} />
        )}
        {!corner && drawn.state === 'compact' && (
          <>
            <button type="button" className="isl-compact-button" aria-label={t('Open the island')}
              style={{ inlineSize: size.w - 2 }} onClick={(event) => { if (event.detail === 0) island.press() }}>
              <Compact chats={chats} slot={focused} others={others} {...faces} gauge={gauge}
                clock={prefs.compactClock ? dateTimeText(now) : null} />
            </button>
            {gauge && (
              <Gauge usage={appUsage(accounts, prefs.usageApp)} beside={others.length > 0}
                onPress={() => {
                  wanted.current = prefs.usageApp
                  island.press()
                }} />
            )}
          </>
        )}
        {drawn.state === 'open' && (
          <>
            {around && chats.connected && (
              <Arc slot={focused} others={otherSlots(slots, focused?.id, ARC_MAX)} position={position} size={size} {...faces}
                pending={picked} onPending={setPicked} onBlip={blip} onChoose={(slot) => press(slot, false, true)} />
            )}
            <div className={`isl-open${around ? ` is-around at-${position}` : ''}`} style={{ blockSize: contentHeight(drawn.state, sizing) - 1 }}>
              {!asking && (
                <Header island={island} pinned={view.pinned} waiting={Boolean(request)}
                  narrow={around}
                  onShowCard={() => setPage('request')} page={shownPage} onPage={showPage} onQuick={toggleQuick}
                  usage={(
                    <UsagePills apps={around ? prefs.usageOpen.slice(0, 2) : prefs.usageOpen} accounts={accounts} shown={usageCard} short={around}
                      onShow={(app) => {
                        setUsageCard((current) => (current === app ? null : app))
                        setPage('overview')
                      }} />
                  )} />
              )}
              {asking ? (
                <Request request={request} item={item} failed={failed} {...faces}
                  slot={slots.find((slot) => slot.id === slotIdOf(request.chat))}
                  sessions={chats.sessions} tools={<SoundButton />} onLater={later} onOpen={openChat}
                  onAnswer={(id, response) => feed.current.answer(id, response)}
                  onType={(field) => {
                    typing.current = true
                    if (hasTauri) shell.focus(true).then(() => field.focus(), () => {})
                  }} />
              ) : shownPage === 'drop' ? (
                <Drop drop={drop} targets={dropTargets(slots)} slot={focused} {...faces} onAsk={askAbout}
                  onEmail={CAN_MAIL ? writeMail : null} />
              ) : shownPage === 'email' && mail ? (
                <Email mail={mail} onMail={onMail} onSend={sendMail} onTyping={island.touch} onKeyboard={takeKeyboard}
                  onCancel={() => {
                    setMail(null)
                    setPage('drop')
                  }} />
              ) : shownPage === 'new' && chats.connected ? (
                <NewChat api={feed.current?.api()} sessions={chats.sessions} draft={draft} onDraft={onDraft}
                  onSettle={onSettle} onStarted={started} onMenu={setMenu} onDialog={holdOpen} onKeyboard={takeKeyboard}
                  onTyping={island.touch} />
              ) : shownPage === 'quick' ? (
                <QuickSettings autoFoldSeconds={prefs.autoFoldSeconds} connected={chats.connected}
                  readCloud={readCloud} onAutoFold={saveAutoFold} onOpenSettings={openSettings} />
              ) : shownPage === 'changes' && chats.connected ? (
                <Changes changes={changes ?? turnChanges(null)} onBack={() => setPage('overview')} />
              ) : !chats.connected ? (
                <div className="isl-empty"><span>{headline(chats)}</span></div>
              ) : shownPage === 'empty' && !usageCard && !corner ? (
                <Empty slots={slots} {...faces} text={headline(chats)} onPress={press}
                  onNewChat={() => setPage('new')} />
              ) : (
                <Overview slot={focused} others={corner ? [] : others} {...faces} turn={turn} changes={changes}
                  onPress={press} onOpen={openChat} onChanges={() => setPage('changes')}
                  card={usageCard && (
                    <UsageCard app={usageCard} accounts={accounts} slot={focused} {...faces}
                      onClose={() => setUsageCard(null)} />
                  )} />
              )}
            </div>
            <Countdown dueAt={view.autoFoldDueAt} delay={view.autoFoldSeconds} />
          </>
        )}
      </div>
    </div>
  )
}
