// The marks plugin Apps bring themselves (`icon_data_url` on a capabilities
// row), remembered per machine as capabilities are read, so every place that
// draws an App's mark can find it. They are only ever drawn as images, never
// as inline markup, so nothing inside an SVG can run.

import { useSyncExternalStore } from 'react'
import { BUILT_IN_APPS } from './harness-names.js'

const BUILT_IN = new Set(BUILT_IN_APPS)
const IMAGE = /^data:image\/(svg\+xml|png);base64,/

// source -> { remote, icons: Map<id, data URL> }
const sources = new Map()
const listeners = new Set()

export function rememberHarnessIcons(source, harnesses, { remote = false } = {}) {
  if (!Array.isArray(harnesses)) return
  const icons = new Map(harnesses
    .filter((h) => typeof h?.icon_data_url === 'string' && IMAGE.test(h.icon_data_url))
    .map((h) => [h.id, h.icon_data_url]))
  const before = sources.get(source)?.icons
  // Capabilities are read often: say nothing when nothing changed.
  const same = (before?.size ?? 0) === icons.size && [...icons].every(([id, url]) => before?.get(id) === url)
  if (same) return
  sources.set(source, { remote, icons })
  for (const listener of listeners) listener()
}

/** The icon for an App id, this computer's copy first; null when none has one. */
export function harnessIcon(id) {
  let elsewhere = null
  for (const { remote, icons } of sources.values()) {
    const icon = icons.get(id)
    if (!icon) continue
    if (!remote) return icon
    elsewhere ??= icon
  }
  return elsewhere
}

function subscribe(listener) {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export function useHarnessIcon(id) {
  const read = () => (id && !BUILT_IN.has(id) ? harnessIcon(id) : null)
  return useSyncExternalStore(subscribe, read, read)
}

// How long a machine that did not answer is left alone before it is asked again.
export const APP_ICON_RETRY_MS = 60 * 1000

/**
 * Asks each wanted machine for its capabilities, which remembers its App
 * marks. `asked` carries over between calls: a machine that answered is done,
 * one that did not is tried again later, and one that goes offline is asked
 * afresh when it returns.
 */
export function askForAppIcons({ wanted, asked, devices, capabilitiesFor, now = Date.now() }) {
  for (const { machine, harness } of wanted) {
    const key = `${machine}:${harness}`
    if ((devices ?? []).some((d) => d.id === machine && d.online === false)) {
      asked.delete(key)
      continue
    }
    if (now < (asked.get(key) ?? 0)) continue
    asked.set(key, Infinity)
    const retry = () => asked.set(key, now + APP_ICON_RETRY_MS)
    Promise.resolve(capabilitiesFor(machine)).then((caps) => { if (!caps) retry() }, retry)
  }
}

/**
 * The machines to ask for capabilities so a synced chat can show its App's
 * mark: its App is not installed here and no icon is known for it yet.
 */
export function appIconMachinesToAsk({ sessions, harnesses, thisDevice }) {
  if (!Array.isArray(harnesses)) return []
  const here = new Set(harnesses.map((h) => h?.id))
  const wanted = new Map()
  for (const { harness, executor } of sessions ?? []) {
    if (!harness || !executor || executor === thisDevice) continue
    if (BUILT_IN.has(harness) || here.has(harness) || harnessIcon(harness)) continue
    wanted.set(`${executor}:${harness}`, { machine: executor, harness })
  }
  return [...wanted.values()]
}
