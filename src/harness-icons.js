// The marks plugin Apps bring themselves (`icon_data_url` on a capabilities
// row), remembered per machine as capabilities are read, so every place that
// draws an App's mark can find it. They are only ever drawn as images, never
// as inline markup, so nothing inside an SVG can run.

import { useSyncExternalStore } from 'react'

const BUILT_IN = new Set(['claude', 'codex', 'grok', 'pi', 'opencode', 'agy'])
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
