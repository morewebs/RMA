// One terminal on the page: it is drawn by screen.js, kept up to date by
// link.js, and says in words what the screen itself cannot.

import { useEffect, useEffectEvent, useImperativeHandle, useRef, useState } from 'react'
import { haptic } from '../../haptics.js'
import { fileProblem, isAway } from '../files/client.js'
import { typesElsewhere } from './focus.js'
import { fitting } from './kept.js'
import { keyWord, withCtrl } from './keys.js'
import { STALE_MS, createLink } from './link.js'
import { bytesOf, createScreen, fontReady } from './screen.js'
import { linkAt, listenToFingers, wordAt } from './touch.js'
import Typist from './Typist.jsx'

/** `clipboard.readText` is refused without a press, and missing in some webviews. */
export const pasteable = () => Boolean(navigator.clipboard?.readText)

/**
 * `ref` has what the keys and the menu around it do: `focus`, `key`, `paste`,
 * `copy`, `clear`, `selectAll`, `selected`, `unselect`.
 */
export default function Screen({ ref, client, terminals, tab, active, online, seen, phone, machineName, size, onSize, ctrl, onCtrl, onPicked, keeps, onAgain, onHome, onClose, onMenu, onLink }) {
  const host = useRef(null)
  const typist = useRef(null)
  const screen = useRef(null)
  const link = useRef(null)
  // Asked for, or typed, before there was a screen or a shell to have it.
  const early = useRef({ focus: false, typed: [] })
  const [state, setState] = useState(null)
  const [problem, setProblem] = useState(null)
  const [tries, setTries] = useState(0)
  // Typed before there was a shell, and thrown away since.
  const [dropped, setDropped] = useState(false)
  const latest = useRef(null)
  latest.current = { active, size, ctrl, tab }

  const over = state?.phase === 'gone' || (tab.ended ?? null) !== null
  const away = state?.phase === 'away'
  const homeless = problem?.code === 'missing' && Boolean(onHome)

  const send = (bytes) => {
    if (dropped) setDropped(false)
    if (link.current) return link.current.type(bytes)
    if (!latest.current.tab.id && !problem) early.current.typed.push({ bytes, at: Date.now() })
    return false
  }
  const type = (text) => {
    let typed = text
    if (latest.current.ctrl) {
      onCtrl(false)
      typed = text.length === 1 ? withCtrl(text) ?? text : text
    }
    screen.current?.term.scrollToBottom()
    return send(bytesOf(typed))
  }
  const paste = (text) => { if (text) screen.current?.term.paste(text) }
  const focus = () => {
    if (phone) typist.current?.focus()
    else if (screen.current) screen.current.term.focus()
    else early.current.focus = true
  }

  const onScreen = useEffectEvent((next) => {
    setState(next)
    terminals.patch(tab.key, { ...(next.title ? { title: next.title } : {}), ended: next.ended, away: next.phase === 'away' })
  })
  const wired = useEffectEvent((name, value) => ({ keeps, picked: onPicked, menu: onMenu, link: onLink, send })[name]?.(value))

  useEffect(() => {
    const stop = new AbortController()
    let drawn = null
    let watch = null
    let fingers = null
    void (async () => {
      await fontReady(latest.current.size)
      if (stop.signal.aborted) return
      drawn = createScreen(host.current, {
        fontSize: latest.current.size, phone,
        on: {
          focused: () => typist.current?.focus(),
          type: (bytes) => wired('send', bytes),
          link: (url) => wired('link', url),
          answers: () => link.current?.answers() ?? false,
          keeps: (event) => wired('keeps', event),
        },
      })
      screen.current = drawn
      if (early.current.focus) {
        early.current.focus = false
        if (!typesElsewhere(host.current.closest('.tm'))) drawn.term.focus()
      }
      drawn.term.onSelectionChange(() => wired('picked', drawn.term.hasSelection()))
      const room = () => { const { clientWidth = 0, clientHeight = 0 } = host.current ?? {}; return clientWidth && clientHeight ? drawn.room(clientWidth, clientHeight) : null }
      const fit = () => { const next = room(); if (next) link.current?.fit(next) }
      drawn.fit = fit
      watch = new ResizeObserver(fit)
      let opened = null
      let id = latest.current.tab.id
      let asked = true
      if (!id) {
        opened = room() ?? { cols: 80, rows: 24 }
        drawn.resize(opened.cols, opened.rows)
        try {
          const view = await terminals.start(tab.key, opened)
          if (stop.signal.aborted || !view) return
          id = view.id
          asked = !view.elsewhere
        } catch (err) {
          if (stop.signal.aborted) return
          if (early.current.typed.splice(0).length) setDropped(true)
          setProblem(err)
          return
        }
      }
      link.current = createLink({ client, id, screen: drawn, opened, onChange: onScreen })
      setState(link.current.get())
      link.current.show(latest.current.active)
      // A command is only good for the moment and the folder it was meant for.
      const typed = early.current.typed.splice(0)
      if (typed.length && (!asked || Date.now() - typed[0].at > STALE_MS)) setDropped(true)
      else for (const { bytes } of typed) link.current.type(bytes)
      watch.observe(host.current)
      fit()
      if (latest.current.active) link.current.claim()
      if (phone) fingers = touch(drawn)
    })()
    return () => {
      stop.abort()
      watch?.disconnect()
      fingers?.()
      link.current?.stop()
      link.current = null
      screen.current = null
      drawn?.dispose()
    }
  }, [client, terminals, tab.key, phone, tries])

  // ---- fingers
  const touch = (drawn) => {
    const { term } = drawn
    const spot = (x, y) => {
      const { left, top, width, height } = drawn.cell()
      const col = Math.max(0, Math.min(term.cols - 1, Math.floor((x - left) / width)))
      const row = Math.max(0, Math.min(term.rows - 1, Math.floor((y - top) / height)))
      return [col, row + term.buffer.active.viewportY]
    }
    let rest = 0
    let held = null
    let began = null
    return listenToFingers(host.current, {
      tap(x, y) {
        if (term.hasSelection()) return term.clearSelection()
        const [col, row] = spot(x, y)
        const url = linkAt(term.buffer.active, col, row, term.cols)
        if (url) return wired('link', url)
        link.current?.claim()
        typist.current?.focus()
      },
      scroll(_dx, dy) {
        rest += dy / drawn.cell().height
        const lines = Math.trunc(rest)
        if (!lines) return
        rest -= lines
        if (term.modes.mouseTrackingMode !== 'none') {
          const { left, top, width } = host.current.getBoundingClientRect()
          term.element.querySelector('.xterm-screen').dispatchEvent(new WheelEvent('wheel', { deltaY: lines, deltaMode: 1, clientX: left + width / 2, clientY: top + 20, bubbles: true, cancelable: true }))
        } else if (term.buffer.active.type === 'alternate') {
          // A pager or an editor has the whole screen and scrolls by its own keys.
          link.current?.type(bytesOf(keyWord(lines < 0 ? 'ArrowUp' : 'ArrowDown', { app: term.modes.applicationCursorKeysMode }).repeat(Math.min(10, Math.abs(lines)))))
        } else term.scrollLines(lines)
      },
      pinch(scale, done) {
        began ??= term.options.fontSize
        if (done) { onSize(fitting(term.options.fontSize)); began = null; return }
        const next = fitting(began * scale)
        if (next !== term.options.fontSize) { drawn.font(next); drawn.fit() }
      },
      hold(x, y) {
        const [col, row] = spot(x, y)
        const word = wordAt(term.buffer.active, col, row, term.cols)
        haptic('tick')
        if (word) { held = { at: word[0] * term.cols + word[1], length: word[2] }; term.select(word[1], word[0], word[2]) } else { held = { at: row * term.cols, length: term.cols }; term.selectLines(row, row) }
      },
      extend(x, y) {
        if (!held) return
        const [col, row] = spot(x, y)
        const at = row * term.cols + col
        const from = Math.min(held.at, at)
        const to = Math.max(held.at + held.length, at + 1)
        term.select(from % term.cols, Math.floor(from / term.cols), to - from)
      },
      release() { held = null },
    }, { calm: drawn.calm })
  }

  // ---- in front, or behind another tab
  useEffect(() => {
    link.current?.show(active)
    terminals.patch(tab.key, { shown: active })
    if (!active) return undefined
    if (screen.current) { screen.current.fit(); link.current?.claim() }
    return () => terminals.patch(tab.key, { shown: false })
  }, [active, terminals, tab.key])
  useEffect(() => { if (online) link.current?.poke() }, [online])
  useEffect(() => { if (screen.current && screen.current.term.options.fontSize !== size) { screen.current.font(size); screen.current.fit() } }, [size])

  useImperativeHandle(ref, () => ({
    focus,
    focused: () => (phone ? typist.current?.focused() : host.current?.contains(document.activeElement)) ?? false,
    key: (name) => type(keyWord(name, { ctrl: latest.current.ctrl, app: screen.current?.term.modes.applicationCursorKeysMode })),
    async paste() { try { paste(await navigator.clipboard.readText()) } catch { /* the person said no */ } focus() },
    copy: () => { const done = screen.current?.copy(); screen.current?.term.clearSelection(); return done },
    clear: () => { screen.current?.term.clear(); focus() },
    selectAll: () => screen.current?.term.selectAll(),
    selected: () => Boolean(screen.current?.term.hasSelection()),
    unselect: () => screen.current?.term.clearSelection(),
  }))

  // ---- once more, when it could not be opened
  const retry = (home = false) => {
    if (home) onHome()
    setProblem(null)
    setTries((n) => n + 1)
    if (phone) typist.current?.focus()
    else early.current.focus = true
  }
  const failedAt = useRef(null)
  const answered = useEffectEvent(() => {
    if (!problem || !isAway(problem)) { failedAt.current = null; return }
    if (failedAt.current?.problem !== problem) failedAt.current = { problem, seen }
    else if (online && seen > failedAt.current.seen) {
      // Nobody went elsewhere meanwhile, so typing goes on here.
      if (active && !phone && document.activeElement === document.body) early.current.focus = true
      setProblem(null)
      setTries((n) => n + 1)
    }
  })
  useEffect(() => { answered() }, [problem, online, seen])

  const enter = (event) => { if (over && event.key === 'Enter' && !event.target.closest('button')) { event.preventDefault(); onAgain() } }
  const ended = tab.ended ?? null
  return (
    <div className="tm-screen" data-active={active || undefined} data-away={away || undefined} data-problem={problem ? '' : undefined} inert={!active} role="tabpanel" aria-label={`Terminal on ${machineName}`} onKeyDownCapture={enter}
      onContextMenu={(event) => { event.preventDefault(); event.stopPropagation(); if (!phone) onMenu({ x: event.clientX, y: event.clientY }) }}>
      <div className="tm-host pv" ref={host} onPointerDownCapture={() => { if (!phone) link.current?.claim() }} />
      {phone && <Typist ref={typist} modes={() => screen.current?.term.modes ?? {}} onText={(text, pasted) => (pasted ? paste(text) : type(text))} />}
      {active && !problem && (!state || state.phase === 'opening') && <p className="tm-says tm-says--top tm-says--late" role="status"><span>Connecting to <span className="pv">{machineName}</span>…</span></p>}
      {over && (
        <p className="tm-says" role="status">
          <span>{ended === null ? `${machineName} ended this terminal. It may have restarted.` : ended < 0 ? 'Ended.' : `Ended with code ${ended}`}</span>
          <button type="button" className="fm-act" onClick={onAgain}>New terminal</button>
          <button type="button" className="fm-act fm-act--quiet" onClick={onClose}>Close</button>
        </p>
      )}
      {active && !over && !problem && (dropped || state?.lost) && <p className="tm-says" role="status"><span>{dropped ? 'What you typed before it opened was not sent.' : 'What you typed last may not have arrived.'}</span></p>}
      {problem && (
        <p className="tm-says tm-says--top" role="alert">
          <span>{fileProblem(problem, machineName)}</span>
          <button type="button" className="fm-act" onClick={() => retry(homeless)}>{homeless ? 'Open the home folder' : 'Try again'}</button>
        </p>
      )}
    </div>
  )
}
