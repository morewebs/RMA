// The terminals of one machine, as this console knows them. One that is being
// opened has a tab already, and one that is closed stays open over there for a
// moment, so that it can be brought back.

import { isAway, tooOld } from '../files/client.js'

const LOOK_MS = 5000
export const UNDO_MS = 6000

export function createTerminals({ client, later = setTimeout, cancel = clearTimeout, makeKey = () => globalThis.crypto.randomUUID() }) {
  let ask = client
  // `seen` counts the times the machine answered.
  let state = Object.freeze({ phase: 'loading', seen: 0, tabs: Object.freeze([]), shells: Object.freeze([]) })
  const listeners = new Set()
  const closing = new Map()
  // Closed here while their machine was away: they end once it answers.
  const late = new Set()
  const opening = new Map()
  let looking = null
  let watchers = 0
  let timer = null
  let forgotten = false

  const set = (patch) => {
    state = Object.freeze({ ...state, ...patch })
    for (const listener of listeners) listener()
  }
  const setTabs = (change) => set({ tabs: Object.freeze(change(state.tabs)) })
  const find = (key) => state.tabs.find((tab) => tab.key === key)
  const patch = (key, more) => {
    const tab = find(key)
    if (!tab || Object.entries(more).every(([name, value]) => Object.is(tab[name], value))) return
    setTabs((tabs) => tabs.map((each) => (each.key === key ? Object.freeze({ ...each, ...more }) : each)))
  }
  const facts = ({ title, shell, folder, ended, busy }) => ({ title, shell, folder, ended: ended ?? null, busy: busy ?? null })

  function refresh() {
    looking ??= (async () => {
      const before = new Set(state.tabs.map((tab) => tab.id))
      try {
        const { terminals, shells } = await ask.list()
        if (forgotten) return
        const there = new Map(terminals.map((view) => [view.id, view]))
        // One opened while this was on its way is not in the answer, and the one
        // on screen says itself that it is gone.
        const kept = state.tabs.filter((tab) => !tab.id || there.has(tab.id) || !before.has(tab.id) || tab.shown)
        const known = new Set([...kept.map((tab) => tab.id), ...closing.keys(), ...late])
        const tabs = [
          ...kept.map((tab) => (there.has(tab.id) ? Object.freeze({ ...tab, ...facts(there.get(tab.id)) }) : tab)),
          // One that ended well is over: nobody needs to see it.
          ...terminals.filter((view) => !known.has(view.id) && !(view.ended === 0)).map((view) => Object.freeze({ key: view.id, id: view.id, ...facts(view) })),
        ]
        set({ phase: 'ready', seen: state.seen + 1, tabs: Object.freeze(tabs), shells: Object.freeze(shells) })
        for (const id of late) if (there.has(id)) void end(id); else late.delete(id)
      } catch (err) {
        if (forgotten) return
        if (tooOld(err)) set({ phase: 'old' })
        else if (state.phase === 'loading' || isAway(err)) set({ phase: state.phase === 'ready' ? 'ready' : 'away' })
      } finally { looking = null }
    })()
    return looking
  }
  const look = () => {
    cancel(timer)
    timer = watchers || late.size ? later(() => { void refresh().finally(look) }, LOOK_MS) : null
  }

  const end = (id) => {
    const held = closing.get(id)
    if (held) cancel(held.timer)
    closing.delete(id)
    return ask.close(id).then(() => { late.delete(id) }, (err) => {
      if (forgotten || !isAway(err)) { late.delete(id); return }
      late.add(id)
      if (!timer) look()
    })
  }

  return {
    get: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    /** The connection to a machine is made anew after a sign-in or a reconnect. */
    use(next) { ask = next },
    refresh,
    watch() {
      watchers += 1
      void refresh().finally(look)
      return () => { watchers -= 1; if (!watchers) look() }
    },
    /**
     * A tab for a terminal that starts once its screen knows how large it is.
     * `or` is the folder to take when a guessed one is not there.
     */
    add({ folder = null, shell = null, or } = {}) {
      const tab = Object.freeze({ key: makeKey(), id: null, folder, asked: { folder, shell }, or, title: null, shell: state.shells.find((each) => each.id === shell)?.name ?? state.shells[0]?.name ?? null, ended: null, busy: null })
      setTabs((tabs) => [...tabs, tab])
      return tab.key
    },
    /** Starts the one behind a tab, once however often it is asked. */
    start(key, size) {
      if (opening.has(key)) return opening.get(key)
      const tab = find(key)
      const guess = tab.or !== undefined && tab.or !== tab.asked.folder
      const started = ask.open({ ...tab.asked, ...size }).catch((err) => {
        if (!guess || err?.code !== 'missing') throw err
        return ask.open({ ...tab.asked, folder: tab.or, ...size })
      }).then((view) => {
        if (!find(key)) { void ask.close(view.id).catch(() => {}); return null }
        patch(key, { id: view.id, ...facts(view) })
        return view
      })
      opening.set(key, started)
      started.catch(() => {}).finally(() => opening.delete(key))
      return started
    },
    patch,
    /**
     * Takes a tab away. A shell at rest ends with it. One with a program in it,
     * or that cannot say, ends a little later: `undo(bringBack, { away })` hears of it.
     */
    async close(key, undo) {
      const tab = find(key)
      if (!tab) return
      const at = state.tabs.indexOf(tab)
      setTabs((tabs) => tabs.filter((each) => each !== tab))
      if (!tab.id) return
      if (tab.ended !== null) return void end(tab.id)
      closing.set(tab.id, { timer: later(() => void end(tab.id), UNDO_MS) })
      let away = false
      const now = await ask.list().then(({ terminals }) => terminals.find((view) => view.id === tab.id), () => { away = true; return tab })
      if (!closing.has(tab.id)) return
      if (!now || now.ended != null || (now.busy === false && !away)) return void end(tab.id)
      undo?.(() => {
        const held = closing.get(tab.id)
        if (!held) return false
        cancel(held.timer)
        closing.delete(tab.id)
        setTabs((tabs) => tabs.toSpliced(Math.min(at, tabs.length), 0, tab))
        return true
      }, { away })
    },
    /** The window goes, and with it the way back. */
    settle() { for (const id of [...closing.keys()]) void end(id) },
    forget() {
      forgotten = true
      cancel(timer)
      for (const { timer: each } of closing.values()) cancel(each)
      closing.clear()
      late.clear()
    },
  }
}
