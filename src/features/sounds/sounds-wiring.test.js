import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { FEATURE_SETTINGS } from '../../settings-search.js'
import { createSoundFiles } from './files.js'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('both consoles unlock audio on the first gesture', () => {
  for (const entry of ['../../main.jsx', '../../web-main.jsx']) {
    assert.match(read(entry), /^installSoundUnlock\(\)/m, entry)
  }
})

test('Settings has a Sounds tab with a master switch', () => {
  assert.equal(FEATURE_SETTINGS.owners.get('sounds'), 'sounds')
  assert.match(read('./Settings.jsx'), /onChange=\{async[\s\S]{0,80}toggleSounds\(\)/)
})

test('every sound in Settings can be replaced, and put back', () => {
  const page = read('./Settings.jsx')
  assert.match(page, /chooseCueFile\(name, file\)/)
  assert.match(page, /resetCueFile\(cue\.name\)/)
  assert.match(page, /accept="audio\/\*"/)
  assert.doesNotMatch(page, /Not available yet/)
})

test('the island plays through the same player, so it uses the same files', () => {
  for (const file of ['../island/overlays/island.jsx', '../island/use-drop.js']) {
    assert.match(read(file), /import \{[^}]*playCue[^}]*\} from '[./]+sounds\/sounds\.js'/, file)
  }
})

// Just enough of IndexedDB for one store.
function fakeIndexedDb() {
  const kept = new Map()
  const answer = (result, then) => {
    const request = { result }
    queueMicrotask(() => { request.onupgradeneeded?.(); request.onsuccess?.(); then?.() })
    return request
  }
  const db = {
    createObjectStore() {},
    transaction() {
      const transaction = {}
      const act = (fn) => (...args) => answer(fn(...args), () => queueMicrotask(() => transaction.oncomplete()))
      transaction.objectStore = () => ({
        get: act((key) => kept.get(key)),
        put: act((value, key) => { kept.set(key, value) }),
        delete: act((key) => { kept.delete(key) }),
      })
      return transaction
    },
  }
  return { open: () => answer(db) }
}

test('a sound file is kept, read back and removed', async () => {
  const files = createSoundFiles(fakeIndexedDb())
  assert.equal(await files.read('finished'), null)
  await files.write('finished', new Uint8Array([1, 2]).buffer)
  assert.equal((await files.read('finished')).byteLength, 2)
  await files.remove('finished')
  assert.equal(await files.read('finished'), null)
  await assert.rejects(createSoundFiles(undefined).read('finished'))
})
