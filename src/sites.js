// Sites that run on the user's other machines, opened on this computer. The
// daemon listens on this computer's own localhost for each and carries it to
// the machine (its features/sites). Which address here leads where is kept, so
// a tab that comes back after a restart finds its site again.

const KEPT = 'rma-sites'
const MOST = 24
/** A site is let go this long after its last tab closed, in case it is opened again. */
export const LET_GO_MS = 30_000
/** A page that asks for nothing would lose its site after half an hour. */
export const KEEP_MS = 10 * 60_000

const LOCAL = /^(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]|(?:[a-z0-9-]+\.)+localhost)$/i

/** The port of an address that means "this computer" to whoever wrote it, or null. */
export function localPort(address) {
  try {
    const url = new URL(address)
    if (!/^https?:$/.test(url.protocol) || !LOCAL.test(url.hostname)) return null
    return Number(url.port) || (url.protocol === 'https:' ? 443 : 80)
  } catch {
    return null
  }
}

/** The same page on this computer's `port`. A `shop.localhost` keeps its name, which the site may go by. */
export function addressHere(address, port) {
  const url = new URL(address)
  if (!url.hostname.toLowerCase().endsWith('.localhost')) url.hostname = 'localhost'
  url.port = String(port)
  return url.href
}

/** What is said when a site does not open. `code` is the daemon's. */
export function siteTrouble(error, { port, name }) {
  const code = error?.body?.code ?? error?.code
  if (code === 'silent') return { title: `Nothing answers on port ${port} on ${name}`, body: 'Is the site still running there?' }
  if (code === 'offline') return { title: `${name} does not answer`, body: `localhost:${port} runs there. Try again when it is online.` }
  if (code === 'too-old') return { title: `${name} needs a newer RMA`, body: 'Then its sites open here.', update: true }
  if (code === 'refused') return { title: `${name} does not let this device open its sites` }
  if (code === 'unknown') return { title: `${name} is no longer in your account` }
  if (code === 'too-many') return { title: 'Too many sites are open', body: 'Close the tab of one first.' }
  return { title: `localhost:${port} on ${name} did not open`, body: 'Try again.' }
}

const read = (storage) => {
  try {
    const kept = JSON.parse(storage?.getItem(KEPT) ?? '[]')
    return Array.isArray(kept) ? kept.filter((row) => row && typeof row.machine === 'string' && Number(row.port) && Number(row.at)) : []
  } catch {
    return []
  }
}

/**
 * `call(method, path, body)` is this computer's daemon. `tabs` has the built-in
 * browser's `addresses()` and `subscribe(listener)`: a site stays open while a
 * tab shows it.
 */
export function createSites({ call, tabs, storage = globalThis.localStorage, setTimer = setTimeout, clearTimer = clearTimeout, setBeat = setInterval }) {
  let places = read(storage)
  let watching = false
  // Sites a tab showed: `at` to the daemon's id, and to the clock that lets go.
  const shown = new Map()
  const leaving = new Map()
  const ids = new Map()

  const keep = ({ id, machine, port, at }) => {
    ids.set(at, id)
    places = [{ machine, port, at }, ...places.filter((row) => row.at !== at)].slice(0, MOST)
    try { storage?.setItem(KEPT, JSON.stringify(places)) } catch { /* it still works in this window */ }
  }
  const placeAt = (address) => {
    const port = localPort(address)
    return port ? places.find((row) => row.at === port) ?? null : null
  }

  function look() {
    const now = new Set(tabs.addresses().map((address) => placeAt(address)?.at).filter(Boolean))
    for (const at of now) {
      shown.set(at, true)
      clearTimer(leaving.get(at))
      leaving.delete(at)
    }
    for (const at of shown.keys()) {
      if (now.has(at) || leaving.has(at)) continue
      leaving.set(at, setTimer(() => {
        leaving.delete(at)
        shown.delete(at)
        const id = ids.get(at)
        ids.delete(at)
        if (id) Promise.resolve(call('DELETE', `/sites/${id}`)).catch(() => {})
      }, LET_GO_MS))
    }
  }
  function watch() {
    if (watching) return
    watching = true
    tabs.subscribe(look)
    setBeat(() => {
      for (const at of shown.keys()) {
        if (!leaving.has(at)) again(places.find((row) => row.at === at))
      }
    }, KEEP_MS)
  }
  async function again(place) {
    if (!place) return
    try {
      keep(await call('POST', '/sites', place))
    } catch {
      // The page itself says that nothing answers.
    }
  }

  return {
    /** The address here of a page on `machine`. `moved` when its port was in use on this computer. */
    async open(machine, address) {
      const port = localPort(address)
      const site = await call('POST', '/sites', { machine, port })
      keep(site)
      watch()
      return { address: addressHere(address, site.at), moved: site.at !== port, port }
    },
    /** Before a tab goes to `address`: if that was a site, it is open again. */
    async ready(address) {
      const place = placeAt(address)
      if (!place) return
      watch()
      await again(place)
      look()
    },
  }
}
