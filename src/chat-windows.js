// Standalone pop-out conversation windows: query parsing, desktop support
// checks, and thin Tauri IPC wrappers shared by the main window and every
// popped-out conversation window.

import { hasTauri, isMobile } from './platform.js'

/**
 * Parse a standalone conversation window query string (`?window=chat&chatId=...`).
 * Returns `{ chatId }` when valid, else `null`.
 */
export function parsePopoutQuery(search) {
  if (typeof search !== 'string' || !search) return null
  const params = new URLSearchParams(search)
  if (params.get('window') !== 'chat') return null
  const chatId = (params.get('chatId') ?? '').trim()
  if (!chatId) return null
  return { chatId }
}

/** Current window's pop-out target, or null in the main window. */
export function popoutChatTarget(search) {
  const raw = search ?? (typeof window === 'undefined' ? '' : window.location.search)
  return parsePopoutQuery(raw)
}

/** True when running inside a popped-out conversation window. */
export function isPopoutChatWindow(search) {
  return popoutChatTarget(search) !== null
}

/** Pop-out windows are a native desktop Tauri feature. */
export function canPopOutChat({ tauri = hasTauri, mobile = isMobile, web = false, paired = false } = {}) {
  return Boolean(tauri && !mobile && !web && !paired)
}

/** Clean single-line title for a pop-out window's taskbar label and header. */
export function popoutWindowTitle(title) {
  const clean = String(title ?? '').replace(/[\r\n\t]+/g, ' ').trim()
  return clean || 'New chat'
}

async function callShell(command, args = {}) {
  if (!hasTauri) return null
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args)
}

function listenShell(eventName, handler) {
  if (!hasTauri) return () => {}
  let disposed = false
  let unlisten = null
  import('@tauri-apps/api/event')
    .then(({ listen }) => listen(eventName, (event) => handler(event.payload)))
    .then((fn) => {
      if (disposed) fn()
      else unlisten = fn
    })
    .catch(() => {})
  return () => {
    disposed = true
    unlisten?.()
  }
}

export async function openChatWindow(chatId, { title = null } = {}) {
  if (!canPopOutChat() || !chatId) return null
  return callShell('chat_window_open', { chatId, title })
}

export async function setChatWindowPin(pinned) {
  if (!hasTauri || isMobile) return Boolean(pinned)
  const answer = await callShell('chat_window_set_pin', { pinned: Boolean(pinned) })
  return Boolean(answer)
}

export async function getChatWindowState() {
  if (!hasTauri || isMobile) return null
  return callShell('chat_window_state')
}

export async function updateChatWindow({ chatId = null, title = null } = {}) {
  if (!hasTauri || isMobile) return null
  return callShell('chat_window_update', { chatId, title })
}

export async function dockChatWindow(chatId = null) {
  if (!hasTauri || isMobile) return null
  return callShell('chat_window_dock', { chatId })
}

export async function showMainWindow() {
  if (!hasTauri || isMobile) return null
  return callShell('chat_window_show_main')
}

export async function forwardChatWindowAction(kind, payload = {}) {
  if (!hasTauri || isMobile) return null
  return callShell('chat_window_forward_action', { kind, payload })
}

export function listenChatWindowList(onChange) {
  return listenShell('chat-window:list', (payload) => {
    const ids = Array.isArray(payload?.chatIds) ? payload.chatIds : []
    onChange(ids)
  })
}

export function listenFocusInMain(onFocus) {
  return listenShell('chat-window:focus-in-main', (payload) => {
    const chatId = typeof payload?.chatId === 'string' ? payload.chatId.trim() : ''
    if (chatId) onFocus(chatId)
  })
}

export function listenForwardedAction(onAction) {
  return listenShell('chat-window:forward-action', (payload) => {
    if (payload && typeof payload.kind === 'string') {
      onAction(payload.kind, payload.payload ?? {})
    }
  })
}
