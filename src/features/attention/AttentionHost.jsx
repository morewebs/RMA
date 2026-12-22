// Draws nothing. The attention feature's wire into one main window.

import { useShortcut } from '../../keyboard.jsx'
import { t } from '../../i18n/index.js'
import { useConsole } from '../../state/console.jsx'
import { toastStore } from '../../toasts.js'
import { canOpenChat, openChat } from '../notify/notify.js'
import { playCue, toggleSounds } from '../sounds/sounds.js'
import { focusRequest, goToRequest } from './go-to-request.js'
import { requestLine } from './queue.js'

export default function AttentionHost() {
  const { sessions, chats, archived, devices, thisDevice } = useConsole()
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
  return null
}
