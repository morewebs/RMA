// The messages Search finds. Search itself knows rows; this knows where words
// are looked for (a source), and how answers that arrive one after another
// become one list that does not move under a pointer.
//
// A source is `{ id, name, search(typed, { signal }) }`. Its answer:
// `{ hits, found, complete, leftOut }`, where a hit is `{ chat, message, at,
// rank, excerpt }` and `excerpt` is plain and matched pieces in turn. A source
// that is still reading says `complete: false` and is asked again. Another
// kind of chat joins Search by being one more source.

import { plainLine, excerptOf, fold, rankText, wanted } from './text-match.js'

/// One letter is in every message.
export const LEAST = 2
const ASKED = 40
/// The pause after a key, so a word is asked for and not its letters.
const PAUSE = 120
const AGAIN = 150
/// Rows shown at first, and at most, when better ones come in later.
export const SHOWN = 8
const MOST = 14

/** Every chat a daemon holds, read there: they need not have been opened. */
export function daemonSource(api, { id = 'here', name = null } = {}) {
  return {
    id,
    name,
    async search(typed, { signal }) {
      const answer = await api.searchMessages(typed, { limit: ASKED, signal })
      // An older RMA answers with chats and no messages.
      if (!Array.isArray(answer?.messages)) throw Object.assign(new Error('This RMA cannot search messages yet'), { code: 'search_old' })
      return {
        hits: answer.messages.map((row) => ({
          chat: row.session_id,
          message: row.message_id,
          at: row.at,
          rank: row.rank,
          excerpt: row.excerpt,
        })),
        found: answer.found ?? answer.messages.length,
        complete: answer.complete !== false,
        leftOut: answer.left_out ?? 0,
      }
    },
  }
}

/** The chats of other Apps that are listed on this computer. */
export function outsideSource(api) {
  return {
    id: 'outside',
    name: null,
    outside: true,
    async search(typed, { signal }) {
      const answer = await api.searchNativeChats(typed, { limit: ASKED, signal })
      return {
        hits: answer.messages.map((row) => ({
          chat: `native-${row.chat_id}`,
          message: row.message_id,
          at: row.at,
          rank: row.rank,
          excerpt: row.excerpt,
        })),
        found: answer.found,
        complete: answer.complete,
        leftOut: answer.left_out,
      }
    },
  }
}

/** The chats this window has open, for a link that lets it read no others. */
export function openChatsSource(chatsNow) {
  return {
    id: 'open',
    name: null,
    async search(typed) {
      const query = wanted(typed, LEAST)
      const hits = []
      for (const [chat, record] of query ? Object.entries(chatsNow() ?? {}) : []) {
        for (const item of record?.timeline ?? []) {
          if (item.kind !== 'message' || !item.id || !['user', 'agent'].includes(item.role) || typeof item.text !== 'string') continue
          const text = plainLine(item.text)
          const rank = rankText(query, fold(text))
          if (rank != null) hits.push({ chat, message: item.id, at: item.at ?? record.updatedAt ?? 0, rank, excerpt: excerptOf(query, text) })
        }
      }
      return { hits: hits.sort(better).slice(0, ASKED), found: hits.length, complete: true, leftOut: 0 }
    },
  }
}

const better = (a, b) => a.rank - b.rank || b.at - a.at
const keyOf = (hit) => `${hit.chat}:${hit.message}`

/**
 * `shown` with what `fresh` adds. A row on screen keeps its place: new ones go
 * under it, as many as there is room for, and a few more when they match
 * better than the last one shown. A source that answers when the list is full
 * (`late`) still gets a few in.
 */
export function joinHits(shown, fresh, { late: isLate = false } = {}) {
  const known = new Set(shown.map(keyOf))
  const more = fresh.filter((hit) => !known.has(keyOf(hit))).sort(better)
  if (!shown.length) return more.slice(0, SHOWN)
  const added = more.splice(0, Math.max(0, SHOWN - shown.length))
  const worst = Math.max(...shown.map(({ rank }) => rank))
  const late = more.filter(({ rank }, i) => rank < worst || (isLate && i < 3)).slice(0, Math.max(0, MOST - shown.length - added.length))
  return added.length || late.length ? [...shown, ...added, ...late] : shown
}

/** What the rows on screen are for the words typed now, until those are looked for. */
export function narrowHits(shown, typed) {
  const query = wanted(typed, LEAST)
  if (!query) return []
  return shown.flatMap((hit) => {
    const text = hit.excerpt.join('')
    const rank = rankText(query, fold(text))
    return rank == null ? [] : [{ ...hit, rank, excerpt: excerptOf(query, text) }]
  }).sort(better)
}

export const QUIET = { typed: '', hits: [], found: 0, searching: false, failed: [], old: [], leftOut: 0, leftOutside: 0 }

/**
 * One search field's search. `look` starts over for new words and drops
 * whatever the old ones still bring; `tell` gets each new state.
 */
