// The sidebar already reads the first range to name each synced chat. Keep a
// small, in-memory cache of those pages and let opening a chat join the read.
// Later ranges remain owned by the open chat's poller.
export function createChatPageCache(limit = 12) {
  const pages = new Map()
  const pending = new Map()
  const keyFor = (executor, id) => JSON.stringify([executor, id])

  function read(executor, id, load, { warm = false } = {}) {
    const key = keyFor(executor, id)
    if (pages.has(key)) {
      const page = pages.get(key)
      if (!warm) pages.delete(key)
      return Promise.resolve(page)
    }
    const active = pending.get(key)
    if (active) {
      if (!warm) active.retain = false
      return active.promise
    }
    const request = { retain: warm }
    request.promise = Promise.resolve().then(load).then((page) => {
      // An empty page has no cursor. Do not reuse it as an initial answer.
      if (request.retain && page?.events?.length) {
        pages.set(key, page)
        if (pages.size > limit) pages.delete(pages.keys().next().value)
      }
      return page
    }).finally(() => {
      if (pending.get(key) === request) pending.delete(key)
    })
    pending.set(key, request)
    return request.promise
  }

  function drop(executor, id) {
    const key = keyFor(executor, id)
    const request = pending.get(key)
    if (request) request.retain = false
    pending.delete(key)
    pages.delete(key)
  }

  return { read, drop }
}
