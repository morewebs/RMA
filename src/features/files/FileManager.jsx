// The files of one machine: its folders, and the file that is open. The same
// thing as a page, beside a chat, and on a phone; only the room differs.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  ArrowClockwise, ArrowUp, CaretDown, ChatCircleDots, CheckSquare, ClipboardText, Copy, CopySimple, DotsThree, DownloadSimple, FilePlus, FolderOpen, FolderPlus,
  ListBullets, MagnifyingGlass, NotePencil, PencilSimple, Plus, Scissors, SquaresFour, Star, TerminalWindow, Trash, UploadSimple, X,
} from '@phosphor-icons/react'
import ContextMenu from '../../ContextMenu.jsx'
import FolderPickerModal from '../../FolderPickerModal.jsx'
import { PhoneAction, PhoneBack, usePhoneHeader } from '../../phone/PhoneHeader.jsx'
import { requestApp } from '../../app-requests.js'
import { openTerminal } from '../terminal/open-terminal.js'
import { toastStore } from '../../toasts.js'
import { useBack } from '../../use-back.js'
import Bin from './Bin.jsx'
import FileList, { DRAG_TYPE } from './FileList.jsx'
import Found from './Found.jsx'
import OpenFile, { Loading } from './OpenFile.jsx'
import PathBar from './PathBar.jsx'
import Places, { BIN, usePlaceGroups } from './Places.jsx'
import Question from './Question.jsx'
import Said from './Said.jsx'
import Transfers from './Transfers.jsx'
import { aboutFiles, aboutLines } from './ask-words.js'
import { filesClient, isAway, readWhole, tooOld, fileProblem } from './client.js'
import { drafts } from './drafts.js'
import { filesMemory } from './memory.js'
import { folderPicker } from './pick-folder.js'
import { lookForOld, oldMachines } from './old-machines.js'
import { isInside, joinPath, nameOf, parentOf, samePath, typedPath } from './paths.js'
import { SORTS, choiceWord, deletedNames, itemsWord, kindOf, mostlyPictures, readsAsText, sizeWord, sortRows, visibleRows } from './rows.js'
import { canShow, droppedEntries, showHere, showWord } from './save-here.js'
import { NOTHING, all, settle } from './selection.js'
import { clipboard, dragged, useFileActions } from './use-actions.js'
import { useFound } from './use-found.js'
import { useFolder, usePlaces } from './use-folder.js'
import { useStore } from './use-store.js'
import './files.css'

const BESIDE = 860
const WITH_PLACES = 1100
const NONE = []
const WRITES = 'input, textarea, iframe, [contenteditable="true"]'
const MAC = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform)
const key = (combo) => (MAC ? combo.replace('Ctrl+', '⌘').replace('Alt+', '⌥').replace('Shift+', '⇧') : combo)

function useWidth(ref) {
  const [width, setWidth] = useState(0)
  useLayoutEffect(() => {
    const box = ref.current
    setWidth(box.clientWidth)
    const watch = new ResizeObserver(([entry]) => setWidth(Math.round(entry.contentRect.width)))
    watch.observe(box)
    return () => watch.disconnect()
  }, [ref])
  return width
}

/** One step the phone's Back undoes. */
function Step({ onBack }) {
  useBack(true, onBack)
  return null
}

/**
 * `machine` is `{ id, key, name, online }`; a null id is the console's own
 * computer. `start` is the folder to open first, or null for where this machine
 * was left. `bases` name the folders a path is written from. `hereApi` is the
 * app's own computer, when files can be saved straight to its disk, and `here`
 * says that it is the one being looked at. `left` holds where it was left, for
 * what is closed and opened again.
 */
