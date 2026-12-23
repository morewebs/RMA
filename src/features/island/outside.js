// Chats running in another App on this computer, such as Claude Code in a
// terminal, read from the logs the person let RMA show. They can be watched
// and opened to read; RMA cannot answer or steer them. Pure.

import { chatTitle } from '../../shape.js'
import { isNativeChatId } from '../../state/native-chats.js'

/** The newest of them: nothing older can still be running. */
export const OUTSIDE_LIMIT = 60
/** A turn that ends without a new line in the log was cut off, not finished. */
export const QUIET_MS = 9 * 60_000

export const isOutside = (chat) => isNativeChatId(chat?.id)
export const outsideKey = (chatId) => chatId.slice('native-'.length)

/** As the island's own rows; one that RMA runs itself is on the list already. */
export function outsideRows(rows, now = Date.now()) {
  return (rows ?? [])
    .map((row) => ({
      id: `native-${row.id}`,
      title: chatTitle({ title: row.title }),
      harness: row.app,
      status: row.running ? 'working' : 'idle',
      attention: null,
      updatedAt: row.updated_at ?? 0,
      outside: true,
      cutOff: !row.running && now - (row.updated_at ?? 0) > QUIET_MS,
      skip: Boolean(row.managed || row.rma_session_id || row.archived || row.conflict),
    }))
    .filter((row) => !row.skip && isOutside(row))
    .map(({ skip, ...row }) => row)
}

/** The turn in front, from a page of the log: what the App said last. */
export function outsideDetail(items, busy) {
  const from = (items ?? []).findLastIndex((item) => item.role === 'user')
  const said = (items ?? []).slice(from + 1).findLast((item) => item.role === 'assistant' && item.text)
  const words = said ? said.text.replace(/\s+/g, ' ').trim() || null : null
  // Its tools are not named there, so no step is counted.
  return { line: busy ? words : null, step: 0, steps: 0, final: busy ? null : words }
}
