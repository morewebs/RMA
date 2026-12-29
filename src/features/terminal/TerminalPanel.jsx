// The terminals of one machine, with a tab for each: a page of their own, or
// the ones of a chat's folder beside its messages.

import { useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal, flushSync } from 'react-dom'
import { CaretDown, Plus, X } from '@phosphor-icons/react'
import { requestApp } from '../../app-requests.js'
import ContextMenu from '../../ContextMenu.jsx'
import { isMac, useHint, useKeyboard, useShortcut } from '../../keyboard.jsx'
import { PhoneAction, usePhoneHeader } from '../../phone/PhoneHeader.jsx'
import { actionForCombo, comboFromEvent } from '../../shortcuts.js'
import { toastStore } from '../../toasts.js'
import { visit } from '../../visit-site.js'
import { fileProblem } from '../files/client.js'
import Said from '../files/Said.jsx'
import { isInside, nameOf, samePath } from '../files/paths.js'
import { useStore } from '../files/use-store.js'
import '../files/files.css'
import Keys from './Keys.jsx'
import { terminalsClient } from './client.js'
import { typesElsewhere } from './focus.js'
import { frontOf, keepLetterSize, letterSize, setFront, terminalsOf } from './kept.js'
import Screen, { pasteable } from './Screen.jsx'
import { takeTerminal } from './open-terminal.js'
import { UNDO_MS } from './terminals.js'
import { folderOf, nextTo, tabWords } from './words.js'
import './terminal.css'

const KEPT_DRAWN = 4
const USUAL = { phone: 13, desk: 12 }
const COPIED_MS = 1500
const OWN_KEYS = new Set(['terminal-new', 'terminal-next', 'terminal-previous'])

/**
 * `only` is the folder of a chat: just the terminals opened in it are here, one
 * starts by itself, and the panel goes with the last; `onReopen` brings it back
 * with one. `request` names a folder to open one in.
 */
