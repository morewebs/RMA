// Who may interrupt a surface that follows one chat, and for how long a
// finished or failed moment stays. Pure: the surface keeps the state.

export const FINISH_MOMENT_MS = 5200
export const FAILED_HOLD_MS = 15_000
// A Done card the pointer is on waits this long after the pointer leaves.
export const LEAVE_HOLD_MS = 600

/**
 * Whether a finish or failure of `chatId` takes the card. `card` is what the
 * surface shows now: null or 'compact', 'request', 'diff', 'done', 'failed'.
 * A request or a diff is never covered. Another chat's news takes the card
 * only when the person asked to hear about any chat.
 */
export function showsAlert({ card = null, followed = null } = {}, chatId, { anyChat = false } = {}) {
  if (card === 'request' || card === 'diff') return false
  return chatId === followed || anyChat
}

/** Borrow the surface for `chatId`, remembering whom it followed. */
export function borrowForAlert({ followed = null, restore = null } = {}, chatId) {
  if (chatId === followed) return { followed, restore }
  return { followed: chatId, restore: { to: restore?.to ?? followed, from: chatId } }
}

/** The card is gone: follow the earlier chat again, unless the person moved. */
export function restoreAfterAlert({ followed = null, restore = null } = {}) {
  return { followed: restore && followed === restore.from ? restore.to : followed, restore: null }
}

/** When the card folds: null while the pointer holds it. */
export function alertEndsAt(card, { shownAt, pointerOver = false, pointerLeftAt = null }) {
  if (pointerOver) return null
  if (card === 'failed') return Math.max(shownAt, pointerLeftAt ?? 0) + FAILED_HOLD_MS
  const due = shownAt + FINISH_MOMENT_MS
  return pointerLeftAt === null ? due : Math.max(due, pointerLeftAt + LEAVE_HOLD_MS)
}
