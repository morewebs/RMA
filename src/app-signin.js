import { hasTauri, openExternal } from './platform.js'

export async function openAppSignInPage(address) {
  if (hasTauri) return openExternal(address)
  // Passing "noopener" to window.open returns null even on success. A blank
  // tab lets us distinguish popup blocking, then detach it before navigating.
  const tab = window.open('about:blank', '_blank')
  if (!tab) return false
  try {
    tab.opener = null
    tab.location.replace(address)
    return true
  } catch (error) {
    tab.close()
    throw error
  }
}

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

// Desktop and web both need the first view and every later beat. Read
// sequentially so a slow request can't deliver a stale view after completion.
export function relayAppSignIn(api, appId, { method, onBeat, onSettled, wait = delay } = {}) {
  const controller = new AbortController()
  const { signal } = controller
  let runId
  let finished = false
  let stopRequest
  const stop = async () => {
    if (!runId || finished) return
    stopRequest ??= api.stopSignIn(appId, { runId }).catch((error) => {
      stopRequest = null
      throw error
    })
    await stopRequest
  }
  const promise = (async () => {
    let response
    try {
      response = await api.startSignIn(appId, { method })
    } catch (error) {
      // A Codex conflict may belong to another console or a named account.
      if (signal.aborted || appId === 'codex' || error?.status !== 409) throw error
      await api.stopSignIn(appId)
      await wait(400)
      if (signal.aborted) return
      response = await api.startSignIn(appId, { method })
    }

    let view = response?.result ?? response
    runId = view?.run_id
    finished = Boolean(view?.done)
    if (signal.aborted) {
      await stop().catch(() => {})
      return
    }
    let misses = 0
    while (!signal.aborted) {
      if (view) {
        if (runId && view.run_id !== runId) throw new Error('This sign-in attempt is no longer current.')
        finished = Boolean(view.done)
        onBeat?.(view)
        if (finished) {
          await onSettled?.()
          return view
        }
      }
      await wait(800)
      if (signal.aborted) return
      try {
        view = await api.signInView(appId, signal)
        misses = 0
      } catch (error) {
        if (signal.aborted) return
        if (++misses >= 40) throw error
        view = null
      }
    }
  })()
  return {
    promise,
    stop,
    cancel() {
      controller.abort()
      stop().catch(() => {})
    },
  }
}
