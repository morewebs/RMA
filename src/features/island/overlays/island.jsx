// The island window's page: the console's own page at ?window=island. It draws
// one shape that hangs from the top of a fixed panel; the shell owns the window
// and tells it where the pointer is. In a plain browser (the mock preview) the
// page's own mouse events stand in for the shell.

import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { CaretUp, PushPin, PushPinSlash, SpeakerHigh, SpeakerSlash } from '@phosphor-icons/react'
import { DaemonApi, loadConnection } from '../../../api/daemon.js'
import { loadArchived } from '../../../archive.js'
import BotFace from '../../../BotFace.jsx'
import { useEscLayer } from '../../../esc-layer.js'
import { t, tn } from '../../../i18n/index.js'
import { useLanguage } from '../../../i18n/react.jsx'
import { hasTauri } from '../../../platform.js'
import { applyPrivacyMode, applyReduceMotion, loadPrefs } from '../../../settings.js'
import { motionAllowed } from '../../../workspace-motion.js'
import { createNotifyStore, isQuietAt } from '../../notify/prefs.js'
import { playCue, soundStore, soundsAvailable, toggleSounds } from '../../sounds/sounds.js'
import { createIslandController } from '../controller.js'
import { refuseDrops } from '../drops.js'
import { createIslandFeed } from '../feed.js'
import { COUNTDOWN_WIDTH, PANEL, countdownFraction, insideShape, shapeRect, shouldPushRect, targetSize } from '../geometry.js'
import { DEFAULT_PREFS, listenIsland, shell } from '../island-ipc.js'
import { islandKeyAction } from '../keys.js'
import '../island.css'

// The window shrinks once the fold has been seen to finish.
const SHRINK_MS = 420
const MAX_ROWS = 3
const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform)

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
    const keys = (event) => { if ((event.ctrlKey || event.metaKey) && ['+', '-', '=', '0'].includes(event.key)) event.preventDefault() }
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
  const [chats, setChats] = useState({ connected: null, rows: [], waiting: 0, working: 0 })
  const feed = useRef(null)
  const pointer = useRef(null)
  const shape = useRef(shapeRect('folded'))

  useEffect(() => {
    const next = createIslandFeed({
      connect,
      archived: loadArchived,
      onSnapshot: setChats,
      onWork: island.reveal,
    })
    feed.current = next
    next.start()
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
        listen('island:screen-changed', () => shell.fitZoom(window.devicePixelRatio).catch(() => {})),
      ])
        // Listening first, so nothing said while the window shows is lost.
        .then(() => shell.hello())
        .then((value) => { if (!gone) setPrefs(value) })
        .catch((error) => console.error('RMA: the island could not start', error))
    } else {
      setPrefs(previewPrefs())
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

  return { island, view, prefs, chats, shape }
}

