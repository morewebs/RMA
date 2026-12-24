// What each machine answered about its connections, kept once per machine.
// It holds no React, so the rules that matter (a failure is never an empty
// list, a late answer never replaces a newer one) are tested directly.

import { consoleError, errorCopy } from '../error-copy.js'

export const NEEDS_NEWER_RMA = 'needs_newer_rma'

const EMPTY = Object.freeze({ connections: null, chatgptSharing: null, error: null })

/// The `/connections` answer, checked. A reply without a list is a failed read,
/// not a machine with nothing connected.
export function readConnections(answer) {
  if (!Array.isArray(answer?.connections)) {
    throw consoleError('This machine did not return its models')
  }
  const sharing = answer.chatgpt_sharing
  return {
    connections: answer.connections,
    // Only an explicit yes counts: without one the App switches stay closed.
    chatgptSharing: { on: sharing?.on === true, reason: sharing?.reason ?? null },
  }
}

/// A machine on an older RMA has no such route. Its bare 404 would read as
/// "not found", which tells the person nothing they can act on.
export function connectionsFailure(err) {
  if (err?.status !== 404 && err?.status !== 405) return err
  const error = consoleError('Update RMA on this machine to use Models')
  error.code = NEEDS_NEWER_RMA
  return error
}

/// The failure in words. An old RMA is a plain instruction, not an error to quote.
export function connectionsProblem(err) {
  return err?.code === NEEDS_NEWER_RMA ? 'Update RMA on this machine to use Models.' : errorCopy(err)
}

export function createConnectionsCache(publish = () => {}) {
  let entries = {}
  const asks = new Map()
  const inFlight = new Map()

  const write = (key, entry) => {
    entries = { ...entries, [key]: entry }
    publish(entries)
  }

  // `read` resolves with the raw answer. The newest ask for a machine is the
  // one that lands; an older one still resolves for whoever awaited it.
  const refresh = (key, read) => {
    const ask = Symbol(key)
    asks.set(key, ask)
    const promise = (async () => {
      try {
        const next = readConnections(await Promise.resolve().then(read))
        if (asks.get(key) === ask) write(key, { ...next, error: null })
        return next.connections
      } catch (err) {
        const error = connectionsFailure(err)
        // The last good list stays beside the error: a dropped poll must not
        // empty a picker, and the view still has the failure to show.
        if (asks.get(key) === ask) write(key, { ...(entries[key] ?? EMPTY), error })
        throw error
      } finally {
        if (inFlight.get(key) === promise) inFlight.delete(key)
      }
    })()
    inFlight.set(key, promise)
    return promise
  }

  return {
    entry: (key) => entries[key] ?? EMPTY,
    refresh,
    /// The cached list, or one read shared by everyone who asks meanwhile.
    get(key, read) {
      const entry = entries[key]
      if (entry?.connections && !entry.error) return Promise.resolve(entry.connections)
      return inFlight.get(key) ?? refresh(key, read)
    },
    /// The machine says its connections changed. Only a list somebody asked for
    /// is read again; a failure is kept beside it, as with any read.
    changed(key, read) {
      if (entries[key]?.connections) refresh(key, read).catch(() => {})
    },
    /// Put one saved connection in place without waiting for a read. A read
    /// already on its way described the machine before this, so it is dropped.
    apply(key, connection) {
      const list = entries[key]?.connections
      if (!list || !connection?.id) return
      asks.set(key, Symbol(key))
      inFlight.delete(key)
      const known = list.some((entry) => entry.id === connection.id)
      write(key, {
        ...entries[key],
        connections: known
          ? list.map((entry) => entry.id === connection.id ? connection : entry)
          : [...list, connection],
      })
    },
    clear() {
      asks.clear()
      inFlight.clear()
      entries = {}
      publish(entries)
    },
  }
}
