// The console's source files, for the guard tests that sweep every view:
// src/ itself plus each feature folder under src/features/, which holds views
// of its own. A guard that read src/ alone would let a feature view skip it.
// Paths are relative to src/ (`App.jsx`, `features/<id>/View.jsx`), ready for
// `new URL(path, srcUrl)`. Node only: the tests import it, the console never.

import { readdirSync, statSync } from 'node:fs'

const SRC = new URL('./', import.meta.url)

export function consoleSources(test = () => true) {
  const own = readdirSync(SRC).filter((name) => statSync(new URL(name, SRC)).isFile())
  const features = new URL('features/', SRC)
  const nested = readdirSync(features).flatMap((name) => {
    const entry = new URL(`${name}`, features)
    if (statSync(entry).isFile()) return [`features/${name}`]
    return readdirSync(new URL(`${name}/`, features))
      .filter((file) => statSync(new URL(`${name}/${file}`, features)).isFile())
      .map((file) => `features/${name}/${file}`)
  })
  // The companion's drawing and logic, which feature views and tool views share.
  const companion = readdirSync(new URL('companion/', SRC), { recursive: true })
    .map((name) => `companion/${name.replaceAll('\\', '/')}`)
    .filter((name) => statSync(new URL(name, SRC)).isFile())
  return [...own, ...nested, ...companion].filter(test).sort()
}
