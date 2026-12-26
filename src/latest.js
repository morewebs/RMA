// Where the reader is in a long chat, and whether something was written below.
// Pure: tested without a DOM.

/// Close enough to the end that new text keeps scrolling into view.
const FOLLOW = 32
/// Far enough from it that a way back is worth showing.
const AWAY = 160

const below = (el) => el.scrollHeight - el.scrollTop - el.clientHeight

export const atLatest = (el) => below(el) <= FOLLOW
/// Whether new text keeps scrolling into view after a scroll that began at
/// `from`. Text can arrive between a scroll and its event, so only moving up,
/// or being at the end, changes it.
export const stillFollows = (el, was, from) => atLatest(el) || (was && el.scrollTop >= from)
export const isAway = (el) => below(el) > AWAY

/// The last words an agent wrote. A reply that settles keeps its words, so it
/// is not new a second time; older messages loading in change nothing here.
export function newestWords(rail) {
  const item = rail.findLast((entry) => entry.text &&
    (entry.kind === 'stream' || (entry.kind === 'message' && entry.role !== 'user' && entry.role !== 'note')))
  return item ? String(item.text).trimEnd() : ''
}

/// How a jump to the end starts: a far one from within reach of it, so the
/// last stretch can still be seen going by.
export function jumpStart(el) {
  const reach = el.clientHeight * 1.5
  return below(el) > reach ? el.scrollHeight - el.clientHeight - reach : null
}
