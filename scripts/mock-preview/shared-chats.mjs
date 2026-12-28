// Chats a team shares, for the preview: one that is working while you read it,
// one that is done, one whose computer is off, and what you share yourself.

import { randomUUID } from 'node:crypto'

const KEY = Buffer.alloc(32, 7).toString('base64url')
const WAIT = 2500
const PAGE = 24
const REPLY = 'The last one is the time zone. I am reading how the calendar turns a local date into a stored one. '
  + 'It takes midnight in the browser’s zone, so a date saved in Tokyo comes back a day early in Lisbon. '
  + 'I will store the date as plain text and leave the zone out of it.'

function story(at) {
  let seq = 0
  const events = []
  const add = (event) => events.push({ ...event, seq: ++seq, at: at + seq * 1000 })
  const said = (role, turn, text) => add({ type: 'message.added', message: { id: `m${seq + 1}`, role, turn, text } })
  const step = (turn, name) => {
    const id = `s${seq + 1}`
    add({ type: 'tool.started', turn, name, call_id: id, input: {} })
    add({ type: 'tool.result', turn, name, call_id: id, is_error: false, output: '' })
  }
  const turn = (n, asked, steps, answer) => {
    said('user', n, asked)
    add({ type: 'turn.started', turn: n })
    for (const name of steps) step(n, name)
    said('assistant', n, answer)
    add({ type: 'turn.completed', turn: n, coarse: 'completed' })
  }
  return { events, add, said, step, turn }
}

export function createSharedChats({ self }) {
  let rows
  function reset() {
    const now = Date.now()
    const busy = story(now - 3_600_000)
    for (let i = 0; i < 12; i += 1) {
      busy.turn(i, `Check the ${['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'][i]} dates.`,
        ['Read', 'Grep'], 'Every date of that month reads back as it was saved.')
    }
    busy.turn(12, 'The calendar shows some dates a day early. Find out why.', ['Read', 'Grep', 'Bash', 'Edit', 'Bash'],
      'Two causes so far:\n\n1. **Leap years.** The check only looked at years divisible by 4, so 1900 counted as one.\n2. **Month length.** `new Date(year, month)` starts at 0, and one caller passed 1.\n\nBoth are fixed and tested. A third report does not fit either.')
    busy.said('user', 13, 'Look into the third one as well.')
    busy.add({ type: 'turn.started', turn: 13 })
    busy.step(13, 'Read')
    const done = story(now - 90 * 60_000)
    // A file somebody attached stays with them, and so does what another agent wrote.
    done.turn(0, 'Write the release notes for 2.4.\n\n[Attached: Merged changes.md. Not shared.]', ['Bash', 'Read', 'Write'], 'The notes are written, with the calendar fix first because most people asked for it.')
    done.add({ type: 'message.added', message: { id: 'm-agent', role: 'user', turn: 1, text: 'This message was written automatically. Its text is not shared.', origin: { kind: 'agent', title: 'another agent', chat: '', report: true } } })
    done.said('assistant', 1, 'The other agent has checked the links. The notes are ready to publish.')
    rows = [
      { id: '7a4d1c02-1a57-4a0e-8d3e-6b7d2f4f9b11', team: 'product', app: 'claude', title: 'Fix calendar dates that are a day off', email: 'sam.rivera@example.test', online: true, events: busy.events, add: busy.add, reply: 0, created: now - 3_600_000, active: now },
      { id: '7a4d1c02-1a57-4a0e-8d3e-6b7d2f4f9b12', team: 'product', app: 'codex', title: 'Release notes for 2.4', email: 'noor.haddad@example.test', online: true, events: done.events, created: now - 7_200_000, active: now - 90 * 60_000 },
      { id: '7a4d1c02-1a57-4a0e-8d3e-6b7d2f4f9b13', team: 'product', app: 'opencode', title: 'Compare the two search indexes on last month’s queries and write up which one to keep', email: 'lee@example.test', online: false, events: [], created: now - 86_400_000, active: now - 80_000_000 },
      { id: '7a4d1c02-1a57-4a0e-8d3e-6b7d2f4f9b14', team: 'research', app: 'claude', title: 'Read the survey answers', email: 'noor.haddad@example.test', online: true, events: done.events, created: now - 7_200_000, active: now - 3 * 60_000 },
    ]
  }
  reset()

  // The working chat writes a little more each time somebody waits for it.
  function grow(row) {
    if (row.reply == null) return
    row.active = Date.now()
    if (row.reply < REPLY.length) {
      const text = REPLY.slice(row.reply, row.reply + 24)
      row.reply += text.length
      row.add({ type: 'message.delta', turn: 13, text })
      return
    }
    row.add({ type: 'message.added', message: { id: 'm-last', role: 'assistant', turn: 13, text: REPLY } })
    row.add({ type: 'turn.completed', turn: 13, coarse: 'completed' })
    row.reply = null
  }

  const listed = (team, role) => rows.filter((row) => row.team === team).map((row) => ({
    id: row.id, title: row.title, app: row.app, account_id: row.email, email: row.email, device_id: 'preview-other', key: KEY,
    created_at: row.created / 1000, active_at: row.active / 1000, mine: row.email === self.email,
    can_stop: row.email === self.email || role === 'owner' || role === 'admin', online: row.online, working: row.online && row.reply != null,
  }))

  async function ask({ share, question }) {
    const row = rows.find((one) => one.id === share)
    if (!row) return { status: 404, body: { error: 'This chat is not shared with you any more.', code: 'share_not_found' } }
    if (!row.online) return { status: 503, body: { error: 'The computer that runs this chat is offline.', code: 'share_offline' } }
    if (question.q !== 'read') return { status: 404, body: { error: 'No such picture.', code: 'share_not_found' } }
    if (question.wait) {
      await new Promise((done) => { setTimeout(done, row.reply != null ? 350 : WAIT) })
      grow(row)
    }
    const from = question.from
    const end = question.before == null ? row.events.length : row.events.findIndex((event) => event.seq >= question.before)
    const start = from == null ? Math.max(0, end - PAGE) : row.events.findIndex((event) => event.seq >= from)
    const events = start < 0 ? [] : row.events.slice(start, end)
    return { status: 200, body: {
      title: row.title, app: row.app, working: row.reply != null, part: row.id, events,
      before: from == null && start > 0 ? row.events[start].seq : null, next: (row.events.at(-1)?.seq ?? 0) + 1, more: false,
    } }
  }

  return {
    reset,
    listed,
    ask,
    sharedAt: (team) => {
      const times = rows.filter((row) => row.team === team && row.email !== self.email).map((row) => row.created / 1000)
      return times.length ? Math.max(...times) : null
    },
    stop: (id) => { rows = rows.filter((row) => row.id !== id) },
    of: (session) => rows.find((row) => row.session === session) ?? null,
    share(chat, team) {
      rows = rows.filter((row) => row.session !== chat.id)
      const row = { id: randomUUID(), session: chat.id, team: team.id, teamName: team.name, app: chat.harness, title: chat.title ?? 'New chat',
        email: self.email, online: true, created: Date.now(), active: Date.now(), events: [] }
      // What leaves the computer: words and the names of steps.
      Object.defineProperty(row, 'events', { get: () => chat.events.filter((event) => event.type === 'message.added') })
      rows.push(row)
      return row
    },
    view: (row) => (row ? { id: row.id, team_id: row.team, team_name: row.teamName, since: row.created } : null),
  }
}
