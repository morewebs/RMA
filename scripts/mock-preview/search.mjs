import { excerptOf, fold, plainLine, rankText, wanted } from '../../src/text-match.js'

// Search in the preview: chats worth finding, and the daemon's answer to a
// typed search, which can be slowed down, cut in parts or made to fail.

const MINUTE = 60_000
const DAY = 24 * 60 * MINUTE

/** The chats the `search` scenario adds to those of `bots`. */
export function searchChats({ session, now }) {
  const talk = (...lines) => lines.map((text, index) => ({ role: index % 2 ? 'assistant' : 'user', text }))
  const chat = (id, title, harness, ago, lines) => ({ ...session(id, title, harness, '/preview/rma'), ago, lines })
  return [
    chat('search-ferry', 'Plan the island trip', 'codex', 9 * DAY, talk(
      'Which ferry leaves first on Saturday?',
      'The first ferry leaves at 6:40 from the north pier. Buy the ticket the evening before: the office opens only at seven, and the early boat is often full by then.',
      'And the last one back?',
      'The last boat back is at 21:15. After that there is only the night bus over the bridge.',
      'Thanks. Remind me what the footpath to the lighthouse is called.',
      'It is the **Heron footpath**. It starts behind the harbour and takes about forty minutes on foot.',
    )),
    chat('search-archived', 'Repair the old kiosk', 'claude', 400 * DAY, talk(
      'The kiosk shows a blank screen after a power cut.',
      'The kiosk starts before the network does. I added a retry to its start script, and the lighthouse webcam shows again after a restart.',
    )),
    chat('search-persian', 'برنامه سفر به شیراز', 'claude', 3 * DAY, talk(
      'یك كتاب خوب دربارهٔ تاریخ شیراز معرفی کن. می‌خواهم قبل از سفر بخوانم.',
      'کتاب «شیراز در روزگار حافظ» انتخاب خوبی است. نسخهٔ PDF آن در سایت ناشر هست و خواندنش حدود ۶ ساعت طول می‌کشد.',
    )),
    chat('search-mixed', 'Translate the README', 'opencode', 5 * DAY, talk(
      'Translate this line to Persian: "Run npm install before you start."',
      'پیش از شروع، دستور npm install را اجرا کنید.',
    )),
  ]
}

/** The messages that match, as both of the daemon's searches answer: the best first. */
export function findIn(chats, typed) {
  const query = wanted(typed, 2)
  const hits = []
  for (const chat of query ? chats : []) {
    for (const event of chat.events) {
      if (event.type !== 'message.added') continue
      const text = plainLine(event.message.text)
      const rank = rankText(query, fold(text))
      if (rank != null) hits.push({
        message_id: event.message.id, role: event.message.role, at: chat.updated_at, rank,
        excerpt: excerptOf(query, text), title: chat.title, ...chat.about,
      })
    }
  }
  return hits.sort((a, b) => a.rank - b.rank || b.at - a.at)
}

/** `chats()` gives the preview's chats with their events, `outside()` those of other Apps. */
export function createMockSearch({ chats, outside }) {
  let how = {}
  let read = 0
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  return {
    reset() {
      how = {}
      read = 0
    },
    /**
     * `delay` in ms, `fail` for an error ('outside' for other Apps' chats
     * alone), and `step` for how many chats each answer reads, as a daemon
     * does just after it started.
     */
    set(next) {
      how = next ?? {}
      read = 0
    },
    async answer(params, { other = false } = {}) {
      const { delay = 0, fail = false, step = Infinity } = how
      const typed = params.get('q') ?? ''
      const limit = Number(params.get(other ? 'limit' : 'messages')) || 40
      // Short words take longer, so an old answer comes after a newer one.
      if (delay) await wait(delay + Math.max(0, 6 - typed.length) * 150)
      if (fail === true || (fail === 'outside' && other)) return { status: 500, body: { error: 'The preview was told to fail' } }
      if (other) {
        const { chats: listed, leftOut } = outside()
        const hits = findIn(listed, typed)
        return { status: 200, body: { query: typed, messages: hits.slice(0, limit), found: hits.length, chats: listed.length + leftOut,
          unread: 0, left_out: leftOut, complete: true } }
      }
      const all = [...chats()].sort((a, b) => b.updated_at - a.updated_at)
      read = Math.min(all.length, read + step)
      const hits = findIn(all.slice(0, read).map((chat) => ({
        ...chat, about: { session_id: chat.id, harness: chat.harness, bot_id: chat.bot_id ?? null },
      })), typed)
      return { status: 200, body: { query: typed, messages: hits.slice(0, limit), found: hits.length, chats: all.length,
        unread: all.length - read, left_out: 0, complete: read >= all.length } }
    },
  }
}
