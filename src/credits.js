// The rules of the credits: the gesture that opens them and who gets a card.
// Pure; CreditsModal.jsx draws it.

export const CLICKS = 7
export const WINDOW_MS = 4000
// The counted frame sits this far inside the clickable box.
export const INSET_PX = 8

export const CREDITS_OWNER = 'moreweb'
export const CONTRIBUTORS_PAGE = 'https://github.com/morewebs/RMA/graphs/contributors'

export function insideInset(x, y, rect, inset = INSET_PX) {
  return x >= rect.left + inset && x <= rect.right - inset && y >= rect.top + inset && y <= rect.bottom - inset
}

/**
 * Where the credits are drawn: beside the title bar, so that the dialog
 * takes the app out of reach and leaves the window's own buttons alone.
 */
export const modalHost = (doc) => doc.querySelector('.titlebar')?.parentElement ?? doc.body

/** Answers true on the seventh counted click within four seconds of the first. */
export function createClickCounter() {
  let stamps = []
  return {
    press(now, inside) {
      if (!inside) {
        stamps = []
        return false
      }
      stamps = [...stamps.filter((stamp) => now - stamp <= WINDOW_MS && now >= stamp), now]
      if (stamps.length < CLICKS) return false
      stamps = []
      return true
    },
    count: () => stamps.length,
  }
}

/**
 * The cards, in order: the founder, the other people who contributed, then
 * the person reading. `contributors` is GitHub's own list, or null while there
 * is none to show.
 */
export function creditCards(contributors, owner = CREDITS_OWNER) {
  const people = (contributors ?? []).filter((each) => each?.type === 'User' && !String(each.login).endsWith('[bot]'))
  const others = people
    .filter((each) => each.login !== owner)
    .map((each) => ({ id: each.login, name: each.login, role: each.login === 'claude' ? 'ai' : 'contributor' }))
  return [{ id: owner, name: owner, role: 'founder' }, ...others, { id: 'you', name: null, role: 'you' }]
}
