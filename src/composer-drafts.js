import { isIOS } from './platform.js'

const PREFIX = 'openremote-draft:'
const PHONE_PREFIX = 'openremote-ios-draft:'

// What is written and not sent, as plain text. Attachments have their own store
// (attachments.js), and a message that was sent is no draft: outbox.js holds it.
export function createDraftStore(storage, { accountScoped = false } = {}) {
  let prefix = accountScoped ? null : PREFIX
  const values = new Map()
  const listeners = new Set()
  // iOS can discard the whole web view while the phone is in another app.
  // Restore only this account's text and erase it on sign-out or account switch.
  const setAccount = id => {
    if (!accountScoped) return
    const next = id ? `${PHONE_PREFIX}${encodeURIComponent(id)}:` : null
    try {
      for (let i = storage.length - 1; i >= 0; i--) {
        const key = storage.key(i)
        if (key?.startsWith(PHONE_PREFIX) && !(next && key.startsWith(next))) storage.removeItem(key)
      }
    } catch { /* Storage may be denied entirely. */ }
    if (next === prefix) return
    prefix = next
    values.clear()
    for (const listener of listeners) listener()
  }
  const read = key => {
    if (!values.has(key)) {
      let text = ''
      try { if (prefix) text = storage?.getItem(prefix + key) ?? '' } catch { /* Memory still works. */ }
      values.set(key, typeof text === 'string' ? text : '')
    }
    return values.get(key)
  }
  const write = (key, value) => {
    const text = typeof value === 'function' ? value(read(key)) : value
    if (typeof text !== 'string' || text === read(key)) return
    values.set(key, text)
    try {
      if (prefix && text) storage?.setItem(prefix + key, text)
      else if (prefix) storage?.removeItem(prefix + key)
    } catch { /* Quota or privacy settings must not stop typing. */ }
    for (const listener of listeners) listener()
  }
  // Every box with something in it, this page's or one before a reload.
  const keys = () => {
    const found = new Set([...values].filter(([, text]) => text).map(([key]) => key))
    try {
      for (let i = 0; prefix && i < storage.length; i++) {
        const key = storage.key(i)
        if (key?.startsWith(prefix) && !values.has(key.slice(prefix.length))) found.add(key.slice(prefix.length))
      }
    } catch { /* Memory still works. */ }
    return [...found]
  }
  return {
    read, write, keys, setAccount,
    // Words typed while a message was making its chat go on in that chat.
    move: (from, to) => {
      const rest = read(from)
      if (!rest || from === to) return
      const there = read(to)
      write(to, there ? `${there}\n\n${rest}` : rest)
      write(from, '')
    },
    subscribe: listener => { listeners.add(listener); return () => listeners.delete(listener) },
  }
}

let storage
try { storage = isIOS ? globalThis.localStorage : globalThis.sessionStorage } catch { /* Storage may be denied entirely. */ }
export const composerDrafts = createDraftStore(storage, { accountScoped: isIOS })
