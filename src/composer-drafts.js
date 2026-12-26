import { isIOS } from './platform.js'

const PREFIX = 'openremote-draft:'
const PHONE_PREFIX = 'openremote-ios-draft:'

// Plain text only. Attachments retain their separate ownership and lifecycle.
export function createDraftStore(storage, { accountScoped = false } = {}) {
  let prefix = accountScoped ? null : PREFIX
  let accountSession = 0
  const values = new Map()
  const revisions = new Map()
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
    accountSession++
    values.clear()
    revisions.clear()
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
    revisions.set(key, (revisions.get(key) ?? 0) + 1)
    try {
      if (prefix && text) storage?.setItem(prefix + key, text)
      else if (prefix) storage?.removeItem(prefix + key)
    } catch { /* Quota or privacy settings must not stop typing. */ }
    for (const listener of listeners) listener()
  }
  return {
    read, write, setAccount,
    snapshot: key => ({ text: read(key), revision: revisions.get(key) ?? 0, accountSession }),
    acknowledge: (key, sent) => {
      if (accountSession !== sent.accountSession) return
      const now = read(key)
      if (now === sent.text && (revisions.get(key) ?? 0) === sent.revision) return write(key, '')
      // Typed on while it was being sent: what went out must not go again.
      const more = sent.text && now.startsWith(sent.text) ? now.slice(sent.text.length) : ''
      if (/^\s/.test(more) && more.trim()) write(key, more.trimStart())
    },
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
