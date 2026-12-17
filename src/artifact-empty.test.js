import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const source = readFileSync(new URL('./ArtifactPanel.jsx', import.meta.url), 'utf8').replace(/\r\n/g, '\n')

// "No artifacts yet" is a claim about the list. Beside an error saying the list
// could not be read, or an artifact that failed to open, it is not known.
test('Artifacts says it has none only once the list has answered empty', () => {
  const empty = source.indexOf('No artifacts yet')
  const branch = source.slice(source.lastIndexOf('!bundle || !meta ?', empty), empty)
  assert.match(branch, /listed && artifacts\.length === 0 && \(/)
  assert.match(source, /setArtifacts\(ordered\)\n\s*setListed\(true\)/)
})
