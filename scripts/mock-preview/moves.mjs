// Moving a chat of the preview to another of its machines. `shape` holds a move
// at a step, slows it, or makes the machine refuse as a real one would.

import { randomUUID } from 'node:crypto'

const TOTAL = 48 * 1024 * 1024
const HOMES = { 'win-build': 'C:\\Users\\build\\code\\', studio: '/Users/sam/code/', 'mac-mini': '/Users/sam/code/' }
const refuse = (status, code, error) => ({ status, body: { error, code } })
const sleep = (ms) => new Promise((resolve) => { setTimeout(resolve, ms) })
const nothing = { hold: null, slow: 0, look: null, refused: null, startRefused: null, fails: null, pace: 700 }

export function createMockMoves({ machines, arrive, changed }) {
  let moves = new Map()
  let expected = new Set()
  let shape = { ...nothing }

  const seen = (chat, to) => {
    const name = chat.workspace?.split(/[\\/]/).filter(Boolean).at(-1)
    return {
      signed_in: !(to === 'studio' && chat.harness === 'codex'),
      lands: name ? { how: to === 'win-build' ? 'new' : to === 'gpu-box' ? 'worktree' : 'folder', folder: (HOMES[to] ?? '/home/dev/code/') + name, have: to === 'win-build' ? null : '4f1c2ab' } : null,
      load: name ? { changed: 3, new: 1, bytes: 18_400, stays: ['node_modules/', '.env', 'dist/'], stays_total: 5, lfs: false } : null,
      commits: to === 'win-build' ? 214 : 2,
      ...shape.look,
    }
  }
  /** Why the chat cannot go there, or null. */
  function stops(chat, to, from) {
    const machine = machines().find((each) => each.id === to)
    if (!machine) return refuse(404, 'unknown', 'That machine is not one of yours.')
    if (!machine.online) return refuse(503, 'offline', `${machine.name} is offline.`)
    if (to === 'preview-desktop' && !expected.has(`${from} ${chat.id}`)) return refuse(403, 'refused', 'That machine does not let this device in.')
    if (to === 'old-vps') return refuse(409, 'too-old', 'That machine needs a newer RMA.')
    if (['working', 'waiting'].includes(chat.status)) return refuse(409, 'not-now', 'The chat is working. Move it when it is done.')
    return null
  }
  function step(chat, move) {
    if (moves.get(chat.id) !== move || move.step === shape.hold) return
    if (shape.fails && move.step === (shape.fails.at ?? 'sending')) {
      return Object.assign(move, { step: 'failed', code: shape.fails.code ?? 'failed', error: shape.fails.error })
    }
    if (move.step === 'packing') Object.assign(move, { step: 'sending', total: TOTAL })
    else if (move.step === 'sending') {
      move.sent = Math.min(TOTAL, move.sent + TOTAL / 4)
      if (move.sent >= TOTAL) move.step = 'opening'
    } else if (move.step === 'opening') {
      const there = arrive(chat, move.machine, seen(chat, move.machine).lands?.folder ?? null)
      Object.assign(move, { step: 'done', chat: there.id, folder: there.workspace })
      chat.moved_to = { device: move.machine, chat: there.id }
      changed(chat)
    }
  }
  const timer = (chat, move) => {
    const tick = setInterval(() => {
      step(chat, move)
      if (moves.get(chat.id) !== move || ['done', 'failed'].includes(move.step)) clearInterval(tick)
    }, shape.pace)
    tick.unref?.()
  }

  return {
    reset() {
      moves = new Map()
      expected = new Set()
      shape = { ...nothing }
    },
    shape(next) { shape = { ...shape, ...next } },
    expect({ from, chat }) { expected.add(`${from} ${chat}`) },
    async answer({ method, chat, action, body, machine }) {
      if (shape.slow) await sleep(shape.slow)
      if (action === 'move/look') return stops(chat, body.machine, machine) ?? (shape.refused ? refuse(...shape.refused) : { status: 200, body: seen(chat, body.machine) })
      if (method === 'GET') return { status: 200, body: { move: moves.get(chat.id) ?? null } }
      if (method === 'POST') {
        const stop = stops(chat, body.machine, machine) ?? (shape.startRefused ? refuse(...shape.startRefused) : null)
        if (stop) return stop
        const move = { machine: body.machine, step: 'packing', sent: 0, total: 0 }
        moves.set(chat.id, move)
        timer(chat, move)
        return { status: 202, body: move }
      }
      if (moves.get(chat.id)?.step === 'opening') return refuse(409, 'not-now', 'It is being opened there already.')
      moves.delete(chat.id)
      if (chat.moved_to) {
        delete chat.moved_to
        changed(chat)
      }
      const { events: _events, ...session } = chat
      return { status: 200, body: session }
    },
  }
}
