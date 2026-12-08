// Reading a model catalog that may fail to load. A failed read is not an App
// with no models: it is reported, and asked again after a wait, until it
// answers or the view that asked moves on. An empty list is a real answer and
// is handed over like any other.

// The waits before each new ask: short at first, for an App still starting,
// then holding at the last one for a machine that stays unreachable.
export const CATALOG_RETRY_MS = [1000, 2000, 4000, 8000, 15000]

// `fetch` returns a promise of the list. `onList` gets the list once it
// loads; `onFail` gets each failure (the read keeps going). The returned
// function stops the read: no further ask, and no answer still in flight is
// handed over. `schedule` and `cancel` are injectable for the tests.
export function readCatalog(
  fetch,
  { onList, onFail = null, delays = CATALOG_RETRY_MS, schedule = setTimeout, cancel = clearTimeout },
) {
  let stopped = false
  let timer = null
  let attempt = 0
  const ask = () => {
    timer = null
    Promise.resolve()
      .then(fetch)
      .then(
        (list) => {
          if (!stopped) onList(list ?? [])
        },
        (error) => {
          if (stopped) return
          onFail?.(error)
          if (stopped) return
          const wait = delays[Math.min(attempt, delays.length - 1)]
          attempt += 1
          timer = schedule(ask, wait)
        },
      )
  }
  ask()
  return () => {
    stopped = true
    if (timer != null) cancel(timer)
    timer = null
  }
}
