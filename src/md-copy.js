// The copy button on a code block. markdown.js draws the button inside an HTML
// string, so one handler on the surface that shows the string serves them all.

import { t } from './i18n/index.js'

export const COPIED_MS = 1500

const timers = new WeakMap()
let region = null

// One polite region for the whole page: the button's new name alone is not
// read out by every screen reader.
function announceInPage(words) {
  if (typeof document === 'undefined') return
  if (!region?.isConnected) {
    region = document.createElement('div')
    region.className = 'md-copy-said'
    region.setAttribute('role', 'status')
    document.body.append(region)
  }
  region.textContent = ''
  setTimeout(() => { region.textContent = words }, 0)
}

async function write(text, clipboard, doc) {
  try {
    await clipboard.writeText(text)
    return true
  } catch {
    // No clipboard API, or no permission: the older way, through a hidden field.
    if (!doc) return false
    const focused = doc.activeElement
    const area = doc.createElement('textarea')
    area.value = text
    area.style.position = 'fixed'
    area.style.opacity = '0'
    doc.body.append(area)
    area.select()
    const done = doc.execCommand('copy')
    area.remove()
    focused?.focus?.({ preventScroll: true })
    return done
  }
}

function mark(button, copied) {
  const words = copied ? t('Copied') : t('Copy code')
  if (copied) button.dataset.copied = 'true'
  else delete button.dataset.copied
  button.setAttribute('aria-label', words)
  button.title = words
}

export async function copyCode(button, {
  clipboard = globalThis.navigator?.clipboard,
  doc = globalThis.document,
  announce = announceInPage,
} = {}) {
  const code = button.parentElement?.querySelector('pre code')?.textContent
  if (code == null || !await write(code, clipboard, doc)) return false
  mark(button, true)
  announce(t('Copied'))
  clearTimeout(timers.get(button))
  timers.set(button, setTimeout(() => mark(button, false), COPIED_MS))
  return true
}

export function handleCodeCopy(event) {
  const button = event.target?.closest?.('[data-md-copy]')
  return button ? copyCode(button) : null
}