export function createMessageSearch(tell, { pause = PAUSE, again = AGAIN } = {}) {
  let state = QUIET
  let stop = () => {}
  const set = (next) => {
    state = { ...state, ...next }
    tell(state)
  }
  return {
    look(typed, sources) {
      stop()
      if (!wanted(typed, LEAST) || !sources.length) {
        stop = () => {}
        if (state !== QUIET) tell(state = QUIET)
        return
      }
      const ending = new AbortController()
      const { signal } = ending
      const waits = new Set()
      const wait = (ms) => new Promise((resolve) => {
        const timer = setTimeout(() => { waits.delete(timer); resolve() }, ms)
        waits.add(timer)
      })
      stop = () => {
        ending.abort()
        for (const timer of waits) clearTimeout(timer)
      }
      const answers = new Map()
      const failed = []
      const old = []
      let left = sources.length
      const total = (field, outside = null) => sources.reduce((sum, source) =>
        sum + (outside == null || Boolean(source.outside) === outside ? answers.get(source.id)?.[field] ?? 0 : 0), 0)
      const settle = () => {
        left -= 1
        set({ searching: left > 0, failed: [...failed], old: [...old] })
      }
      const hits = narrowHits(state.hits, typed)
      set({ typed, hits, found: hits.length, searching: true, failed: [], old: [], leftOut: 0, leftOutside: 0 })
      const ask = async (source) => {
        try {
          for (;;) {
            const answer = await source.search(typed, { signal })
            if (signal.aborted) return
            const joined = joinHits(state.hits, answer.hits, { late: answers.size > 0 && !answers.has(source.id) })
            answers.set(source.id, answer)
            set({ hits: joined, found: Math.max(joined.length, total('found')), leftOut: total('leftOut', false), leftOutside: total('leftOut', true) })
            if (answer.complete) break
            await wait(again)
            if (signal.aborted) return
          }
        } catch (err) {
          if (signal.aborted) return
          if (err?.code === 'search_old') old.push(source)
          else failed.push(source)
        }
        settle()
      }
      wait(pause).then(() => { if (!signal.aborted) for (const source of sources) ask(source) })
    },
    stop() {
      stop()
    },
  }
}

const listed = (names) => (names.length < 3 ? names.join(' and ') : `${names.slice(0, 2).join(', ')} and ${names.length - 2} more`)

/**
 * The line under the results: what is going on, and what was not searched.
 * Pieces of text; the ones that name a machine are marked. `retry` offers to
 * search again, and `unsure` says that a message may still match.
 */
export function searchNote({ typed, state, offline = [], elsewhere = [], openOnly = false }) {
  if (!wanted(typed, LEAST)) return { parts: [{ text: 'Messages in your chats are searched too.' }] }
  if (state.searching) return { busy: true, unsure: true, parts: [{ text: 'Searching messages…' }] }
  const parts = []
  const say = (lead, names, tail) => {
    if (parts.length) parts.push({ text: ' ' })
    if (lead) parts.push({ text: lead })
    if (names?.length) parts.push({ text: listed(names), named: true })
    if (tail) parts.push({ text: tail })
  }
  const failed = state.failed.filter(({ outside }) => !outside).map(({ name }) => name)
  if (failed.includes(null)) say('Messages could not be searched.')
  if (state.failed.some(({ outside }) => outside)) say('Chats from other Apps could not be searched.')
  const machines = failed.filter(Boolean)
  if (machines.length) say('No answer from ', machines, '.')
  if (offline.length) say('Not searched, offline: ', offline, '.')
  const old = state.old.map(({ name }) => name)
  if (old.includes(null)) say('Update RMA on this computer to search messages.')
  else if (old.length) say('Not searched, needs an RMA update: ', old, '.')
  if (elsewhere.length) say('Local chats on ', elsewhere, ' were not searched.')
  if (state.leftOut) say(state.leftOut === 1 ? 'The oldest chat was not searched.' : `The ${state.leftOut} oldest chats were not searched.`)
  if (state.leftOutside) say(state.leftOutside === 1 ? 'One chat from another App was not searched.' : `${state.leftOutside} chats from other Apps were not searched.`)
  if (openOnly) say('Only chats opened in this window were searched.')
  if (!parts.length) say(state.found ? `${state.found} ${state.found === 1 ? 'message matches' : 'messages match'}.` : 'No message matches.')
  return { retry: state.failed.length > 0, unsure: state.failed.length > 0, parts }
}

/** When a message was sent, as short as it can be said. */
export function messageWhen(at, now = Date.now(), locale = undefined) {
  if (!(at > 0)) return ''
  const day = new Date(at)
  const today = new Date(now)
  if (day.toDateString() === today.toDateString()) return new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }).format(day)
  const year = day.getFullYear() === today.getFullYear() ? {} : { year: 'numeric' }
  return new Intl.DateTimeFormat(locale, { month: 'short', day: 'numeric', ...year }).format(day)
}
