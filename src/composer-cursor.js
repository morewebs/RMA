// One rule for where the cursor goes when a chat opens, or when the button
// that had it goes away: into the message box, so the next key is typed there.
// It is left alone when it is already doing something for the person.

/// What owns the keyboard while it is open.
const LAYER = '[role="dialog"], .ctx-menu, .nc-menu'
const FIELD = 'input, textarea, select, [contenteditable="true"]'

/// Whether nothing holds the cursor: it was on something that is gone.
export const isAdrift = (active, body) =>
  !active || active === body || active.isConnected === false || Boolean(active.closest('[inert]'))

/// Why the cursor stays where it is, or null when the message box may have it.
/// `by` is how the person last acted: 'keys' or 'pointer'.
export function cursorStays({ active, body, view, by = null, layer = false, selecting = false }) {
  if (layer) return 'layer'
  if (selecting) return 'selection'
  if (isAdrift(active, body)) return null
  if (view?.contains(active)) return 'here'
  if (active.closest(FIELD)) return 'typing'
  // Walking a list with the arrows: opening a row keeps the place in it.
  return by === 'keys' ? 'list' : null
}

const SWITCH_MS = 4000

/// What is typed after one message box has gone and before the next is there,
/// while a chat loads. It is kept only during a switch, and given once.
export function heldKeys(now = () => performance.now()) {
  let since = null
  let text = ''
  const over = () => since == null || now() - since > SWITCH_MS
  return {
    begin() { if (over()) text = ''; since = now() },
    drop() { since = null; text = '' },
    /// Takes a key press, and says whether it was kept.
    press({ key, ctrlKey, metaKey, altKey, altGraph = false, isComposing }) {
      if (over() || isComposing || (!altGraph && (ctrlKey || metaKey || altKey))) return false
      if (key === 'Backspace') text = text.slice(0, -1)
      else if ([...key].length === 1) text += key
      else return false
      return true
    },
    give() {
      const kept = over() ? '' : text
      since = null
      text = ''
      return kept
    },
  }
}

// ---- the page ----

const held = heldKeys()
export const beginSwitch = held.begin

let last = { by: null, at: null }
if (typeof document !== 'undefined') {
  document.addEventListener('pointerdown', ({ target }) => {
    last = { by: 'pointer', at: target }
    held.drop()
  }, true)
  document.addEventListener('keydown', (event) => {
    // A shortcut is not a step in a list.
    if (!event.ctrlKey && !event.metaKey && !event.altKey) last = { by: 'keys', at: event.target }
    if (!isAdrift(document.activeElement, document.body) || layerOpen()) return
    const { key, ctrlKey, metaKey, altKey, isComposing } = event
    if (held.press({ key, ctrlKey, metaKey, altKey, isComposing, altGraph: event.getModifierState('AltGraph') })) event.preventDefault()
  }, true)
}

const onScreen = (node) => Boolean(node && !node.closest('[inert]') && node.getClientRects().length)
const layerOpen = () => [...document.querySelectorAll(LAYER)].some(onScreen)
const selecting = () => Boolean(document.getSelection()?.toString())

/// Whether the press that brought this pane to the front was inside it.
export const pressedIn = (view) => last.by === 'pointer' && Boolean(view?.contains(last.at))

/// Puts the cursor in `field` if the rule allows it, and says why not.
export function takeCursor(field, view) {
  if (!field || field.disabled || !onScreen(field)) return 'no-field'
  const active = document.activeElement
  if (active === field) {
    held.drop()
    return null
  }
  const stays = cursorStays({ active, body: document.body, view, by: last.by, layer: layerOpen(), selecting: selecting() })
  if (stays) return stays
  field.focus({ preventScroll: true })
  field.setSelectionRange(field.value.length, field.value.length)
  const typed = held.give()
  if (typed) {
    field.setRangeText(typed, field.value.length, field.value.length, 'end')
    field.dispatchEvent(new Event('input', { bubbles: true }))
  }
  return null
}

/// The message box a picker belongs to, from the button that opened it, or
/// null: one in a dialog or a form has none.
export function boxOf(opener) {
  const view = opener?.closest?.('[role="dialog"], .newchat, .chatview')
  return view?.matches('.newchat, .chatview') ? view.querySelector('.cv-box textarea') : null
}

/// Something was picked for the next message, so the cursor goes on in its
/// box. Says whether it did.
export function cursorAfterPick(opener) {
  const field = boxOf(opener)
  if (!field || field.disabled || !onScreen(field)) return false
  field.focus({ preventScroll: true })
  return true
}

const boxes = new Map()

export function hostCursor(chatId, take) {
  const own = boxes.get(chatId) ?? new Set()
  boxes.set(chatId, own.add(take))
  return () => {
    own.delete(take)
    if (!own.size && boxes.get(chatId) === own) boxes.delete(chatId)
  }
}

/// A chat was opened that may be on screen already, where nothing new mounts.
export function cursorTo(chatId) {
  beginSwitch()
  requestAnimationFrame(() => {
    for (const take of boxes.get(chatId) ?? []) take()
  })
}
