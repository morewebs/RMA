// A composer's / and @ menus as a hook: it follows the caret, asks the
// machine that runs the chat what its harness offers (commands, agents,
// MCP servers) and which files match, and hands back the menu to render
// plus the key handling the textarea runs first. The composer stays the
// owner of its text.

import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useConsole } from './state/console.jsx'
import ComposerMenu from './ComposerMenu.jsx'
import SlashMenu, { SlashSheet } from './SlashMenu.jsx'
import {
  applyPick,
  argItems,
  chatInsertion,
  filesForQuery,
  firstPickableIndex,
  holdDismissal,
  knownChats,
  mentionItems,
  menuAt,
  menuKeyOf,
  ownCommands,
  stepPickableIndex,
} from './composer-menus.js'
import { activeSessions } from './archive.js'
import { createBotsClient } from './bots.js'
import { beginCompletion } from './composer-actions.js'
import { usePhoneLayout } from './phone-layout.js'
import { consoleCommands, pendingHint } from './slash-actions.js'
import { effortStep, slashRows, withoutSlash } from './slash-menu.js'

const NO_CHATS = new Set()

export function useComposerMenus({
  text,
  setText,
  inputRef,
  harness,
  workspace = null,
  sessionId = null,
  deviceId = null,
  inChat = false,
  cloudReady = false,
  choicesFor = null,
  // What the / panel can do in this message box (slash-menu.js, restingRows).
  panel = null,
  // The actions of RMA's own words this message box can run; null is all.
  runs = null,
  // Whether naming a bot here sends the message to it, so @ offers them.
  bots = false,
  enabled = true,
}) {
  const { apiFor, commandsFor, commandsRev, filesFor, chats, sessions, archived, connection } = useConsole()
  const [caret, setCaret] = useState(0)
  const [active, setActive] = useState(0)
  // The menu the user closed with Esc stays closed until the caret leaves
  // its word.
  const [dismissed, setDismissed] = useState(null)
  const [view, setView] = useState(null)
  // The last ask for this harness failed: the menus say so instead of
  // showing rows that belong to another harness or another chat.
  const [unavailable, setUnavailable] = useState(false)
  const [files, setFiles] = useState(null)
  // The file ask fails on its own: it is a separate request to the machine, so
  // its failure gets its own line and never borrows the commands' one.
  const [filesFailed, setFilesFailed] = useState(false)
  const menuId = useId()
  // The effort picked in the panel, until the chat has it: the next step
  // counts from here.
  const [wanted, setWanted] = useState(null)
  // Where the / button put a slash. Closing the panel takes that one back.
  const placed = useRef(null)
  // On a phone the / button opens a sheet and writes nothing in the message.
  const phone = usePhoneLayout()
  const [sheet, setSheet] = useState(false)

  // /effort is offered with the values it takes, as its row in the panel is.
  const canRun = (c) => {
    const word = c.action ?? c.name
    return (!runs || runs.includes(word)) && (word !== 'effort' || Boolean(panel?.effort?.tiers?.length))
  }
  const listed = (view?.commands ?? []).filter((c) => c.route !== 'console' || canRun(c))
  const appConsole = consoleCommands(listed)
  const menu = enabled ? menuAt(text, caret, appConsole) : null
  const menuKey = menuKeyOf(menu)
  const open = Boolean(menu) && dismissed !== menuKey

  // An Esc shuts the word it was pressed in, not the composer: once the caret
  // has left that word (the box was cleared, the caret moved on) the
  // dismissal is spent, so the next "/" or "@" opens the menu again.
  useEffect(() => {
    setDismissed((held) => holdDismissal(menu, held))
  }, [menuKey])

  // What the harness offers here: asked when the chat (or the harness and
  // folder a new chat will use) changes, and again when the daemon comes
  // back - a failed ask has to retry on its own, since nothing else about
  // the ask changes.
  const target = `${deviceId ?? ''}|${sessionId ?? ''}|${harness ?? ''}|${workspace ?? ''}`
  const [shownTarget, setShownTarget] = useState(target)
  const opened = sheet || (Boolean(menu) && (menu.kind === '/' || menu.kind === '@'))
  useEffect(() => {
    // A new chat is not the last one: drop the previous answer while this ask
    // is in flight, so a rejection leaves an honest empty menu rather than
    // the commands and agents of the harness the user just left. The same
    // chat asking again (a command folder changed, the menu opened) keeps
    // its rows on screen until the answer lands, so nothing flickers.
    const sameChat = shownTarget === target
    if (!sameChat) {
      setView(null)
      setShownTarget(target)
    }
    setUnavailable(false)
    if (!enabled || (!harness && !sessionId)) return undefined
    let live = true
    // Opening the menu asks again past the cache: another machine's list
    // has no revision this console hears, so this is when it shows.
    commandsFor({ harness, workspace, session: sessionId, deviceId, fresh: opened && sameChat })
      .then((next) => {
        if (live) setView(next)
      })
      .catch(() => {
        if (live) setUnavailable(true)
      })
    return () => {
      live = false
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, target, commandsFor, commandsRev, connection?.state, opened])

  // Said in place of a list the machine did not answer. What it names is the
  // whole of the retry: the ask runs again when the chat or harness changes,
  // or when the daemon reconnects. Reopening the menu on the same word does
  // not ask again, so it is not offered here.
  const unavailableLine = unavailable
    ? 'Commands and agents did not load. They load again when you switch chats or the connection comes back.'
    : null

  // Said in place of the files when their ask failed. Files are asked again on
  // every typing stop, so the way out is to keep typing, and the line says
  // that rather than offering a control the menu does not have.
  const filesUnavailableLine = filesFailed ? 'Files did not load. They are asked again as you type.' : null

  // Files for the @ word, a beat after typing stops.
  const fileQuery = open && menu.kind === '@' ? menu.query : null
  useEffect(() => {
    if (fileQuery == null) return undefined
    // The answer before this one is kept on screen while this word's own ask
    // is in flight, narrowed by filesForQuery to what still matches. An ask
    // that fails leaves this word with nothing rather than the rows of the
    // word before it - and says so, because an empty menu with no line reads
    // as "this word matches no files". One that was dropped for a newer word
    // writes nothing at all.
    let live = true
    setFilesFailed(false)
    const controller = new AbortController()
    const timer = setTimeout(() => {
      filesFor({ workspace, session: sessionId, deviceId, q: fileQuery, signal: controller.signal })
        .then((found) => {
          if (!live) return
          setFiles({ q: fileQuery, entries: found?.entries ?? [] })
          setFilesFailed(false)
        })
        .catch(() => {
          if (!live) return
          setFiles({ q: fileQuery, entries: [] })
          setFilesFailed(true)
        })
    }, 120)
    return () => {
      live = false
      clearTimeout(timer)
      controller.abort()
    }
  }, [fileQuery, workspace, sessionId, deviceId, filesFor])

  // The machine's bots, asked as the @ list opens. An older machine has none.
  const [named, setNamed] = useState({ place: null, bots: [] })
  const place = deviceId ?? ''
  const asksBots = bots && open && menu.kind === '@'
  useEffect(() => {
    if (!asksBots) return undefined
    let live = true
    createBotsClient({ api: apiFor?.(deviceId) ?? null }).list()
      .then(({ workspace }) => live && setNamed({ place, bots: workspace.bots }))
      .catch(() => {})
    return () => { live = false }
  }, [asksBots, apiFor, deviceId, place])

  // Other chats to point at: the most recent first, never this one.
  const otherChats = useMemo(
    () =>
      activeSessions(knownChats(chats, sessions), archived ?? NO_CHATS)
        .filter((c) => c.id !== sessionId)
        .sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0))
        .slice(0, 50),
    [chats, sessions, archived, sessionId],
  )

  const commandRows = (query) => slashRows(query, {
    commands: listed,
    own: ownCommands({ inChat, cloud: cloudReady }).filter(canRun),
    inChat,
    panel: {
      ...panel,
      effort: panel?.effort && { ...panel.effort, value: wanted ?? panel.effort.value },
    },
    unavailable: unavailableLine,
  })
  let items = []
  if (open) {
    if (menu.kind === '/') {
      items = commandRows(menu.query)
    } else if (menu.kind === '@') {
      items = mentionItems(menu.query, {
        bots: bots && named.place === place ? named.bots : [],
        files: filesForQuery(files, menu.query),
        agents: view?.agents ?? [],
        servers: view?.mcp_servers ?? [],
        chats: otherChats,
        harness: view?.harness ?? harness,
        unavailable: unavailableLine,
        filesUnavailable: filesUnavailableLine,
      })
    } else {
      items = argItems(menu.query, choicesFor?.(menu.arg) ?? [])
    }
  }

  // A new menu (or a new word) starts at its first usable row (never a
  // disabled command or a note).
  const firstUsable = firstPickableIndex(items)
  useEffect(() => {
    setActive(firstUsable)
  }, [menuKey, menu?.query, firstUsable])

  const resolvedActive =
    active >= 0 && active < items.length && items[active] && !items[active].note && !items[active].disabled
      ? active
      : firstUsable

  const pickEffort = useCallback((row, tier) => {
    if (!tier) return
    setWanted(tier)
    Promise.resolve(row.set(tier)).catch(() => {}).finally(() => setWanted((held) => (held === tier ? null : held)))
  }, [])

  const write = (next) => {
    setText(next.text)
    setCaret(next.caret)
    requestAnimationFrame(() => {
      const el = inputRef.current
      if (!el) return
      el.focus()
      el.setSelectionRange(next.caret, next.caret)
    })
  }

  const pickFromSheet = (item) => {
    if (item.kind === 'switch') return item.set(!item.on)
    setSheet(false)
    if (item.kind === 'action') return item.run()
    const field = inputRef.current
    const at = beginCompletion(field?.value ?? text, field?.selectionStart, field?.selectionEnd, '/')
    write(applyPick(at.text, { start: at.caret - 1, end: at.caret }, item.insertion, { space: item.space !== false }))
  }

  const pick = (item) => {
    if (!item || item.disabled || !menu) return
    // A value changes in place, and the panel stays for the next one.
    if (item.kind === 'slider') return
    if (item.kind === 'switch') {
      item.set(!item.on)
      return
    }
    placed.current = null
    if (item.kind === 'action') {
      const next = withoutSlash(text, menu)
      // The draft and the field are as they will stay before the row acts:
      // a picker measures its button, and @ is written where the / was.
      const field = inputRef.current
      flushSync(() => {
        setText(next.text)
        setCaret(next.caret)
      })
      field?.setSelectionRange(next.caret, next.caret)
      item.run()
      return
    }
    write(applyPick(text, menu, item.insertion, { space: item.space !== false }))
  }

  // Runs before the composer's own keys; true means it took the key.
  const onKeyDown = (e) => {
    if (!open) return false
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      dismiss()
      return true
    }
    if (!items.length) return false
    const effort = e.shiftKey || e.ctrlKey || e.metaKey || e.altKey ? null : effortStep(items[resolvedActive], e.key)
    if (effort) {
      e.preventDefault()
      e.stopPropagation()
      pickEffort(items[resolvedActive], effort.tier)
      return true
    }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      e.stopPropagation()
      const step = e.key === 'ArrowDown' ? 1 : -1
      setActive((i) => stepPickableIndex(items, i, step))
      return true
    }
    if ((e.key === 'Enter' || e.key === 'Tab') && !e.shiftKey) {
      if (resolvedActive < 0) return false
      e.preventDefault()
      e.stopPropagation()
      pick(items[resolvedActive])
      return true
    }
    return false
  }

  // The caret, wherever the textarea reports it.
  const track = (e) => setCaret(e.target.selectionStart ?? 0)

  // Closing the menu without moving the caret: the same dismissal Escape
  // raises, so a click away leaves the word exactly as Esc would. Without it
  // the list stayed on screen over a composer nobody was typing in, because
  // the caret never moved and nothing recomputed the menu.
  const dismiss = () => {
    const mine = menu?.kind === '/' && !menu.query && placed.current === menu.start
    placed.current = null
    if (!mine) return setDismissed(menuKey)
    const next = withoutSlash(text, menu)
    setText(next.text)
    setCaret(next.caret)
  }

  const menuElement =
    open && items.length > 0 && menu.kind === '/' ? (
      <SlashMenu id={menuId} rows={items} active={resolvedActive} query={menu.query}
        onPick={pick} onPoint={setActive} onEffort={pickEffort} />
    ) : open && items.length > 0 ? (
      <ComposerMenu
        items={items}
        active={resolvedActive}
        query={menu?.query ?? ''}
        kind={menu?.kind ?? '/'}
        onPick={pick}
        onHover={(idx) => {
          if (items[idx] && !items[idx].disabled && !items[idx].note) setActive(idx)
        }}
      />
    ) : null
  // With no menu up, a command just picked shows what it takes.
  const hint = !menuElement && enabled ? pendingHint(text, caret, view?.commands ?? []) : null
  const element =
    menuElement ??
    (hint ? (
      <div className="cm-arghint" aria-live="polite">
        <span className="cm-arghint-name">/{hint.name}</span> {hint.hint}
      </div>
    ) : null)

  const begin = (marker) => {
    if (phone && marker === '/') return setSheet(true)
    const field = inputRef.current
    const next = beginCompletion(field?.value ?? text, field?.selectionStart, field?.selectionEnd, marker)
    setDismissed(null)
    setText(next.text)
    setCaret(next.caret)
    placed.current = marker === '/' ? next.caret - 1 : null
    requestAnimationFrame(() => {
      field?.focus()
      field?.setSelectionRange(next.caret, next.caret)
    })
  }

  // Points the message at another chat, written where the caret is.
  const mentionChat = (chat) => {
    const field = inputRef.current
    const at = beginCompletion(field?.value ?? text, field?.selectionStart, field?.selectionEnd, '@')
    write(applyPick(at.text, { start: at.caret - 1, end: at.caret }, chatInsertion(chat)))
  }

  const slashOpen = Boolean(menuElement) && menu?.kind === '/'
  return {
    element: <>
      {element}
      {sheet && <SlashSheet rows={commandRows('')} onPick={pickFromSheet} onEffort={pickEffort} onClose={() => setSheet(false)} />}
    </>,
    onKeyDown,
    track,
    dismiss,
    begin,
    otherChats,
    mentionChat,
    open: Boolean(menuElement),
    slashOpen: slashOpen || sheet,
    // The / button: opens the panel, and closes it again.
    toggleSlash: () => (slashOpen ? dismiss() : begin('/')),
    // For the message field, so a screen reader hears the row the arrows are on.
    fieldProps: slashOpen
      ? { 'aria-controls': menuId, 'aria-activedescendant': resolvedActive < 0 ? undefined : `${menuId}-${resolvedActive}` }
      : {},
    appCommands: appConsole,
    commands: view?.commands ?? [],
    // Whether the App has said what commands it has.
    listed: Boolean(view),
  }
}
