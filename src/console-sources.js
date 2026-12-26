// The console's source files, for the guard tests that sweep every view:
// src/ itself, src/models/, and each feature folder under src/features/, which
// hold views of their own. A guard that read src/ alone would let a feature view skip it.
// Paths are relative to src/ (`App.jsx`, `features/<id>/View.jsx`), ready for
// `new URL(path, srcUrl)`. Node only: the tests import it, the console never.

import { readdirSync, statSync } from 'node:fs'

/// The string literals of a source text. An apostrophe in a comment or in the
/// text on screen opens no string, so quotes pair up within one line.
export function stringLiterals(source) {
  const code = source.replace(/\/\*[\s\S]*?\*\//g, ' ').replace(/(^|[^:\\])\/\/.*$/gm, '$1')
  return [...code.matchAll(/(['"])((?:\\.|(?!\1)[^\\\r\n])*)\1|`((?:\\.|[^`\\])*)`/g)].map((m) => m[2] ?? m[3])
}

const SRC = new URL('./', import.meta.url)

export function consoleSources(test = () => true) {
  const own = readdirSync(SRC).filter((name) => statSync(new URL(name, SRC)).isFile())
  const models = readdirSync(new URL('models/', SRC)).map((name) => `models/${name}`)
  const features = new URL('features/', SRC)
  const nested = readdirSync(features).flatMap((name) => {
    const entry = new URL(`${name}`, features)
    if (statSync(entry).isFile()) return [`features/${name}`]
    return readdirSync(new URL(`${name}/`, features))
      .filter((file) => statSync(new URL(`${name}/${file}`, features)).isFile())
      .map((file) => `features/${name}/${file}`)
  })
  return [...own, ...models, ...nested].filter(test).sort()
}
