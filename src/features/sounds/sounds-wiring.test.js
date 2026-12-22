import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { FEATURE_SETTINGS } from '../../settings-search.js'
import { soundFolder } from './folder.js'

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

test('without the shell, the sounds folder says it is unavailable', async () => {
  assert.equal(soundFolder.available, false)
  assert.equal(await soundFolder.read('finished'), null)
  assert.deepEqual(await soundFolder.open(), { status: 'unavailable' })
  assert.equal(typeof (await soundFolder.listen(() => {})), 'function')
})
