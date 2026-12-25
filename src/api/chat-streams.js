// The events of every chat a window shows, on one connection.
//
// A browser opens six connections to a daemon and no more, and a stream keeps
// one for as long as it lives. With a stream for each chat, four chats side by
// side left none to send a message with: every request waited until it timed
// out, the console took the daemon for gone, let go of the streams, and it all
// began again.

import { chatFrames } from './daemon.js'

// Chats opened, closed or dialed again together share one new connection.
const GATHER_MS = 10

export function createChatStreams(api) {
  const chats = new Set()
  let stop = null
  let gathering = null
  // A daemon from before `/chat-events` gets a stream for each chat.
  let alone = false

  const drop = (chat, ...err) => {
    if (!chats.delete(chat)) return
    chat.onClose?.(chat.frames.cursor(), ...err)
  }

  const followAlone = (chat) => {
    chat.stop = api.events(chat.id, {
      after: chat.frames.cursor(),
      onEvent: chat.onEvent,
      onOpen: chat.onOpen,
      onClose: (...ended) => {
        if (chats.delete(chat)) chat.onClose?.(...ended)
      },
    })
  }

  const dial = () => {
    gathering = null
    stop?.()
    stop = null
    if (!chats.size) return
    const watch = [...chats].map(({ id, frames }) =>
      frames.cursor() == null ? encodeURIComponent(id) : `${encodeURIComponent(id)}:${frames.cursor()}`)
    stop = api.follow(`/chat-events?watch=${watch.join(',')}`, {
      onOpen: () => {
        for (const chat of [...chats]) chat.onOpen?.()
      },
      onFrame: (frame) => {
        const name = /^event: ?(.*)$/m.exec(frame)?.[1]
        const chat = [...chats].find(({ id }) => id === name)
        if (!chat) return
        if (/^data: ?\{"type":"stream_gone"\}$/m.test(frame)) {
          drop(chat, Object.assign(new Error('no such session'), { status: 404 }))
          return
        }
        chat.frames.read(frame)
      },
      onEnd: (...err) => {
        stop = null
        if (err[0]?.status === 404 || err[0]?.status === 405) {
          alone = true
          for (const chat of chats) followAlone(chat)
          return
        }
        for (const chat of [...chats]) drop(chat, ...err)
      },
    })
  }

  return {
    /// As `api.events`: the same callbacks, and a function that stops it.
    events(id, { after = null, onEvent, onOpen, onClose }) {
      const chat = { id, onEvent, onOpen, onClose, stop: null, frames: chatFrames(id, after, onEvent) }
      chats.add(chat)
      if (alone) followAlone(chat)
      else gathering ??= setTimeout(dial, GATHER_MS)
      return () => {
        if (!chats.delete(chat)) return
        chat.stop?.()
        // The others stay on their connection. What it still says of this
        // chat goes to nobody.
        if (!chats.size) {
          clearTimeout(gathering)
          gathering = null
          stop?.()
          stop = null
        }
      }
    },
  }
}
