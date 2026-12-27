// The devices that joined the account since this console last looked at them.
// A join is news once, so it is announced once (CloudNotices.jsx). After that
// it is a fact about the account, and Machines is where those are read: it
// lists them first, and looking there is all it takes to be done with them.

import { useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { newDevices, signedIn } from './cloud.js'

const KEYS = { known: 'openremote-known-devices', told: 'openremote-told-devices' }
const EMPTY = Object.freeze([])

export function createDeviceNews(storage = () => globalThis.localStorage) {
  const lists = new Map()
  const listeners = new Set()

  function read(kind, account) {
    if (!account) return null
    const key = `${KEYS[kind]}:${account}`
    if (!lists.has(key)) {
      let saved = null
      try {
        saved = JSON.parse(storage().getItem(key) ?? 'null')
      } catch {
        /* storage unavailable, or not a list */
      }
      lists.set(key, Array.isArray(saved) ? saved : null)
    }
    return lists.get(key)
  }

  function add(kind, account, ids) {
    const before = read(kind, account)
    const next = [...new Set([...(before ?? EMPTY), ...ids])]
    if (!account || (before && next.length === before.length)) return
    const key = `${KEYS[kind]}:${account}`
    lists.set(key, next)
    try {
      storage().setItem(key, JSON.stringify(next))
    } catch {
      /* it holds for as long as this window is open */
    }
    for (const listener of [...listeners]) listener()
  }

  return {
    known: (account) => read('known', account),
    /** The first look at an account is the baseline: nothing is new yet. */
    start: (account, devices) => { if (!read('known', account)) add('known', account, devices.map(({ id }) => id)) },
    see: (account, ids) => add('known', account, ids),
    /** Those of `ids` nobody was told about yet. They count as told from here on. */
    tell(account, ids) {
      const told = new Set(read('told', account) ?? EMPTY)
      const news = ids.filter((id) => !told.has(id))
      if (news.length) add('told', account, news)
      return news
    },
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

export const deviceNews = createDeviceNews()

/** What a join is called, for one device or for several at once. */
export function joinedWords(devices) {
  return devices.length === 1
    ? { title: `${devices[0].name || 'A new device'} joined your account`, body: 'If it isn’t yours, you can remove it.' }
    : { title: `${devices.length} devices joined your account`, body: 'If one isn’t yours, you can remove it.' }
}

/** The devices this console has not looked at, and the account they joined. */
export function useNewDevices({ cloud, devices, thisDevice } = {}) {
  const account = signedIn(cloud) && thisDevice ? cloud.account?.id ?? null : null
  const read = () => deviceNews.known(account)
  const known = useSyncExternalStore(deviceNews.subscribe, read, read)
  const fresh = useMemo(() => {
    const found = newDevices(devices, known, thisDevice)
    return found.length ? found : EMPTY
  }, [devices, known, thisDevice])
  return { account, fresh }
}

/**
 * The ids that are new to a page listing the devices. Being listed is what
 * settles them, so the count on the way in goes at once; here they stay new
 * for as long as the page is open.
 */
export function useJoined(source) {
  const { account, fresh } = useNewDevices(source)
  const [joined, setJoined] = useState(() => new Set())
  useEffect(() => {
    if (!fresh.length) return
    const ids = fresh.map(({ id }) => id)
    setJoined((before) => new Set([...before, ...ids]))
    deviceNews.see(account, ids)
  }, [account, fresh])
  return joined
}

export const joinedLine = (count) =>
  `${count === 1 ? '1 device' : `${count} devices`} joined since you last looked. If one isn’t yours, open it and remove it.`