export default function TerminalPanel({ api, machine, only = null, place, phone, dense = false, picker = null, request = null, chatId = null, onClose = null, onReopen = null }) {
  const client = useMemo(() => terminalsClient(api), [api])
  const terminals = useMemo(() => terminalsOf(machine.key, client), [machine.key, client])
  const { phase, why, seen, tabs: all, shells } = useStore(terminals, terminals.get)
  const tabs = useMemo(() => (only ? all.filter((tab) => tab.folder && isInside(only, tab.folder)) : all), [all, only])
  const words = useMemo(() => tabWords(tabs), [tabs])
  const [chosen, setChosen] = useState(() => frontOf(place))
  const [menu, setMenu] = useState(null)
  const [size, setSize] = useState(() => letterSize(phone ? USUAL.phone : USUAL.desk))
  const [ctrl, setCtrl] = useState(false)
  const [picked, setPicked] = useState(false)
  const [copied, setCopied] = useState(false)
  const [said, setSaid] = useState(null)
  const screens = useRef(new Map())
  const visited = useRef([])
  const strip = useRef(null)
  const root = useRef(null)
  const header = usePhoneHeader()
  const { bindings } = useKeyboard()

  const at = Math.max(0, tabs.findIndex((tab) => tab.key === chosen))
  const front = tabs[at] ?? null
  const key = front?.key ?? null
  if (key && visited.current[0] !== key) visited.current = [key, ...visited.current.filter((each) => each !== key)].slice(0, KEPT_DRAWN)
  const drawn = tabs.filter((tab) => visited.current.includes(tab.key))

  const screen = () => screens.current.get(key) ?? null
  const choose = (next) => { setChosen(next); setFront(place, next); setPicked(false) }
  // The next one starts where the one in front is, though never outside a chat's folder.
  const beside = (tab) => {
    const at = tab ? nextTo(tab, { windows: shells.some((shell) => shell.id === 'cmd') }) : null
    return only && !(at && isInside(only, at)) ? only : at
  }
  const add = (asked) => { const next = terminals.add(asked); choose(next); return next }
  const open = (shell = null) => {
    let next = null
    // A phone shows its keyboard only within the press itself.
    flushSync(() => { next = add({ folder: beside(front), shell, or: only ?? front?.folder ?? null }) })
    if (phone) screens.current.get(next)?.focus()
  }
  const bringBack = (tab, undo) => {
    if (!undo()) { toastStore.push({ title: 'That terminal has ended already' }); return }
    choose(tab.key)
    if (only) onReopen?.()
  }
  const close = (tab) => {
    const i = tabs.indexOf(tab)
    if (tab.key === key) choose((tabs[i + 1] ?? tabs[i - 1])?.key ?? null)
    const last = Boolean(only) && tabs.length === 1
    void terminals.close(tab.key, (undo, { away, over }) => {
      const title = away ? `${words[i]} closes when ${machine.name} is back` : `Closed ${words[i]}`
      const note = { title, key: `terminal:${tab.key}`, duration: UNDO_MS, onGone: over, actions: [{ label: 'Undo', run: () => bringBack(tab, undo) }] }
      // The panel is gone with the last one, and what it would say with it.
      if (phone && !last) setSaid(note)
      else toastStore.push(note)
    })
    if (last) onClose?.()
  }
  const again = (tab) => {
    add({ ...tab.asked, folder: beside(tab), or: tab.folder ?? only })
    void terminals.close(tab.key)
  }

  // ---- what opens by itself
  useEffect(() => terminals.watch(), [terminals])
  useEffect(() => { if (machine.online) void terminals.refresh() }, [machine.online, terminals])
  const arrived = useRef(false)
  const arrive = useEffectEvent(() => {
    const asked = takeTerminal(request)
    if (asked?.folder) {
      const idle = tabs.find((tab) => tab.id && tab.ended === null && tab.busy === false && samePath(nextTo(tab) ?? '', asked.folder))
      if (idle) choose(idle.key)
      else add({ folder: asked.folder })
    } else if (!arrived.current && !tabs.some((tab) => tab.ended !== 0)) add({ folder: only })
    arrived.current = true
  })
  useEffect(() => { if (phase === 'ready' && machine.online) arrive() }, [phase, machine.online, request])
  // One that ended well leaves by itself, as in any other terminal.
  const over = tabs.find((tab) => tab.ended === 0)
  const aside = useRef(false)
  const leave = useEffectEvent((tab) => {
    const at = document.activeElement
    aside.current = tab.key === key && at !== document.body && !root.current?.contains(at)
    close(tab)
  })
  useEffect(() => { if (over) leave(over) }, [over])

  // ---- the keyboard
  const tabButton = () => strip.current?.querySelector('[aria-selected="true"]')
  const onTabs = () => Boolean(strip.current?.contains(document.activeElement))
  // Whoever goes through the tabs with the arrow keys stays on the tabs, and
  // whoever is elsewhere stays there when a terminal ends by itself.
  const walking = useRef(false)
  const focusFront = useEffectEvent(() => {
    if (phone) return
    const stay = walking.current && onTabs()
    const leaveIt = aside.current
    walking.current = false
    aside.current = false
    requestAnimationFrame(() => {
      if (leaveIt || typesElsewhere(root.current)) return
      if (stay) tabButton()?.focus()
      else screen()?.focus()
    })
  })
  useLayoutEffect(() => { if (key) focusFront() }, [key])
  // Its name grows once the shell says where it is.
  const name = front ? words[at] : null
  const inView = () => tabButton()?.closest('.tm-tab').scrollIntoView({ block: 'nearest', inline: 'nearest' })
  useLayoutEffect(() => { if (name) inView() }, [key, name])
  const onStrip = useEffectEvent(inView)
  useEffect(() => {
    if (!strip.current) return undefined
    const watch = new ResizeObserver(() => onStrip())
    watch.observe(strip.current)
    return () => watch.disconnect()
  }, [phone])
  const step = (by) => { if (tabs.length > 1) choose(tabs[(at + by + tabs.length) % tabs.length].key) }
  const actionOf = (event) => { const combo = comboFromEvent(event, isMac); return combo && actionForCombo(bindings, combo) }
  // Ctrl belongs to the shell. The app keeps the keys of its terminals and the
  // one that leads out again, and on a Mac all of its own, which no shell uses.
  const keeps = (event) => {
    const action = actionOf(event)
    return OWN_KEYS.has(action) || action === 'chat-terminal' || action === 'cheat-sheet' || Boolean(isMac && event.metaKey && action)
  }
  const acts = { 'terminal-new': () => open(), 'terminal-next': () => step(1), 'terminal-previous': () => step(-1) }
  const usable = !phone && phase === 'ready'
  useShortcut('terminal-new', acts['terminal-new'], usable)
  useShortcut('terminal-next', acts['terminal-next'], usable)
  useShortcut('terminal-previous', acts['terminal-previous'], usable)
  // Over the chat no shortcut of the app runs, so they are heard here. On its
  // page the key that shows a chat's terminal goes to the tabs and back.
  const onKeyDown = (event) => {
    if (event.defaultPrevented || !usable) return
    const action = actionOf(event)
    if (OWN_KEYS.has(action)) acts[action]()
    else if (action === 'chat-terminal' && !only) { if (onTabs()) screen()?.focus(); else tabButton()?.focus() } else return
    event.preventDefault()
  }
  const hint = useHint('terminal-new')
  useEffect(() => {
    if (!copied) return undefined
    const timer = setTimeout(() => setCopied(false), COPIED_MS)
    return () => clearTimeout(timer)
  }, [copied])

  // On a phone a card would cover which machine this is and whether it answers.
  const say = (note) => setSaid((now) => (note ? { ...note, site: true } : now?.site ? null : now))
  useEffect(() => () => said?.onGone?.(), [said])

  // ---- the menus
  const shellItems = () => shells.map((shell) => ({ label: shell.name, onSelect: () => open(shell.id) }))
  const openMenu = (items) => (event) => { const anchor = event.currentTarget; setMenu((now) => (now?.anchor === anchor ? null : { anchor, items: items() })) }
  const screenMenu = (point) => {
    const here = screen()
    if (!here) return
    setMenu({ ...point, items: [
      { label: 'Copy', disabled: !here.selected(), hint: isMac ? '⌘C' : 'Ctrl+C', onSelect: () => { here.copy(); here.focus() } },
      ...(pasteable() ? [{ label: 'Paste', hint: isMac ? '⌘V' : 'Ctrl+V', onSelect: () => here.paste() }] : []),
      { label: 'Select all', onSelect: here.selectAll },
      { divider: true },
      { label: 'Clear', onSelect: here.clear },
      { label: 'Close terminal', onSelect: () => close(front) },
    ] })
  }
  const phoneItems = () => [
    ...tabs.map((tab, i) => ({ label: words[i], checked: tab.key === key, onSelect: () => choose(tab.key) })),
    ...(tabs.length ? [{ divider: true }] : []),
    ...(shells.length > 1 ? [{ label: 'New terminal', icon: <Plus size={18} />, submenu: shellItems() }] : [{ label: 'New terminal', icon: <Plus size={18} />, onSelect: () => open() }]),
    ...(front ? [{ label: 'Clear', onSelect: () => screen()?.clear() }, { label: `Close ${words[at]}`, icon: <X size={18} />, onSelect: () => close(front) }] : []),
  ]

  // ---- the heading: always which machine, and where
  const ready = phase === 'ready'
  const folder = only ?? (front && folderOf(front))
  const away = Boolean(front?.away) && front.ended === null
  let where = <><span className="pv">{folder ? nameOf(folder) : 'Home'}</span> on <span className="pv">{machine.name}</span></>
  if (away) where = <span role="status">{picker && phone ? 'Reconnecting.' : <>Reconnecting to <span className="pv">{machine.name}</span>.</>} Typing is off.</span>
  else if (picker) where = <span className="pv">{folder && folder !== '~' ? folder : ''}</span>
  else if (!phone) where = <>on <span className="pv">{machine.name}</span></>
  const title = name ?? 'Terminal'
  const closeButton = onClose && <button type="button" className="fm-btn" aria-label="Close the terminal" title="Close the terminal" onClick={onClose}><X size={phone ? 20 : 14} /></button>
  const names = <button type="button" className="tm-name" aria-haspopup="menu" aria-label={`${title}. Terminals`} disabled={!ready} onClick={openMenu(phoneItems)}><span className="pv">{title}</span><CaretDown size={14} aria-hidden="true" /></button>
  const bar = phone ? <>
    {header ? <>
      {createPortal(names, header.title)}
      {ready && <PhoneAction icon={Plus} label="New terminal" disabled={!machine.online} onClick={() => open()} />}
    </> : (
      <header className="fm-head tm-head">
        {names}
        {ready && <button type="button" className="fm-btn" aria-label="New terminal" disabled={!machine.online} onClick={() => open()}><Plus size={20} /></button>}
        {closeButton}
      </header>
    )}
    <div className="tm-where" data-away={away || undefined}>{picker}<span title={folder ?? undefined}>{where}</span></div>
  </> : (
    <header className="fm-head tm-head">
      {picker}
      <div className="tm-tabs" role="tablist" aria-label="Terminals" ref={strip} onWheel={(event) => { if (!event.deltaX) event.currentTarget.scrollLeft += event.deltaY }}>
        {tabs.map((tab, i) => (
          <span className="tm-tab" key={tab.key} data-front={tab.key === key || undefined}>
            <button type="button" role="tab" aria-selected={tab.key === key} tabIndex={tab.key === key ? 0 : -1} title={tab.folder ?? undefined}
              onClick={() => { choose(tab.key); screens.current.get(tab.key)?.focus() }}
              onAuxClick={(event) => { if (event.button === 1) { event.preventDefault(); close(tab) } }}
              onKeyDown={(event) => {
                const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key]
                if (by) { event.preventDefault(); walking.current = true; step(by) } else if (event.key === 'Delete') { event.preventDefault(); walking.current = true; close(tab) }
              }}><span className="pv">{words[i]}</span></button>
            <button type="button" className="tm-tab-x" tabIndex={-1} aria-label={`Close ${words[i]}`} title="Close" onClick={() => close(tab)}><X size={12} /></button>
          </span>
        ))}
      </div>
      {ready && <button type="button" className="fm-btn" aria-label="New terminal" title={hint('New terminal')} disabled={!machine.online} onClick={() => open()}><Plus size={16} /></button>}
      {ready && shells.length > 1 && <button type="button" className="fm-btn tm-shells" aria-label="Choose a shell" title="Choose a shell" aria-haspopup="menu" disabled={!machine.online} onClick={openMenu(shellItems)}><CaretDown size={12} /></button>}
      <p className="tm-where" data-away={away || undefined} title={folder ?? undefined}>{where}</p>
      {closeButton}
    </header>
  )

  let note = null
  if (phase === 'old') {
    note = <div className="fm-note"><p>A terminal on <span className="pv">{machine.name}</span> needs a newer RMA there.</p><button type="button" className="fm-act" onClick={() => requestApp('machine', { id: machine.id })}>Update it in Machines</button></div>
  } else if (why) {
    note = <div className="fm-note" role="alert"><p>{fileProblem(why, machine.name)}</p><button type="button" className="fm-act" onClick={() => requestApp('machine', { id: machine.id })}>Look at it in Machines</button></div>
  } else if (!machine.online ? !tabs.length : phase === 'away') {
    note = <div className="fm-note" role="status"><p><span className="pv">{machine.name}</span> does not answer.</p><p className="fm-quiet">Its terminals open here as soon as it is back.</p></div>
  } else if (phase === 'loading') {
    note = <p className="tm-says tm-says--late" role="status"><span>Connecting to <span className="pv">{machine.name}</span>…</span></p>
  } else if (ready && !tabs.length && arrived.current) {
    note = <div className="fm-note"><p>No terminal is open.</p><button type="button" className="fm-act" onClick={() => open()}>New terminal</button></div>
  }

  return (
    <div className={`fm tm${phone ? ' fm--phone' : ''}${dense ? ' fm--dense' : ''}`} ref={root} onKeyDown={onKeyDown}>
      {bar}
      <div className="tm-body" data-swipe-ignore="" data-sheet-ignore="">
        {note ?? drawn.map((tab) => (
          <Screen key={tab.key} ref={(held) => { if (held) screens.current.set(tab.key, held); else screens.current.delete(tab.key) }}
            client={client} terminals={terminals} tab={tab} active={tab.key === key} online={machine.online} seen={seen} phone={phone} machineName={machine.name}
            size={size} onSize={(next) => { setSize(next); keepLetterSize(next) }} ctrl={ctrl} onCtrl={setCtrl} onPicked={setPicked} keeps={keeps}
            onAgain={() => again(tab)} onHome={only ? null : () => terminals.patch(tab.key, { folder: null, asked: { ...tab.asked, folder: null } })} onClose={() => close(tab)} onMenu={screenMenu}
            onLink={(url) => void visit(url, { machine: machine.id, name: machine.name, chatId, ...(phone ? { say } : {}) })} />
        ))}
      </div>
      {phone && <Said said={said} onDone={() => setSaid(null)} />}
      {phone && front && !note && (
        <Keys ctrl={ctrl} onCtrl={() => setCtrl((on) => !on)} onKey={(name) => screen()?.key(name)} onPaste={() => screen()?.paste()}
          picked={picked} copied={copied} onCopy={() => { screen()?.copy(); setCopied(true) }} onDone={() => screen()?.unselect()} />
      )}
      {menu && <ContextMenu {...menu} label="Terminal" onClose={() => setMenu(null)} />}
    </div>
  )
}