export default function FileManager({
  api, apiFor, machine, machines = NONE, start = null, bases: given = NONE, projects = NONE, account = null, workspaceOf = () => null,
  dense = false, phone = false, request = null, onAsk = null, onNewChat = null, beat = 0, picker = null, onTerminal = null, onOld = null, onClose = null,
  hereApi = null, here = false, left = null,
}) {
  const root = useRef(null)
  const list = useRef(null)
  const searchField = useRef(null)
  const uploads = useRef(null)
  const folders = useRef(null)
  const width = useWidth(root)
  const wide = !dense && !phone && width >= BESIDE
  const withPlaces = !dense && !phone && width >= WITH_PLACES
  const client = useMemo(() => filesClient(api), [api])
  const local = useMemo(() => (hereApi && !here ? filesClient(hereApi) : null), [hereApi, here])
  const on = machine.key

  const remembered = useMemoryOf(account, on)
  const view = useStoredView(account)
  const [path, setPath] = useState(() => (request?.path ? null : left?.path) ?? start ?? (dense || request?.path ? null : filesMemory.of(account, on).last))
  const [trail, setTrail] = useState([])
  const [open, setOpen] = useState(() => (request?.path ? null : left?.open) ?? null)
  const [notice, setNotice] = useState(null)
  const [seeking, setSeeking] = useState(false)
  const [typing, setTyping] = useState(false)
  const [searching, setSearching] = useState(false)
  const [words, setWords] = useState('')
  const [inText, setInText] = useState(false)
  const [picked, setPicked] = useState(NOTHING)
  // A phone's rows are being chosen, though none is yet.
  const [selecting, setSelecting] = useState(false)
  const [menu, setMenu] = useState(null)
  const [inBin, setInBin] = useState(false)
  const [copyTo, setCopyTo] = useState(null)
  const [dropping, setDropping] = useState(null)

  const { places, error: placesError } = usePlaces(client, on, machine.online)
  const home = places?.find((place) => place.kind === 'home')?.path ?? null
  const { listing, changes, error, refresh } = useFolder(client, on, path, beat)
  const bases = useMemo(() => [...given, ...projects, ...(home ? [{ name: 'Home', path: home }] : [])], [given, projects, home])
  const held = useStore(clipboard, clipboard.get)
  useStore(drafts, () => drafts.version)

  // Only a folder that did open is worth going back to.
  const shownPath = listing?.path ?? null
  useEffect(() => { if (shownPath && !error && !dense) filesMemory.visit(account, on, shownPath) }, [account, on, shownPath, error, dense])
  // The folder this machine was left at can be gone: then it starts at home.
  const first = useRef(path === start ? null : path)
  useEffect(() => { if (left && shownPath && !error) Object.assign(left, { path: shownPath, open }) }, [left, shownPath, error, open])
  useEffect(() => {
    if (error?.code !== 'missing') return
    filesMemory.lose(account, on, path)
    const back = start ?? home
    if (first.current === path && back && path !== back) { first.current = null; setOpen(null); setPath(back) }
  }, [error, path, start, home, account, on])

  // ---- the keyboard's place
  // The list has it at once, and again after each step that was taken with the
  // mouse; never out of a field, or from another part of the window.
  const wants = useRef(phone ? null : { path: null, from: typeof document === 'undefined' ? null : document.activeElement })
  const give = useRef(null)
  give.current = () => {
    const want = wants.current
    if (!want || !list.current || !listing || (want.path && !samePath(want.path, path))) return
    wants.current = null
    const at = document.activeElement
    const free = !at || at === document.body || at.contains(root.current) || root.current.contains(at) || at === want.from
    if (free && !at?.matches(WRITES)) list.current.focus()
  }
  useEffect(() => give.current())
  const toList = useCallback((next = null) => {
    if (phone) return
    wants.current = { path: next, from: null }
    requestAnimationFrame(() => give.current())
  }, [phone])

  // ---- moving around
  const latest = useRef(null)
  latest.current = { path, home, picked, trail }
  const enter = useCallback((next, { from = null, keep = true } = {}) => {
    const now = latest.current
    setInBin(false)
    setTyping(false)
    setWords('')
    setSearching(false)
    setSelecting(false)
    setNotice(null)
    setOpen(null)
    toList(next)
    if (now.path && samePath(now.path, next)) return
    if (keep && now.path) setTrail((was) => [...was, { path: now.path, at: now.picked.at }].slice(-50))
    setPath(next)
    setPicked(from ? { names: [], at: from, from } : NOTHING)
    if (list.current) list.current.top = 0
  }, [toList])
  const back = useCallback(() => {
    const last = latest.current.trail.at(-1)
    if (!last) return
    setTrail((was) => was.slice(0, -1))
    enter(last.path, { from: last.at, keep: false })
  }, [enter])
  const up = () => {
    const parent = path && parentOf(path)
    if (parent) enter(parent, { from: nameOf(path) })
  }
  const show = useCallback((folder, row, line = null, address = null) => setOpen({ folder, row, line, address, seq: Date.now() }), [])
  const seek = useRef(null)
  /** Opens whatever `target` is: a folder, or a file in its folder. */
  const reach = useCallback(async (target, { line = null, stay = false, address = null } = {}) => {
    seek.current?.abort()
    const stop = new AbortController()
    seek.current = stop
    setNotice(null)
    setSeeking(true)
    try {
      const about = await client.about(target, { signal: stop.signal })
      if (stop.signal.aborted) return
      if (about.folder) enter(about.path)
      else {
        const folder = parentOf(about.path)
        if (!stay) enter(folder, { from: about.name })
        show(stay ? parentOf(target) : folder, about, line, address)
      }
    } catch (err) {
      if (stop.signal.aborted) return
      setNotice({ text: err?.code === 'missing' ? `${nameOf(target)} is not there.` : fileProblem(err, machine.name), away: isAway(err) })
      if (!latest.current.path) setPath(latest.current.home)
    } finally {
      if (seek.current === stop) setSeeking(false)
    }
  }, [client, enter, show, machine.name])
  // A file named elsewhere, asked for again each time `seq` moves.
  const asked = useRef(null)
  useEffect(() => () => { seek.current?.abort(); asked.current = null }, [])
  const base = start
  useEffect(() => {
    if (!request?.path || asked.current === request.seq) return
    const target = typedPath(request.path, base ?? home ?? '/', home)
    if (!target) return
    asked.current = request.seq
    void reach(target, { line: request.line ?? null })
  }, [request, base, home, reach])

  useEffect(() => {
    if (!path && places && !seeking && !(request?.path && asked.current !== request.seq)) setPath((home ?? places[0]?.path) || null)
  }, [path, places, home, seeking, request])

  // ---- what is shown
  const found = useFound(client, path, words, inText)
  const filter = inText ? '' : words
  const { act, naming, question, works, gone, said: done, unsaid } = useFileActions({
    client, machine, path, refresh, local, phone,
    onSelect: (names, focus = false) => {
      setPicked(names.length ? { names: names.length > 1 && !phone ? names : [], at: names[0], from: names[0] } : NOTHING)
      setSelecting(false)
      if (focus) toList()
    },
    onOpened: (name) => show(path, { name, folder: false, size: 0, modified_ms: Date.now() }),
    onRenamed: (from, to) => setOpen((now) => (now && samePath(now.folder, path) && now.row.name === from ? { ...now, row: { ...now.row, name: to } } : now)),
  })
  const marks = changes?.changes
  const rows = useMemo(() => {
    if (!listing || (inText && words.trim())) return []
    return sortRows(visibleRows(listing.entries, { hidden: view.hidden, filter, changes: marks ?? {} }), view).filter((row) => !gone.has(row.name))
  }, [listing, inText, words, view, filter, marks, gone])
  const order = useMemo(() => rows.map((row) => row.name), [rows])
  const selection = settle(picked, order)
  const chosen = useMemo(() => { const names = new Set(selection.names); return rows.filter((row) => names.has(row.name)) }, [rows, selection.names])
  const tiles = view.look === 'pictures' || (view.look === 'auto' && Boolean(listing) && mostlyPictures(listing.entries))
  const allMarks = useMemo(() => (changes?.all && listing ? Object.fromEntries(listing.entries.map(({ name }) => [name, changes.all])) : marks), [changes, marks, listing])
  const removed = useMemo(() => (listing && !words && marks ? deletedNames(listing.entries, marks) : []), [listing, words, marks])
  const cutNames = useMemo(() => (held?.cut && held.machine === on && path && samePath(held.folder, path) ? new Set(held.rows.map((row) => row.name)) : null), [held, on, path])
  const load = useMemo(() => ({ key: `${on}\n${path}`, read: (row, signal) => readWhole(client, { path: joinPath(path, row.name), size: row.size, modified_ms: row.modified_ms }, { signal }) }), [client, on, path])
  const inFolder = open && path && samePath(open.folder, path)
  const openRow = open && ((inFolder && listing?.entries.find((entry) => entry.name === open.row.name)) || open.row)
  const lost = Boolean(inFolder && listing && !listing.more && !gone.has(open.row.name) && !listing.entries.some((entry) => entry.name === open.row.name) && open.seq < (listing.readAt ?? 0))
  // A picture out of a grid opens large, in place of the grid.
  const beside = wide && !(tiles && open && kindOf(open.row.name) === 'picture')
  const showsFile = Boolean(open) && !inBin
  const showsList = !showsFile || beside
  const groups = usePlaceGroups({ places, projects, remembered, home })

  const closeFile = () => { setOpen(null); toList() }
  // A picture leads to the others of its folder.
  const pictures = useMemo(() => rows.filter((row) => !row.folder && kindOf(row.name) === 'picture' && !readsAsText(row.name)), [rows])
  const nth = inFolder ? pictures.findIndex((row) => row.name === open.row.name) : -1
  const look = (next) => { show(path, next); setPicked({ names: [], at: next.name, from: next.name }) }
  const among = nth >= 0 && pictures.length > 1 ? { at: nth, count: pictures.length, step: (by) => { if (pictures[nth + by]) look(pictures[nth + by]) } } : null
  const remove = (these) => {
    if (inFolder && these.some((row) => row.name === open.row.name)) {
      const next = these.length === 1 && (pictures[nth + 1] ?? pictures[nth - 1])
      if (nth >= 0 && next) look(next)
      else closeFile()
    }
    void act.remove(these)
  }
  const endPicking = () => { setPicked(NOTHING); setSelecting(false) }
  const openRowOf = (row) => (row.folder ? enter(joinPath(path, row.name)) : show(path, row))
  const setView = (patch) => filesMemory.setView(account, patch)
  const startSearch = () => { setInBin(false); if (!beside) setOpen(null); setSearching(true); requestAnimationFrame(() => searchField.current?.focus()) }
  const endSearch = () => { setWords(''); setSearching(false); list.current?.focus() }

  // ---- words for a chat
  const trouble = (err) => { setNotice({ text: fileProblem(err, machine.name), away: isAway(err) }); if (isAway(err)) void refresh() }
  const said = async (work) => {
    try { await work() } catch (err) { trouble(err) }
  }
  // That a machine did not answer is over once it did.
  const readAt = error ? null : listing?.readAt ?? null
  useEffect(() => { setNotice((now) => (now?.away ? null : now)) }, [readAt])
  const askAbout = onAsk && ((these) => said(() => onAsk(aboutFiles(path, these, workspaceOf(path)), { folder: path, home })))
  const askLines = onAsk && ((lines) => said(() => onAsk(aboutLines(lines, workspaceOf(open.folder)), { folder: open.folder, home })))
  const chatIn = (folder) => said(() => onNewChat(folder, home))

  // ---- dropping
  useEffect(() => {
    const end = () => { dragged.set(null); setDropping(null) }
    window.addEventListener('dragend', end)
    window.addEventListener('drop', end)
    return () => { window.removeEventListener('dragend', end); window.removeEventListener('drop', end) }
  }, [])
  const takes = (event, folder) => {
    if (event.dataTransfer.types.includes(DRAG_TYPE)) {
      const drag = dragged.get()
      if (!drag) return null
      if (drag.machine !== on) return 'copy'
      if (drag.rows.some((row) => row.folder && isInside(joinPath(drag.folder, row.name), folder))) return null
      const copies = MAC ? event.altKey : event.ctrlKey
      return samePath(drag.folder, folder) ? (copies ? 'copy' : null) : copies ? 'copy' : 'move'
    }
    return event.dataTransfer.types.includes('Files') ? 'copy' : null
  }
  const dropOn = (folder) => (phone || !folder ? {} : {
    onDragOver: (event) => {
      const effect = takes(event, folder)
      if (!effect) { if (dropping) setDropping(null); event.stopPropagation(); return }
      event.preventDefault()
      event.stopPropagation()
      event.dataTransfer.dropEffect = effect
      if (dropping !== folder) setDropping(folder)
    },
    onDragLeave: (event) => { if (!event.currentTarget.contains(event.relatedTarget)) setDropping((now) => (now === folder ? null : now)) },
    onDrop: async (event) => {
      const effect = takes(event, folder)
      setDropping(null)
      if (!effect) return
      event.preventDefault()
      event.stopPropagation()
      const drag = event.dataTransfer.types.includes(DRAG_TYPE) ? dragged.get() : null
      dragged.set(null)
      if (drag) await act.put({ ...drag, cut: effect === 'move' }, folder)
      else await act.upload(await droppedEntries(event.dataTransfer), folder)
    },
  })
  const dragRows = (event, row, names) => {
    const these = names.has(row.name) ? rows.filter((each) => names.has(each.name)) : [row]
    dragged.set({ client, machine: on, machineName: machine.name, folder: path, rows: these })
    event.dataTransfer.effectAllowed = 'copyMove'
    event.dataTransfer.setData(DRAG_TYPE, on)
    event.dataTransfer.setData('text/plain', these.map((each) => joinPath(path, each.name)).join('\n'))
  }
  const takeFiles = (input) => {
    const files = [...input.files]
    input.value = ''
    void act.upload(files.map((file) => ({ names: file.webkitRelativePath ? file.webkitRelativePath.split('/') : [file.name], file })))
  }

  // ---- menus
  const icon = (Icon) => <Icon size={16} />
  const others = machines.filter((each) => each.key !== on)
  const favourite = (at) => remembered.favourites.some((each) => samePath(each, at))
  const favour = (at) => ({ label: favourite(at) ? 'Remove from favourites' : 'Add to favourites', icon: <Star size={16} weight={favourite(at) ? 'fill' : 'regular'} />, onSelect: () => filesMemory.favour(account, on, at, !favourite(at)) })
  const copyPaths = (paths) => navigator.clipboard.writeText(paths.join('\n')).then(
    () => toastStore.push({ title: paths.length === 1 ? 'Path copied' : 'Paths copied', duration: 2500 }),
    () => setNotice({ text: 'The path could not be copied.' }),
  )
  const terminalIn = (folder) => ({ label: 'Open in terminal', icon: icon(TerminalWindow), onSelect: () => { if (!onTerminal?.(folder)) openTerminal({ machine: machine.id, folder }) } })
  const actionsFor = (row, folder = path) => {
    const mine = samePath(folder, path)
    const these = mine && chosen.some((each) => each.name === row.name) ? chosen : [row]
    const one = these.length === 1
    const at = joinPath(folder, row.name)
    return [
      ...(one && !(open && open.row.name === row.name && samePath(open.folder, folder)) ? [{ label: 'Open', icon: icon(FolderOpen), hint: 'Enter', onSelect: () => (mine ? openRowOf(row) : show(folder, row)) }] : []),
      ...(askAbout && mine ? [{ label: one ? 'Ask about this' : 'Ask about these', icon: icon(ChatCircleDots), onSelect: () => askAbout(these) }] : []),
      ...(one && row.folder && onNewChat ? [{ label: 'New chat here', icon: icon(NotePencil), onSelect: () => chatIn(at) }] : []),
      ...(one && row.folder ? [terminalIn(at)] : []),
      ...(one && row.folder ? [favour(at)] : []),
      { divider: true },
      ...(mine ? [
        ...(one ? [{ label: 'Rename', icon: icon(PencilSimple), hint: 'F2', onSelect: () => { if (!beside) setOpen(null); act.rename(row) } }] : []),
        { label: 'Cut', icon: icon(Scissors), hint: key('Ctrl+X'), onSelect: () => act.take(these, true) },
        { label: 'Copy', icon: icon(Copy), hint: key('Ctrl+C'), onSelect: () => act.take(these, false) },
        { label: 'Duplicate', icon: icon(CopySimple), onSelect: () => act.put({ client, machine: on, folder: path, rows: these, cut: false }) },
        ...(one && row.folder && held ? [{ label: `Paste into ${row.name}`, icon: icon(ClipboardText), onSelect: () => act.put(held, at) }] : []),
        ...(others.length ? [{
          label: 'Copy to another machine', icon: icon(UploadSimple),
          submenu: others.map((each) => ({ to: each.key, label: each.online ? each.name : `${each.name} (offline)`, disabled: !each.online, onSelect: () => setCopyTo({ to: each, rows: these, api: folderPicker(filesClient(apiFor(each.id))) }) })),
        }] : []),
      ] : []),
      ...(here && canShow
        ? one ? [{ label: showWord, icon: icon(FolderOpen), onSelect: () => showHere(at).catch((err) => setNotice({ text: fileProblem(err) })) }] : []
        : mine ? [{ label: 'Download', icon: icon(DownloadSimple), onSelect: () => act.download(these) }] : []),
      { label: one ? 'Copy path' : 'Copy paths', icon: icon(ClipboardText), onSelect: () => copyPaths(these.map((each) => joinPath(folder, each.name))) },
      ...(mine ? [{ divider: true }, { label: 'Delete', icon: icon(Trash), hint: 'Del', danger: true, onSelect: () => remove(these) }] : []),
    ]
  }
  const makeItems = () => [
    { label: 'New file', icon: icon(FilePlus), onSelect: () => { if (!beside) setOpen(null); act.newOne(false) } },
    { label: 'New folder', icon: icon(FolderPlus), hint: key('Ctrl+Shift+N'), onSelect: () => { if (!beside) setOpen(null); act.newOne(true) } },
    { divider: true },
    { label: 'Upload files', icon: icon(UploadSimple), onSelect: () => uploads.current.click() },
    ...(phone ? [] : [{ label: 'Upload a folder', icon: icon(UploadSimple), onSelect: () => folders.current.click() }]),
    ...(held ? [{ divider: true }, { label: `Paste ${choiceWord(held.rows)}`, icon: icon(ClipboardText), hint: key('Ctrl+V'), onSelect: () => act.put(held) }] : []),
  ]
  const placeItems = () => [
    ...groups.flatMap((group) => [{ header: group.name }, ...group.items.map((item) => ({ label: item.name, icon: item.icon, hint: group.name === 'Places' ? undefined : item.hint, onSelect: () => enter(item.path) }))]),
    { divider: true },
    { label: BIN.name, icon: BIN.icon, onSelect: () => { setOpen(null); setInBin(true) } },
  ]
  const moreItems = () => [
    ...(path ? [favour(path)] : []),
    ...(askAbout && path ? [{ label: 'Ask about this folder', icon: icon(ChatCircleDots), onSelect: () => askAbout([]) }] : []),
    ...(onNewChat && path ? [{ label: 'New chat here', icon: icon(NotePencil), onSelect: () => chatIn(path) }] : []),
    ...(path ? [terminalIn(path)] : []),
    { label: 'Copy path', icon: icon(ClipboardText), onSelect: () => copyPaths([path]) },
    { label: 'Refresh', icon: icon(ArrowClockwise), hint: 'F5', onSelect: refresh },
    ...(phone && rows.length ? [{ label: 'Select', icon: icon(CheckSquare), onSelect: () => setSelecting(true) }, { label: 'Select all', icon: icon(CheckSquare), onSelect: () => setPicked(all(order, NOTHING)) }] : []),
    { header: 'Order' },
    ...SORTS.map(({ id, name }) => ({ label: view.by === id && view.down ? `${name}, reversed` : name, checked: view.by === id, onSelect: () => setView(view.by === id ? { down: !view.down } : { by: id, down: false }) })),
    { header: 'Show' },
    { label: 'Hidden files', checked: view.hidden, many: true, onSelect: () => setView({ hidden: !view.hidden }) },
    { label: tiles ? 'As a list' : 'As pictures', icon: icon(tiles ? ListBullets : SquaresFour), onSelect: () => setView({ look: tiles ? 'list' : 'pictures' }) },
  ]
  // Where a copy cannot go is said in the menu that offers it.
  const old = useStore(oldMachines, oldMachines.get)
  const copies = menu?.items.some((item) => item.submenu)
  useEffect(() => { if (copies) lookForOld(machines.filter((each) => each.key !== on), (id) => filesClient(apiFor(id))) }, [copies, machines, on, apiFor])
  const menuItems = menu?.items.map(({ hint, submenu, ...item }) => ({
    ...item,
    ...(phone ? {} : { hint }),
    ...(submenu ? { submenu: submenu.map(({ to, ...each }) => (old.has(to) ? { ...each, label: `${each.label} (needs a newer RMA)`, disabled: true } : each)) } : {}),
  }))
  const openMenu = (make) => (event) => { const anchor = event.currentTarget; setMenu((now) => (now?.anchor === anchor ? null : { anchor, items: make() })) }

  // ---- the keyboard
  const onListKey = (event) => {
    const { key: pressed, altKey, shiftKey } = event
    const mod = event.ctrlKey || event.metaKey
    const these = chosen.length ? chosen : rows.filter((row) => row.name === selection.at)
    const letter = pressed.toLowerCase()
    if (pressed === 'F2' && these.length === 1) act.rename(these[0])
    else if (pressed === 'Delete' || (MAC && mod && pressed === 'Backspace')) { if (these.length) remove(these) } else if (pressed === 'Backspace' && !mod) up()
    else if (mod && shiftKey && letter === 'n') act.newOne(true)
    else if (mod && (letter === 'c' || letter === 'x') && these.length) act.take(these, letter === 'x')
    else if (mod && letter === 'v' && held) void act.put(held)
    else if (altKey && pressed === 'ArrowUp') up()
    else return false
    return true
  }
  // Past the last row are the lines a search found below, and above the first is the search.
  const onEdge = (way) => {
    const next = way > 0 ? root.current.querySelector('.fm-hit') : searching || words ? searchField.current : null
    next?.focus()
    return Boolean(next)
  }
  // A menu or a question of this page is drawn elsewhere, and has its own keys.
  const isHere = (event) => root.current?.contains(event.target)
  const onKeyDown = (event) => {
    if (event.defaultPrevented || phone || !isHere(event)) return
    const mod = event.ctrlKey || event.metaKey
    const writes = event.target.closest?.('input, textarea, [contenteditable="true"]')
    const letter = event.key.toLowerCase()
    if (mod && letter === 'f' && !event.shiftKey) startSearch()
    else if (event.key === '/' && !writes && !mod) startSearch()
    else if (mod && letter === 'l' && !dense) setTyping(true)
    else if (event.altKey && event.key === 'ArrowLeft' && !writes && trail.length) back()
    else if (event.key === 'F5') void refresh()
    else if (event.key === 'Escape' && !writes && showsFile && !beside) closeFile()
    else if (event.key === 'Escape' && !writes && showsFile && event.target.closest('.fm-file')) toList()
    else if (event.key === 'Escape' && !writes && inBin) { setInBin(false); toList() } else if (event.key === 'Delete' && !writes && inFolder && !readsAsText(open.row.name) && event.target.closest('.fm-file')) remove([openRow])
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  const onPaste = (event) => {
    if (!isHere(event) || event.target.closest?.('input, textarea, [contenteditable="true"]') || !event.clipboardData.files.length) return
    event.preventDefault()
    void act.upload([...event.clipboardData.files].map((file) => ({ names: [file.name], file })))
  }

  // ---- drawn
  const header = usePhoneHeader()
  const isOld = tooOld(placesError) || tooOld(error)
  const tellOld = useRef(onOld)
  tellOld.current = onOld
  useEffect(() => { if (isOld) tellOld.current?.() }, [isOld, request])
  const offline = !machine.online || (error && isAway(error)) || (!listing && placesError && isAway(placesError))
  const title = inBin ? BIN.name : path ? (bases.find((each) => samePath(each.path, path))?.name ?? nameOf(path)) : 'Files'
  const buttonSize = phone ? 20 : 16
  const ready = Boolean(path) && !isOld
  const search = (
    <div className="fm-search">
      <MagnifyingGlass size={14} aria-hidden="true" />
      <input ref={searchField} type="search" value={words} aria-label="Search files" spellCheck={false} autoCapitalize="none" autoComplete="off" enterKeyHint="search"
        placeholder={inText ? 'Search in files' : phone || dense ? 'Search here and below' : 'Search'} onChange={(event) => { setInBin(false); setWords(event.target.value) }}
        onKeyDown={(event) => {
          if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); endSearch() }
          if ((event.key === 'ArrowDown' || event.key === 'Enter') && !event.nativeEvent.isComposing) {
            event.preventDefault()
            if (rows.length) { setPicked({ names: [], at: rows[0].name, from: rows[0].name }); list.current?.focus() } else root.current.querySelector('.fm-hit')?.focus()
          }
        }} />
      {(words || searching) && <button type="button" className="fm-act fm-act--quiet" aria-pressed={inText} title="Search what is written in the files" onClick={() => { setInText(!inText); searchField.current?.focus() }}>In files</button>}
      {(words || searching) && <button type="button" className="fm-btn" aria-label="End the search" onClick={endSearch}><X size={14} /></button>}
    </div>
  )
  const plus = ready && !inBin && <button type="button" className="fm-btn" aria-label="New or upload" title="New or upload" aria-haspopup="menu" onClick={openMenu(makeItems)}><Plus size={buttonSize} /></button>
  const more = ready && <button type="button" className="fm-btn" aria-label="Folder options" title="Folder options" aria-haspopup="menu" onClick={openMenu(moreItems)}><DotsThree size={buttonSize} weight="bold" /></button>
  const goTo = !withPlaces && ready && (
    <button type="button" className="fm-btn fm-goto" aria-label="Go to a place" title="Go to a place" aria-haspopup="menu" onClick={openMenu(placeItems)}><FolderOpen size={buttonSize} /><CaretDown size={10} /></button>
  )
  const crumbs = inBin ? !phone && <h2 className="fm-bin-title">{BIN.name}</h2> : path && (
    <PathBar path={path} bases={bases} parents={phone} typing={typing} onTyping={setTyping} onGo={(to) => enter(to, { from: isInside(to, path) && !samePath(to, path) ? path.slice(to.length).split(/[\\/]/).filter(Boolean)[0] : null })}
      onTyped={(text) => { setTyping(false); const to = typedPath(text, path, home); if (to) void reach(to) }} dropOn={dropOn} dropping={dropping} />
  )

  let body
  if (isOld) {
    body = (
      <div className="fm-note">
        <p>The files of <span className="pv">{machine.name}</span> need a newer RMA there.</p>
        <button type="button" className="fm-act" onClick={() => requestApp('machine', { id: machine.id })}>Update it in Machines</button>
      </div>
    )
  } else if (inBin) {
    body = <Bin client={client} home={home} phone={phone} ask={act.ask} restore={act.restore} machineName={machine.name} onEmpty={() => act.emptyBin().catch(trouble)} />
  } else if (!listing) {
    body = offline ? <div className="fm-note" role="status"><p><span className="pv">{machine.name}</span> does not answer.</p><p className="fm-quiet">Its files open here as soon as it is back.</p></div>
      : error ? (
        <div className="fm-note" role="alert">
          <p>{error.code === 'missing' ? 'This folder is not there any more.' : fileProblem(error, machine.name)}</p>
          {parentOf(path) && <button type="button" className="fm-act" onClick={up}>Go up a folder</button>}
        </div>
      ) : <Loading />
  } else {
    const empty = !rows.length && naming?.kind !== 'new'
    const hiddenOnes = listing.entries.length - visibleRows(listing.entries, { hidden: false }).length
    body = (
      <FileList handle={list} rows={rows} changes={allMarks} unsaved={(name) => Boolean(drafts.read(on, joinPath(path, name)))} cutNames={cutNames} tiles={tiles && !phoneWords(words)} phone={phone}
        selection={selection} onSelection={setPicked} naming={naming} onNamed={act.named} onNameCancel={() => { act.stopNaming(); list.current?.focus() }} folder={path}
        opened={inFolder ? open.row.name : null} onOpen={openRowOf} onMenu={(at, row) => setMenu({ ...at, items: row ? actionsFor(row) : [...makeItems(), { divider: true }, ...moreItems()] })} onKey={onListKey} onEdge={onEdge} selecting={selecting}
        load={load} dragRows={dragRows} dropOn={dropOn} dropping={dropping} label={`Files in ${title}`}
        foot={<>
          {empty && !words && <p className="fm-foot-note">{listing.entries.length ? `Nothing but ${hiddenOnes === 1 ? 'a hidden file' : `${hiddenOnes} hidden files`}.` : phone ? 'This folder is empty.' : 'This folder is empty. Drop files here to upload them.'}
            {listing.entries.length > 0 && <button type="button" className="fm-act fm-act--quiet" onClick={() => setView({ hidden: true })}>Show</button>}</p>}
          {removed.length > 0 && <p className="fm-foot-note">Deleted since the last commit: <span className="pv">{removed.slice(0, 8).join(', ')}</span>{removed.length > 8 ? ` and ${removed.length - 8} more` : ''}</p>}
          {listing.more && !words && <p className="fm-foot-note">This folder holds more than can be listed. Search to find the others.</p>}
          {found && <Found found={found} text={inText} here={rows.length > 0} phone={phone} opened={open?.address} machineName={machine.name} onLeave={() => (rows.length ? list.current?.focus() : searchField.current?.focus())} onOpen={(match, address) => {
            const target = joinPath(path, ...match.path.split('/'))
            if (match.folder) enter(target)
            else void reach(target, { line: match.line ?? null, stay: true, address })
          }} />}
        </>} />
    )
  }

  const count = selection.names.length
  const bytes = chosen.reduce((sum, row) => sum + (row.folder ? 0 : row.size), 0)
  const changed = marks ? Object.keys(marks).length : 0
  const act1 = (label, Icon, run, danger = false) => (
    <button type="button" className={phone ? 'fm-thumb' : 'fm-act fm-act--quiet'} data-danger={danger || undefined} disabled={!count} onClick={run}>{phone && <Icon size={20} aria-hidden="true" />}{label}</button>
  )
  const foot = ready && !inBin && listing && showsList && (count || selecting ? (
    <div className="fm-foot fm-foot--picked" role="toolbar" aria-label="What is selected">
      <span className="fm-foot-says" role="status">{count ? `${count} selected${bytes ? `, ${sizeWord(bytes)}` : ''}` : 'Tap what to select'}</span>
      <span className="fm-foot-acts">
        {askAbout && act1('Ask', ChatCircleDots, () => { askAbout(chosen); endPicking() })}
        {act1('Copy', Copy, () => { act.take(chosen, false); endPicking() })}
        {act1(phone ? 'Move' : 'Cut', Scissors, () => { act.take(chosen, true); endPicking() })}
        {!(here && canShow) && act1('Download', DownloadSimple, () => { void act.download(chosen); endPicking() })}
        {act1('Delete', Trash, () => remove(chosen), true)}
        {phone && act1('More', DotsThree, (event) => setMenu({ anchor: event.currentTarget, items: actionsFor(chosen[0]) }))}
      </span>
      <button type="button" className="fm-btn" aria-label="Select nothing" title="Select nothing" onClick={endPicking}><X size={buttonSize - 2} /></button>
    </div>
  ) : held && !held.used ? (
    <div className="fm-foot fm-foot--picked">
      <span className="fm-foot-says"><span className="pv">{choiceWord(held.rows)}</span>{held.machine === on ? '' : <> from <span className="pv">{held.machineName}</span></>}</span>
      <span className="fm-foot-acts">
        <button type="button" className="fm-act fm-act--main" disabled={held.cut && held.machine === on && samePath(held.folder, path)} onClick={() => act.put(held)}>{held.cut ? 'Move here' : 'Copy here'}</button>
        <button type="button" className="fm-act fm-act--quiet" onClick={() => clipboard.set(null)}>Cancel</button>
      </span>
    </div>
  ) : !phone && (
    <div className="fm-foot">
      <span className="fm-foot-says" hidden={Boolean(words)}>{listing?.more ? `The first ${itemsWord(rows.length)}` : itemsWord(rows.length)}{changes?.branch && <>, {changed ? `${changed} changed on` : 'on branch'} <span className="pv">{changes.branch}</span></>}</span>
      {offline && <span className="fm-foot-says" role="status">Reconnecting</span>}
    </div>
  ))

  // Which machine this is, where it is not the one in front of you.
  const named = !here && <span className="fm-on pv">{machine.name}</span>
  const close = onClose && <button type="button" className="fm-btn" aria-label="Close files" title="Close files" onClick={onClose}><X size={phone ? 20 : 14} /></button>
  const bar = phone ? (showsFile ? null : (
    <>
      {header ? <>
        {(inBin || searching) && <PhoneBack onBack={inBin ? () => setInBin(false) : endSearch} />}
        {createPortal(<h1 className="ph-name fm-ph-name pv">{title}</h1>, header.title)}
        {ready && !inBin && <PhoneAction icon={MagnifyingGlass} label="Search files" onClick={startSearch} />}
        {ready && !inBin && <PhoneAction icon={Plus} label="New or upload" onClick={openMenu(makeItems)} />}
        {ready && <PhoneAction icon={DotsThree} label="Folder options" onClick={openMenu(moreItems)} />}
      </> : (
        <header className="fm-head fm-head--phone">
          <h1 className="pv">{title}</h1>
          {ready && !inBin && <button type="button" className="fm-btn" aria-label="Search files" onClick={startSearch}><MagnifyingGlass size={20} /></button>}
          {plus}{more}{close}
        </header>
      )}
      <div className="fm-where">{searching ? search : <>{picker ?? named}{goTo}{crumbs}</>}</div>
    </>
  )) : dense ? !showsFile && (
    <header className="fm-head">
      <div className="fm-where">{searching ? search : <>{goTo}{crumbs}{named && <span className="fm-on">on {named}</span>}</>}</div>
      {ready && !inBin && !searching && <button type="button" className="fm-btn" aria-label="Search files" title={`Search files (${key('Ctrl+F')})`} onClick={startSearch}><MagnifyingGlass size={16} /></button>}
      {plus}{more}{close}
    </header>
  ) : (
    <header className="fm-head">
      {picker}
      {ready && parentOf(path ?? '') && !inBin && <button type="button" className="fm-btn" aria-label="Up a folder" title={`Up a folder (${key('Alt+Up')})`} onClick={up}><ArrowUp size={16} /></button>}
      {goTo}
      <div className="fm-where">{crumbs}</div>
      {ready && !inBin && search}
      {plus}{more}
    </header>
  )

  return (
    <div className={`fm${dense ? ' fm--dense' : ''}${phone ? ' fm--phone' : ''}`} ref={root} onKeyDown={onKeyDown} onPaste={onPaste} data-beside={(beside && showsFile) || undefined} data-busy={seeking || undefined}>
      {phone && trail.map((entry, i) => <Step key={`${i}\n${entry.path}`} onBack={back} />)}
      {phone && showsFile && <Step key="file" onBack={() => setOpen(null)} />}
      {phone && inBin && <Step key="bin" onBack={() => setInBin(false)} />}
      {phone && searching && <Step key="search" onBack={endSearch} />}
      {phone && (count > 0 || selecting) && <Step key="picked" onBack={endPicking} />}
      {bar}
      {notice && <p className="fm-bar fm-bar--quiet" data-bad="" role="alert"><span>{notice.text}</span><button type="button" className="fm-btn" aria-label="Dismiss" onClick={() => setNotice(null)}><X size={14} /></button></p>}
      <div className="fm-body">
        {withPlaces && !isOld && <Places groups={groups} path={path} inBin={inBin} onGo={(to) => enter(to)} onBin={() => { setOpen(null); setInBin(true) }} dropOn={dropOn} dropping={dropping} />}
        {showsList && <div className="fm-main">{body}{foot}</div>}
        {showsFile && (
          <OpenFile key={`${open.folder}\n${open.row.name}\n${open.line ?? ''}\n${open.line ? open.seq : ''}`} client={client} machine={on} machineName={machine.name} folder={open.folder} row={openRow} line={open.line} phone={phone} compact={dense} beside={beside} gone={lost}
            onClose={closeFile} onLeave={onClose} onSaved={() => void refresh()} onAsk={askLines} onMenu={(at, row) => setMenu({ ...at, items: actionsFor(row, open.folder) })}
            onDownload={here && canShow ? null : () => act.download([openRow])} among={among} />
        )}
      </div>
      {phone && <Said said={done} onDone={unsaid} />}
      <Transfers works={works} />
      <input ref={uploads} type="file" multiple hidden onChange={(event) => takeFiles(event.target)} />
      <input ref={folders} type="file" webkitdirectory="" hidden onChange={(event) => takeFiles(event.target)} />
      {menu && <ContextMenu {...menu} items={menuItems} label="File actions" onClose={() => setMenu(null)} />}
      {question && <Question question={question} />}
      {copyTo && <FolderPickerModal api={copyTo.api} where={copyTo.to.name} start={null} title={`Copy ${choiceWord(copyTo.rows)} to ${copyTo.to.name}`} choice="Copy here" hint={false} problem={(err) => fileProblem(err, copyTo.to.name)} onClose={() => setCopyTo(null)} onChoose={(folder) => {
        const { to, rows: these } = copyTo
        setCopyTo(null)
        void act.copyTo(these, { id: to.id, key: to.key, name: to.name, client: filesClient(apiFor(to.id)) }, folder)
      }} />}
    </div>
  )
}

const phoneWords = (words) => Boolean(words.trim())

function useMemoryOf(account, machine) {
  const raw = useStore(filesMemory, filesMemory.raw)
  return useMemo(() => filesMemory.of(account, machine), [account, machine, raw])
}

function useStoredView(account) {
  const raw = useStore(filesMemory, filesMemory.raw)
  return useMemo(() => filesMemory.view(account), [account, raw])
}

