import { useEffect, useRef } from 'react'
import { connectionOf } from './models/model-sections.js'

// An App takes seconds to start. The daemon starts it as soon as the user is
// clearly about to need it - a new chat's when its App is chosen, a stopped
// chat's when they write in it - so the message finds it ready. Nothing here
// is shown and nothing waits for it: a chat with no App ready starts its own.

/// The daemon keeps an unused App for five minutes; asking again keeps it on.
export const ASK_AGAIN_MS = 60_000
/// The pickers settle one after another; one App is started for where they end.
const SETTLE_MS = 300

/// What starts a new chat's App early: the words `createChat` will send for
/// it, or null while they can still change by themselves, and where the App
/// can't be started ahead (another computer, a worktree, a Bot, a plan).
export function earlyChat({
  ready, here, pending, worktree, bot, plan, app, workspace, model, fast, effort, permissionMode,
  start, accountId, target, synced,
}) {
  if (!ready || !here || pending || worktree || bot || plan || !app || !start) return null
  return {
    harness: app,
    workspace,
    model: model ?? undefined,
    fast: fast || undefined,
    effort: effort ?? undefined,
    permissionMode: permissionMode ?? undefined,
    endpointId: start.source ?? null,
    appAccountId: connectionOf(start.source) ? null : accountId ?? null,
    deviceId: target ?? null,
    synced: Boolean(synced),
  }
}

/// Where a new chat starts, once that is known. The machine's list of
/// connections may still be on its way; an account's chat needs none.
export function earlySource({ accountId, source, connections, start }) {
  if (accountId) return { source: connectionOf(source) ?? undefined }
  return connections ? start(connections) : null
}

/// Runs `ask` when it was not asked lately for the same thing.
export function askNowAndThen(now = Date.now) {
  let last = null
  return (key, ask) => {
    if (last && last.key === key && now() - last.at < ASK_AGAIN_MS) return false
    last = { key, at: now() }
    ask()
    return true
  }
}

/// Keeps the App of the chat on screen ready. `text` only says that the user
/// is still here.
export function useEarlyChat(api, chat, text) {
  const asks = useRef(null)
  asks.current ??= askNowAndThen()
  const key = chat ? JSON.stringify(chat) : null
  useEffect(() => {
    if (!key || !api?.startEarly) return undefined
    const timer = setTimeout(() => {
      asks.current(key, () => api.startEarly(JSON.parse(key)).catch(() => {}))
    }, SETTLE_MS)
    return () => clearTimeout(timer)
  }, [api, key, text])
}

/// For a chat's composer: call it as the user writes. It starts a stopped
/// chat's App, and keeps one that started this way up while they go on.
export function useEarlyWake(chat, stopped, wake) {
  const asks = useRef(null)
  asks.current ??= askNowAndThen()
  const woken = useRef(null)
  return () => {
    if (!stopped && woken.current !== chat) return
    woken.current = chat
    asks.current(chat, () => Promise.resolve(wake?.(chat)).catch(() => {}))
  }
}
