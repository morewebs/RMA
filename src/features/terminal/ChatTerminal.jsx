// The terminals of a chat, already in its folder: beside the messages where
// both have room, else over them.

import { Suspense, lazy, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useDialog } from '../../dialog-focus.js'
import { useDockFocus } from '../../dock-focus.js'
import { OwnHeader } from '../../phone/PhoneHeader.jsx'
import { isMobile } from '../../platform.js'
import { isMac, useKeyboard } from '../../keyboard.jsx'
import { comboFromEvent } from '../../shortcuts.js'
import { useConsole } from '../../state/console.jsx'
import { useBack } from '../../use-back.js'
import { useLinger } from '../../use-linger.js'
import { onChatTerminal } from './open-terminal.js'
import '../files/chat-files.css'
import './chat-terminal.css'

const TerminalPanel = lazy(() => import('./TerminalPanel.jsx'))

export default function ChatTerminal({ chat, open, onOpen, dock = false, wide = false, phone = false, web = false }) {
  const panelRef = useRef(null)
  const { apiFor, devices, thisDevice, machineId } = useConsole()
  const target = chat.executor && chat.executor !== thisDevice ? chat.executor : null
  const api = useMemo(() => apiFor(target), [apiFor, target])
  const here = !web && !isMobile && !target
  const id = target ?? machineId ?? thisDevice ?? null
  const device = (devices ?? []).find((each) => each.id === id)
  const machine = { id: here ? null : id, key: id ?? 'here', name: here ? 'this computer' : device?.name ?? 'its machine', online: here || (device ? Boolean(device.online) : true) }

  const [request, setRequest] = useState(null)
  useEffect(() => onChatTerminal((chatId, folder) => {
    if (chatId !== chat.id || !chat.workspace) return false
    setRequest({ folder })
    onOpen(true)
    return true
  }), [chat.id, chat.workspace, onOpen])

  const close = () => onOpen(false)
  useBack(open, close)
  // Escape is a key of the shell, so it does not close this.
  useDialog(panelRef, close, { open: open && !dock, esc: false })
  // Under a dialog no shortcut runs, so the one that opened it is heard here.
  const { bindings } = useKeyboard()
  const onKeyDown = (event) => {
    if (comboFromEvent(event, isMac) !== bindings['chat-terminal']) return
    event.preventDefault()
    close()
  }
  const docked = open && dock
  const leaving = useLinger(docked)
  useDockFocus(panelRef, docked)
  const shown = open || leaving

  if (!chat.workspace || (!shown && !dock)) return null
  const size = wide ? ' tm-wide' : ''
  if (!shown) return <aside className={`fm-dock${size}`} inert />

  const label = `Terminal of ${chat.title ?? 'this chat'}`
  const panel = (
    <Suspense fallback={null}>
      <TerminalPanel key={`${machine.key}\n${chat.workspace}`} dense phone={phone} api={api} machine={machine} only={chat.workspace} place={`${machine.key}\n${chat.id}`} request={request} chatId={chat.id} onClose={close} onReopen={() => onOpen(true)} />
    </Suspense>
  )
  if (dock) {
    return (
      <aside ref={panelRef} className={`fm-dock${size}${docked ? ' is-open' : ''}`} aria-label={label} tabIndex={-1} inert={!open}>
        <div className="fm-dock-body">{panel}</div>
      </aside>
    )
  }
  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) close() }}>
      <div ref={panelRef} className="dv-modal fm-over" data-phone-screen={phone ? '' : undefined} role="dialog" aria-modal="true" aria-label={label} tabIndex={-1} onKeyDown={onKeyDown}>
        <OwnHeader>{panel}</OwnHeader>
      </div>
    </div>,
    document.body,
  )
}
