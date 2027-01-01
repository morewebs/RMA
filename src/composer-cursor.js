import { composerDrafts } from './composer-drafts.js'
import { composerChatId } from './composer-scope.js'

// One rule for where the cursor goes when a chat opens, or when the button
// that had it goes away: into the message box, so the next key is typed there.
// It is left alone when it is already doing something for the person.

/// The message box, with the cursor after what is in it already.
export function focusAtEnd(field) {
  field?.focus()
  field?.setSelectionRange(field.value.length, field.value.length)
}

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
/// A switch that knows its chat waits for a slow one.
const LOADING_MS = 30_000

/// What is typed after one message box has gone and before the next is there,
/// while a chat loads. It is typed into `field`, given to the next box once,
/// and put in the draft of its chat with `write` when no box comes for it.
export function createSwitch({ field, write, now = () => performance.now() }) {
  let since = null
  let key = null
  const over = () => since == null || now() - since > (key ? LOADING_MS : SWITCH_MS)
  const settle = () => {
    const text = field.value
    if (!key || !text) return
    field.value = ''
    write(key, text)
  }
  const end = () => {
    settle()
    field.value = ''
    since = null
    key = null
  }
  return {
    /// `to` is the draft of the chat that opens, when it is known.
    begin(to = null) {
      if (over()) end()
      else if (to && to !== key) settle()
      if (to) key = to
      since = now()
    },
    /// Typing goes on, so the wait does.
    typed() { if (since != null) since = now() },
    isOpen: () => !over(),
    to: () => key,
    settle,
    end,
    take() {
      const text = over() && !key ? '' : field.value
      field.value = ''
      end()
      return text
    },
  }
}

/// Whether a key pressed on nothing starts text: a letter, a paste, or the
/// first key of an input method.
export function startsText({ key, ctrlKey, metaKey, altKey, altGraph = false, isComposing = false }) {
  if (isComposing || key === 'Process' || key === 'Dead' || key === 'Unidentified') return true
  if (altGraph) return [...key].length === 1
  if (ctrlKey || metaKey) return !altKey && key.toLowerCase() === 'v'
  return !altKey && [...key].length === 1
}

// ---- the page ----

// A real field out of sight, so a phone's keyboard stays open between two
// boxes, and an input method or a paste works there too.
const between = typeof document === 'undefined' ? { value: '' } : document.createElement('textarea')
const switching = createSwitch({ field: between, write: (key, text) => composerDrafts.write(key, (draft) => draft + text) })
let handing = false
let newLines = false
let limit = 0

const watch = () => {
  clearTimeout(limit)
  limit = setTimeout(() => {
    if (switching.isOpen()) return watch()
    switching.end()
    if (isBetween()) between.blur()
  }, LOADING_MS + 100)
}
const isBetween = () => document.activeElement === between
const goBetween = () => {
  if (!between.isConnected) document.body.append(between)
  between.focus({ preventScroll: true })
}

/// A chat is opening: what is typed until its box is there is kept for it.
export function beginSwitch(to = null) {
  switching.begin(to)
  watch()
}

/// The box being typed in is about to go, and its chat opens in its place.
/// `lines` is for a phone, whose Enter is a new line.
export function holdTyping(to, { lines = false } = {}) {
  beginSwitch(to)
  newLines = lines
  if (document.activeElement?.matches('.cv-box textarea')) goBetween()
}

export const isHolding = () => isBetween()

let last = { by: null, at: null }
if (typeof document !== 'undefined') {
  between.tabIndex = -1
  between.setAttribute('aria-label', 'Message')
  // 16px, or an iPhone zooms in on it.
  between.style.cssText = 'position:fixed;left:0;bottom:0;width:1px;height:1px;padding:0;border:0;opacity:0;pointer-events:none;resize:none;font-size:16px'
  between.addEventListener('input', () => { switching.typed(); watch() })
  between.addEventListener('blur', () => { if (!handing) switching.settle() })
  window.addEventListener('pagehide', switching.settle)
  document.addEventListener('pointerdown', ({ target }) => {
    last = { by: 'pointer', at: target }
    switching.settle()
  }, true)
  document.addEventListener('keydown', (event) => {
    // A shortcut is not a step in a list.
    if (!event.ctrlKey && !event.metaKey && !event.altKey) last = { by: 'keys', at: event.target }
    if (event.target === between) {
      // Nothing is sent before the chat is there.
      if (event.key === 'Enter' && !newLines && !event.shiftKey && !event.isComposing) event.preventDefault()
      return
    }
    if (!switching.isOpen() || !isAdrift(document.activeElement, document.body) || layerOpen()) return
    const { key, ctrlKey, metaKey, altKey, isComposing } = event
    if (!startsText({ key, ctrlKey, metaKey, altKey, isComposing, altGraph: event.getModifierState('AltGraph') })) return
    // The key itself then lands in the field, and is no shortcut.
    newLines = false
    goBetween()
    // Its box may be there already, on a phone that left it alone.
    for (const take of boxes.get(composerChatId(switching.to())) ?? []) take()
    event.stopPropagation()
  }, true)
}

const onScreen = (node) => Boolean(node && !node.closest('[inert]') && node.getClientRects().length)
const layerOpen = () => [...document.querySelectorAll(LAYER)].some(onScreen)
const selecting = () => Boolean(document.getSelection()?.toString())

/// The padding and the gaps in the row are part of the writing surface.
/// Match those two nodes only: controls, the textarea's native selection
/// and clicks bubbling out of a portal all have their own destinations.
export function focusComposerSpace({ currentTarget: box, target, defaultPrevented }) {
  const emptyRow = target.parentElement === box && target.matches('.cv-foot')
  if (defaultPrevented || (target !== box && !emptyRow) || selecting()) return
  box.querySelector(':scope > .cv-foot > textarea')?.focus({ preventScroll: true })
}

/// Whether the press that brought this pane to the front was inside it.
export const pressedIn = (view) => last.by === 'pointer' && Boolean(view?.contains(last.at))

/// Puts the cursor in `field` if the rule allows it, and says why not.
export function takeCursor(field, view) {
  if (!field || field.disabled || !onScreen(field)) return 'no-field'
  const active = document.activeElement
  if (active === field) {
    switching.end()
    return null
  }
  const stays = cursorStays({ active: active === between ? null : active, body: document.body, view, by: last.by, layer: layerOpen(), selecting: selecting() })
  if (stays) return stays
  // Moving on ends a word an input method is still composing, so read after.
  handing = true
  field.focus({ preventScroll: true })
  handing = false
  field.setSelectionRange(field.value.length, field.value.length)
  const typed = switching.take()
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

/// Whether the message box of `id` is on the page.
export const isHosted = (id) => boxes.has(id)

/// The page went to another view: to a chat, whose draft is `key`, or to one
/// that takes no message.
export function viewOpened(id, key) {
  if (!id) switching.end()
  else if (!isHosted(id)) beginSwitch(key)
}

/// A chat was opened that may be on screen already, where nothing new mounts.
export function cursorTo(chatId) {
  beginSwitch()
  requestAnimationFrame(() => {
    for (const take of boxes.get(chatId) ?? []) take()
  })
}
