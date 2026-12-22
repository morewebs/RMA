// The attention feature's wire into one main window. All it draws is a line
// for screen readers.

import { useEffect, useRef, useState } from 'react'
import { useShortcut } from '../../keyboard.jsx'
import { t } from '../../i18n/index.js'
import { useConsole } from '../../state/console.jsx'
import { toastStore } from '../../toasts.js'
import { canOpenChat, notifyStore, onNotify, openChat } from '../notify/notify.js'
import { playCue, toggleSounds } from '../sounds/sounds.js'
import { focusRequest, goToRequest } from './go-to-request.js'
import { requestLine } from './queue.js'
import { spokenRequest } from './spoken.js'
import './attention.css'

export default function AttentionHost() {
  const { sessions, chats, archived, devices, thisDevice } = useConsole()
  const [announced, setAnnounced] = useState('')
  const loaded = useRef(chats)
  loaded.current = chats
  // A card in the corner reads itself out; this speaks only when there is none.
  useEffect(() => onNotify((said) => {
    if (!said.looking && notifyStore.read().cards) return
    const { chatId, harness, title } = said.payload
    if (said.kind === 'approval' || said.kind === 'question') {
      const id = String(said.key ?? '').replace(/^request:/, '')
      const item = loaded.current?.[chatId]?.timeline?.find((each) => each.kind === 'decision' && each.id === id)
      const decision = item ? { tool_name: item.toolName, harness_request: item.request } : null
      setAnnounced(spokenRequest({ kind: said.kind, title, harness, decision }))
    } else if (said.kind === 'finished' || said.kind === 'failed' || said.kind === 'limited') {
      setAnnounced([said.title, said.body].filter(Boolean).join(': '))
    }
  }), [])
  useShortcut('mute-sounds', () => { toggleSounds() })
  useShortcut('go-to-request', () => {
    const next = goToRequest(requestLine({ sessions, chats, archived, devices, thisDevice }))
    if (!next) {
      toastStore.push({ key: 'attention:none', title: t('Nothing is waiting.'), duration: 3000 })
      playCue('failed').catch(() => {})
      return
    }
    if (!canOpenChat()) return
    openChat(next.chatId)
    focusRequest(next.decisionId)
  })
  return <div className="at-sr" role="status" aria-live="polite">{announced}</div>
}
