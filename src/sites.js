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

/** What is said when a site does not open, and what Machines can do about it. `code` is the daemon's. */
export function siteTrouble(error, { port, name }) {
  const code = error?.body?.code ?? error?.code
  if (code === 'silent') return { title: `Nothing answers on port ${port} on ${name}`, body: 'Is the site still running there?' }
  if (code === 'offline') return { title: `${name} does not answer`, body: `localhost:${port} runs there. Try again when it is online.` }
  if (code === 'cut-off') return { title: 'This device is not connected to your machines', body: `localhost:${port} runs on ${name}. Try again when you are online.` }
  if (code === 'key-changed') return { title: `${name} has a new key`, body: 'Nothing connects to it until that is settled.', machines: 'Look at it in Machines' }
  if (code === 'too-old') return { title: `${name} needs a newer RMA`, body: 'Then its sites open here.', machines: 'Update it in Machines' }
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
 * browser's `open()`, each `{ key, url }`, and `subscribe(listener)`: a site
 * stays open as long as a tab that showed it, wherever that tab went meanwhile
 * (a sign-in, for one, comes back to it).
 */
export function createSites({ call, tabs, storage = globalThis.localStorage, setTimer = setTimeout, clearTimer = clearTimeout, setBeat = setInterval }) {
  let places = read(storage)
  let watching = false
  // By the port here: the tabs that showed it, the clock that lets go, and the
  // daemon's id. A site opened in another browser is not ours to close: the
  // daemon does when nobody uses it.
  const shown = new Map()
  const leaving = new Map()
  const ids = new Map()
  const outside = new Set()

  const store = () => { try { storage?.setItem(KEPT, JSON.stringify(places)) } catch { /* it still works in this window */ } }
  const keep = ({ id, machine, port, at }) => {
    ids.set(at, id)
    places = [{ machine, port, at }, ...places.filter((row) => row.at !== at)].slice(0, MOST)
    store()
  }
  const placeAt = (address) => {
    const port = localPort(address)
    return port ? places.find((row) => row.at === port) ?? null : null
  }

  const stay = (at) => { clearTimer(leaving.get(at)); leaving.delete(at) }
  function look() {
    const open = tabs.open()
    for (const { key, url } of open) {
      const at = placeAt(url)?.at
      if (!at) continue
      if (!shown.has(at)) shown.set(at, new Set())
      shown.get(at).add(key)
      stay(at)
    }
    const there = new Set(open.map(({ key }) => key))
    for (const [at, by] of shown) {
      for (const key of by) if (!there.has(key)) by.delete(key)
      if (by.size || outside.has(at) || leaving.has(at)) continue
      leaving.set(at, setTimer(() => { leaving.delete(at); void close(at) }, LET_GO_MS))
    }
  }
  async function close(at) {
    const id = ids.get(at)
    shown.delete(at)
    ids.delete(at)
    outside.delete(at)
    if (id) await Promise.resolve(call('DELETE', `/sites/${id}`)).catch(() => {})
  }
  function watch() {
    if (watching) return
    watching = true
    tabs.subscribe(look)
    setBeat(() => {
      const now = new Set(tabs.open().map(({ url }) => placeAt(url)?.at))
      for (const at of shown.keys()) if (now.has(at)) void again(places.find((row) => row.at === at))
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
    /**
     * The address here of a page on `machine`. `moved` when its port was in use
     * on this computer. `elsewhere`: it is shown in another browser.
     */
    async open(machine, address, { elsewhere = false } = {}) {
      const port = localPort(address)
      const before = places.find((row) => row.machine === machine && row.port === port)
      if (before) stay(before.at)
      const site = await call('POST', '/sites', { machine, port })
      keep(site)
      stay(site.at)
      if (elsewhere) outside.add(site.at)
      watch()
      return { address: addressHere(address, site.at), moved: site.at !== port, port }
    },
    /** Before a page of this computer itself opens: a machine's site gives it back its port. */
    async giveBack(address) {
      const place = placeAt(address)
      if (!place) return
      try {
        const { sites } = await call('GET', '/sites')
        const open = sites.find((site) => site.at === place.at)
        if (open) ids.set(place.at, open.id)
      } catch { return }
      stay(place.at)
      await close(place.at)
      places = places.filter((row) => row !== place)
      store()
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
