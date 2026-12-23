// A file on its way in: over the island, taken, then asked about, mailed or put
// into a chat.

import { useCallback, useEffect, useRef, useState } from 'react'
import { hasTauri } from '../../platform.js'
import { playCue } from '../sounds/sounds.js'
import { acceptDrops } from './drops.js'
import { listenIsland, shell } from './island-ipc.js'
import { ANSWER_MS, CHOOSE_AT, LEAVE_MS, NOTE_MS, dropError, dropTargetAt, sequenceAt } from './upload.js'

const cue = (name, hushed) => { if (!hushed()) playCue(name)?.catch?.(() => {}) }

const targetRects = () => [...document.querySelectorAll('[data-drop-chat]')].map((el) => {
  const r = el.getBoundingClientRect()
  return { chat: el.dataset.dropChat, x: r.x, y: r.y, w: r.width, h: r.height }
})

/** The chat whose row is under the pointer, or null. */
function targetAt(event) {
  const rects = targetRects()
  const i = dropTargetAt({ x: event.clientX, y: event.clientY }, rects)
  return i == null ? null : rects[i].chat
}

/**
 * `file` is null, or `{ name, phase, progress, token }` with phase `taking` or
 * `ready`; `note` is a refusal in words; `over` is the chat a drag is over;
 * `dragging` while a file is over the island and the drop zone shows.
 */
export function useDrop({ island, hushed, show, leave }) {
  const [file, setFile] = useState(null)
  const [note, setNote] = useState(null)
  const [over, setOver] = useState(null)
  const [dragging, setDragging] = useState(false)
  const run = useRef({ id: 0, target: null, timers: new Set(), note: null, dragging: false, holding: false, taking: false, token: null })
  const latest = useRef(null)
  latest.current = { show, leave, hushed }

  const later = (fn, ms) => {
    const timer = setTimeout(() => {
      run.current.timers.delete(timer)
      fn()
    }, ms)
    run.current.timers.add(timer)
    return timer
  }

  const clear = useCallback(() => {
    run.current.id += 1
    run.current.holding = false
    run.current.taking = false
    run.current.token = null
    for (const timer of run.current.timers) clearTimeout(timer)
    run.current.timers.clear()
    setFile(null)
    setNote(null)
    setOver(null)
    island.holdOpen(false)
  }, [island])

  const fail = useCallback((code) => {
    clear()
    run.current.holding = true
    setNote(dropError(code))
    cue('failed', latest.current.hushed)
    latest.current.show('drop')
    run.current.note = later(() => {
      run.current.holding = false
      setNote(null)
      latest.current.leave()
    }, NOTE_MS)
  }, [clear])

  // The copy runs beside the show: a slow disk never stalls it.
  const swallow = useCallback((path, name) => {
    clear()
    const id = run.current.id
    const started = performance.now()
    const copied = hasTauri ? shell.takeFile(path) : Promise.resolve({ token: 'preview', name, size: 0 })
    let taken = null
    let tens = 0
    let chimed = false
    run.current.holding = true
    run.current.taking = true
    island.holdOpen(true)
    latest.current.show('drop')
    setFile({ name, phase: 'taking', progress: 0 })
    copied.then((value) => { taken = value }, (code) => { if (run.current.id === id) fail(code) })
    const step = () => {
      if (run.current.id !== id) return
      const at = sequenceAt(performance.now() - started)
      if (at.tens > tens && at.tens < 10) cue('tick', latest.current.hushed)
      tens = at.tens
      if (at.done && !chimed) {
        chimed = true
        cue('chime', latest.current.hushed)
      }
      if (at.choose && taken) {
        run.current.taking = false
        run.current.token = taken.token
        island.holdOpen(false)
        setFile({ name: taken.name, phase: 'ready', progress: 1, token: taken.token })
        return
      }
      setFile({ name, phase: 'taking', progress: at.progress })
      later(step, performance.now() - started < CHOOSE_AT ? 50 : 200)
    }
    step()
  }, [clear, fail, island])

  // Straight into a chat: the island folds and the composer gets the file.
  const intoChat = useCallback(async (path, chatId) => {
    clear()
    latest.current.leave()
    island.collapse()
    try {
      const { token } = await shell.takeFile(path)
      await shell.fileToChat(chatId, token)
      cue('send', latest.current.hushed)
    } catch (code) {
      island.holdOpen(true)
      fail(code)
      island.holdOpen(false)
    }
  }, [clear, fail, island])

  const receive = useCallback((paths, names) => {
    const target = run.current.target
    run.current.target = null
    // A folder, say: the shell found no file in what was dropped.
    if (!paths?.length) return fail('none')
    if (target && hasTauri) intoChat(paths[0], target)
    else swallow(paths[0], names?.[0] ?? '')
  }, [fail, intoChat, swallow])

  useEffect(() => {
    let away = null
    const stay = () => {
      clearTimeout(away)
      away = null
    }
    // Ahead of the island opening for it, so it opens on the drop zone.
    const over = (on) => {
      run.current.dragging = on
      setDragging(on)
    }
    const stop = acceptDrops(window, {
      enter: () => {
        stay()
        // A refusal still up would fold the zone away mid-drag. A file already
        // taken stays: this drag may only be passing.
        clearTimeout(run.current.note)
        setNote(null)
        over(true)
        island.holdOpen(true)
        latest.current.show('drop')
      },
      over: (event) => setOver(targetAt(event)),
      leave: () => {
        setOver(null)
        away = setTimeout(() => {
          over(false)
          if (run.current.taking) return
          island.holdOpen(false)
          latest.current.leave()
        }, LEAVE_MS)
      },
      drop: (event) => {
        stay()
        over(false)
        setOver(null)
        const files = event.dataTransfer?.files
        if (!files?.length) return clear()
        run.current.target = targetAt(event)
        if (!hasTauri) return receive([files[0].name], [files[0].name])
        const webview = window.chrome?.webview
        if (!webview?.postMessageWithAdditionalObjects) return fail('unsupported')
        webview.postMessageWithAdditionalObjects({ kind: 'island-file' }, files)
        // Silence must not leave the island pinned open on the zone.
        later(() => fail('no-answer'), ANSWER_MS)
      },
    })
    return () => {
      stay()
      stop()
    }
  }, [clear, fail, island, receive])

  useEffect(() => {
    if (!hasTauri) return undefined
    let gone = false
    let dispose = null
    listenIsland('island:file-drag', ({ paths, names }) => receive(paths, names))
      .then((stop) => (gone ? stop() : (dispose = stop)))
      .catch(() => {})
    return () => {
      gone = true
      dispose?.()
    }
  }, [receive])

  /** A click instead of a drag: the shell's own file dialog. */
  const pick = useCallback(async () => {
    if (!hasTauri) return
    island.holdOpen(true)
    try {
      const path = await shell.pickFile()
      if (path) swallow(path, path.split(/[\\/]/).pop())
      else island.holdOpen(false)
    } catch (code) {
      fail(code)
    }
  }, [fail, island, swallow])

  const isDragging = useCallback(() => run.current.dragging, [])
  const holding = useCallback(() => run.current.holding, [])
  /** The taken file has been used; a newer one on its way is left alone. */
  const used = useCallback((token) => { if (run.current.token === token) clear() }, [clear])
  return { file, note, over, dragging, pick, isDragging, holding, used, cancel: clear }
}