// The state the page draws. It lags the machine in one direction: the window
// grows back to the panel before the island animates out of the fold.
function useDrawnState(state, wake, shape) {
  const [drawn, setDrawn] = useState({ state, motion: 'close' })
  // The shell first shows the window already folded.
  const last = useRef({ state: 'folded', rect: null, shrunk: true })

  useEffect(() => {
    let gone = false
    const rect = shapeRect(state, { wake })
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
      timer = setTimeout(() => {
        last.current.shrunk = true
        if (hasTauri) shell.setFolded(true, targetSize('folded', { wake })).catch(() => {})
      }, SHRINK_MS)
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
  }, [state, wake, shape])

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

function headline({ connected, waiting, working }) {
  if (connected === null) return ''
  if (!connected) return t('Connecting to RMA')
  if (waiting) return tn('{count} chat needs you', '{count} chats need you', waiting)
  if (working) return tn('{count} chat working', '{count} chats working', working)
  return t('Nothing is running right now.')
}

const faceId = (chats) => chats.rows[0]?.id ?? 'island'
const tone = (chats) => (chats.waiting ? 'waiting' : chats.working ? 'working' : 'idle')

function Compact({ chats }) {
  return (
    <div className="isl-compact">
      <BotFace botId={faceId(chats)} className="isl-face" />
      <span className="isl-line">{headline(chats)}</span>
      <span className={`isl-dot is-${tone(chats)}`} aria-hidden="true" />
    </div>
  )
}

function Header({ island, pinned }) {
  const sounds = useSyncExternalStore(soundStore.subscribe, soundStore.read)
  const pinLabel = pinned ? t('Let it fold') : t('Keep open')
  const soundLabel = sounds.on ? t('Turn sound off') : t('Turn sound on')
  return (
    <div className="isl-head">
      <span className="isl-title">{t('Chats')}</span>
      {soundsAvailable && (
        <button type="button" className="isl-button" aria-label={soundLabel} title={soundLabel}
          onClick={() => toggleSounds()}>
          {sounds.on ? <SpeakerHigh aria-hidden="true" /> : <SpeakerSlash aria-hidden="true" />}
        </button>
      )}
      <button type="button" className="isl-button isl-pin" aria-pressed={pinned} aria-label={t('Keep open')}
        title={pinLabel} onClick={() => island.setPinned(!pinned)}>
        {pinned ? <PushPinSlash aria-hidden="true" /> : <PushPin aria-hidden="true" />}
      </button>
      <button type="button" className="isl-button" aria-label={t('Fold')} title={t('Fold')}
        onClick={() => island.collapse()}>
        <CaretUp aria-hidden="true" />
      </button>
    </div>
  )
}

function Open({ island, pinned, chats }) {
  const extra = chats.rows.length > MAX_ROWS ? chats.rows.length - MAX_ROWS + 1 : 0
  const rows = chats.rows.slice(0, extra ? MAX_ROWS - 1 : MAX_ROWS)
  return (
    <div className="isl-open">
      <Header island={island} pinned={pinned} />
      {rows.length && chats.connected ? (
        <ul className="isl-rows">
          {rows.map((row) => (
            <li className="isl-row" key={row.id}>
              <BotFace botId={row.id} className="isl-face" />
              <span className="isl-name pv">{row.title}</span>
              <span className={`isl-status is-${row.waiting ? 'waiting' : 'working'}`}>
                {row.waiting ? t('Needs you') : t('Working')}
              </span>
            </li>
          ))}
          {extra > 0 && <li className="isl-more">{tn('{count} more chat', '{count} more chats', extra)}</li>}
        </ul>
      ) : (
        <div className="isl-empty">
          <BotFace botId="island" className="isl-face isl-face--large" />
          <span>{headline(chats)}</span>
        </div>
      )}
    </div>
  )
}

export default function Island() {
  useLanguage()
  useMainWindowPrefs()
  useFixedZoom()
  useEffect(() => refuseDrops(window), [])
  const { island, view, prefs, chats, shape } = useIsland()
  const wake = Boolean(prefs?.hideWhenFolded)
  const drawn = useDrawnState(view.state, wake, shape)

  const open = view.state === 'open'
  useEffect(() => {
    const onKey = (event) => {
      if (event.key === 'Escape') return
      const action = islandKeyAction(event, { open, pinned: view.pinned, mac })
      if (action !== 'pin') return
      event.preventDefault()
      island.setPinned(!view.pinned)
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [island, open, view.pinned])
  // Esc goes through the layer stack, so anything opened over the island closes first.
  useEscLayer(open, () => {
    if (islandKeyAction({ key: 'Escape' }, { open, pinned: view.pinned }) === 'collapse') island.collapse()
  })

  const hidden = drawn.state === 'folded' && wake
  const size = targetSize(drawn.state, { wake })
  return (
    <div className="isl">
      <div className={`isl-shape is-${drawn.state}${hidden ? ' is-hidden' : ''}`} data-motion={drawn.motion}
        style={{ width: size.w, height: size.h }}
        onPointerDown={(event) => { if (event.button === 0) island.press() }}>
        {drawn.state === 'folded' && !wake && (
          <div className="isl-folded"><BotFace botId={faceId(chats)} className="isl-face" /></div>
        )}
        {drawn.state === 'compact' && (
          <button type="button" className="isl-compact-button" aria-label={t('Open the island')}
            onClick={(event) => { if (event.detail === 0) island.press() }}>
            <Compact chats={chats} />
          </button>
        )}
        {drawn.state === 'open' && (
          <>
            <Open island={island} pinned={view.pinned} chats={chats} />
            <Countdown dueAt={view.autoFoldDueAt} delay={view.autoFoldSeconds} />
          </>
        )}
      </div>
    </div>
  )
}
