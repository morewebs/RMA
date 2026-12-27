// The chats a phone follows from its lock screen: the ones the person opened
// here and that still work. Android draws them (phone/WorkService.kt) while
// RMA is away, so this only keeps the words up to date.

import { harnessName } from '../harness-names.js'
import { isTeamTool } from '../team.js'
import { stepLine } from '../step-words.js'

/** Android drops updates that come faster, and nobody reads them. */
export const GAP_MS = 2000

const works = (row) => !row.offline && !row.archived && !row.attention && (row.status === 'working' || row.status === 'starting')

function step(chat) {
  const items = chat?.timeline ?? []
  const last = items.at(-1)
  const running = items.findLast((item) => item.kind === 'tool' && item.result == null && item.turn === last?.turn)
  if (!running || last.kind === 'reasoning-stream') return 'Thinking'
  return isTeamTool(running.name) ? 'Working with agents' : stepLine(running, true)
}

function began(chat) {
  const items = chat?.timeline ?? []
  const turn = items.at(-1)?.turn
  if (turn == null) return 0
  return items.find((item) => item.turn === turn && Number.isFinite(item.startedAt))?.startedAt ?? 0
}

/** What the notification says, or null when no chat in `opened` works. */
export function workLine({ rows, chats, opened, hideNames = false }) {
  const at = rows.filter((row) => opened.has(row.id) && works(row)).sort((a, b) => b.updatedAt - a.updatedAt)
  if (!at.length) return null
  const name = (row) => (hideNames ? harnessName(row.harness) : row.title)
  const [first] = at
  if (at.length === 1) {
    return {
      title: name(first), text: hideNames ? 'Working' : step(chats?.[first.id]),
      count: 1, since: began(chats?.[first.id]), chat: first.id,
    }
  }
  return { title: `${at.length} chats are working`, text: at.map(name).join(', '), count: at.length, since: 0, chat: first.id }
}

const NONE = { title: '', text: '', count: 0, since: 0, chat: '' }

/** Sends a line when it changed, at most every GAP_MS. A start and an end go at once. */
export function createLiveWork(send, { now = () => Date.now(), setTimeout = (fn, ms) => globalThis.setTimeout(fn, ms), clearTimeout = (id) => globalThis.clearTimeout(id) } = {}) {
  const opened = new Set()
  let sent = NONE
  let sentAt = -Infinity
  let next = NONE
  let timer = null

  const flush = () => {
    if (timer !== null) clearTimeout(timer)
    timer = null
    if (JSON.stringify(next) === JSON.stringify(sent)) return
    const first = !sent.count
    sent = next
    sentAt = now()
    send(sent, first)
  }

  return {
    /** `visible` are the chats on screen. A chat seen once is followed until RMA closes. */
    update({ visible, ...from }) {
      for (const id of visible) opened.add(id)
      next = workLine({ ...from, opened }) ?? NONE
      const wait = sentAt + GAP_MS - now()
      if (wait <= 0 || !next.count !== !sent.count) flush()
      else timer ??= setTimeout(flush, wait)
    },
  }
}
