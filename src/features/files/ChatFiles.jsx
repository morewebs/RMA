// The files of a chat, already in its folder: beside the messages where both
// have room, else over them.

import { Suspense, lazy, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { composerDrafts } from '../../composer-drafts.js'
import { insertToComposer, inserterKey } from '../../composer-insert.js'
import { machinePickerItems } from '../../cloud.js'
import { deliverAnnotationsToChat } from '../../diff-annotations.js'
import { useDialog } from '../../dialog-focus.js'
import { useDockFocus } from '../../dock-focus.js'
import { OwnHeader } from '../../phone/PhoneHeader.jsx'
import { hasTauri } from '../../pick-folder.js'
import { isMobile } from '../../platform.js'
import { useConsole } from '../../state/console.jsx'
import { useBack } from '../../use-back.js'
import { useLinger } from '../../use-linger.js'
import { roomAfter } from './ask-words.js'
import { leftAt } from './memory.js'
import { onChatFiles } from './open-files.js'
import { nameOf } from './paths.js'
import { openTerminalOf } from '../terminal/open-terminal.js'
import './chat-files.css'

const FileManager = lazy(() => import('./FileManager.jsx'))

/** Counts the changes a chat's App has reported, so the list is read again after each. */
function editsIn(timeline) {
  let n = 0
  for (const item of timeline ?? []) if (item.kind === 'tool' && item.result != null) n += 1
  return n
}

export default function ChatFiles({ chat, open, onOpen, dock = false, phone = false, web = false }) {
  const panelRef = useRef(null)
  const { apiFor, cloud, devices, thisDevice, machineId } = useConsole()
  const target = chat.executor && chat.executor !== thisDevice ? chat.executor : null
  const api = useMemo(() => apiFor(target), [apiFor, target])
  const here = !web && !isMobile && !target
  const hereApi = useMemo(() => (hasTauri && !isMobile ? apiFor(null) : null), [apiFor])
  const id = target ?? machineId ?? thisDevice ?? null
  const device = (devices ?? []).find((each) => each.id === id)
  const machine = { id: here ? null : id, key: id ?? 'here', name: here ? 'this computer' : device?.name ?? 'its machine', online: here || (device ? Boolean(device.online) : true) }
  const machines = useMemo(
    () => machinePickerItems(devices, thisDevice, { phone: web || isMobile }).map((each) => ({ ...each, key: each.id ?? thisDevice ?? 'here' })),
    [devices, thisDevice, web],
  )
  const machineKey = machine.key
  const tooOld = useRef(null)
  const [request, setRequest] = useState(null)
  const seq = useRef(0)
  useEffect(() => onChatFiles((chatId, path, line, instead) => {
    if (chatId !== chat.id || !chat.workspace || (instead && tooOld.current === machineKey)) return false
    if (path) setRequest({ seq: ++seq.current, path, line, instead })
    onOpen(true)
    return true
  }), [chat.id, chat.workspace, machineKey, onOpen])
  // What was asked for once is not asked again when the files are.
  useEffect(() => { if (!open) setRequest(null) }, [open])
  // Asked for one file there, the message shows it by itself.
  const old = () => {
    tooOld.current = machineKey
    if (!request?.instead) return
    setRequest(null)
    close()
    request.instead()
  }

  const close = () => onOpen(false)
  useBack(open, close)
  useDialog(panelRef, close, { open: open && !dock })
  const docked = open && dock
  const leaving = useLinger(docked)
  useDockFocus(panelRef, docked)
  const shown = open || leaving
  const beat = useMemo(() => (shown ? editsIn(chat.timeline) : 0), [shown, chat.timeline])
  // Written files come in bursts, so the list is read once they pause.
  const calm = useCalm(beat)
  const bases = useMemo(() => (chat.workspace ? [{ name: nameOf(chat.workspace), path: chat.workspace }] : []), [chat.workspace])

  if (!chat.workspace || (!shown && !dock)) return null
  if (!shown) return <aside className="fm-dock" inert />

  const label = `Files of ${chat.title ?? 'this chat'}`
  const ask = (text) => {
    deliverAnnotationsToChat(chat.id, text, { inserterKey, insertToComposer, drafts: composerDrafts, after: roomAfter(text) })
    if (!dock) close()
  }
  const files = (
    <Suspense fallback={null}>
      <FileManager key={`${machine.key}\n${chat.workspace}`} dense phone={phone} api={api} apiFor={apiFor} machine={machine} machines={machines} start={chat.workspace} bases={bases} workspaceOf={() => chat.workspace}
        account={cloud?.account?.id ?? null} request={request} beat={calm} here={here} hereApi={hereApi} left={leftAt(`${machine.key}\n${chat.id}\n${chat.workspace}`)} onAsk={ask} onTerminal={(folder) => openTerminalOf(chat.id, folder)} onOld={old} onClose={close} />
    </Suspense>
  )
  if (dock) {
    return (
      <aside ref={panelRef} className={`fm-dock${docked ? ' is-open' : ''}`} aria-label={label} tabIndex={-1} inert={!open}
        onKeyDown={(event) => {
          if (event.key !== 'Escape' || event.defaultPrevented) return
          event.preventDefault()
          event.stopPropagation()
          close()
        }}>
        <div className="fm-dock-body">{files}</div>
      </aside>
    )
  }
  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) close() }}>
      <div ref={panelRef} className="dv-modal fm-over" data-phone-screen={phone ? '' : undefined} role="dialog" aria-modal="true" aria-label={label} tabIndex={-1}>
        <OwnHeader>{files}</OwnHeader>
      </div>
    </div>,
    document.body,
  )
}

function useCalm(value, ms = 600) {
  const [calm, setCalm] = useState(value)
  useEffect(() => {
    const timer = setTimeout(() => setCalm(value), ms)
    return () => clearTimeout(timer)
  }, [value, ms])
  return calm
}
