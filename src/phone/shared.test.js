// Share into RMA: what another app hands over reaches New chat's message box
// once, and is never sent by itself.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { attachments, clearAttachments } from '../attachments.js'
import { createShares } from './shared.js'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\r\n/g, '\n')

function phone(share, files = []) {
  const asked = []
  let waiting = share
  const shares = createShares(async (command, args) => {
    asked.push([command, args])
    if (command === 'phone_shared') {
      const now = waiting
      waiting = null
      return now ?? {}
    }
    if (files[args.index] instanceof Error) throw files[args.index]
    return { data: Buffer.from(files[args.index]).toString('base64') }
  })
  return { shares, asked }
}

test('words wait until a message box takes them, and only the first one gets them', async () => {
  const { shares } = phone({ id: 1, text: 'https://example.com', files: [], left: 0 })
  let arrivals = 0
  shares.onArrival(() => { arrivals += 1 })
  await shares.collect()
  assert.equal(arrivals, 1)
  assert.equal(shares.waiting, true)
  const put = []
  const box = { insert: (text) => put.push(text), onError: assert.fail }
  await shares.put('share-words', box)
  await shares.put('share-words', box)
  assert.deepEqual(put, ['https://example.com'])
  assert.equal(shares.waiting, false)
  // Asked again with nothing new, nothing opens.
  await shares.collect()
  assert.equal(arrivals, 1)
})

test('files show at once and are read one by one; one that is gone says so and stays', async () => {
  const { shares, asked } = phone(
    { id: 4, text: '', left: 2, files: [{ name: 'notes.txt', type: 'text/plain', size: 5 }, { name: 'gone.txt', type: 'text/plain', size: 5 }] },
    ['hello', new Error('This file is gone. Share it again.')],
  )
  await shares.collect()
  const said = []
  const done = shares.put('share-files', { insert: assert.fail, onError: (words) => said.push(words) })
  assert.deepEqual(attachments('share-files').map((a) => [a.name, a.status]), [['notes.txt', 'pending'], ['gone.txt', 'pending']])
  await done
  const [notes, gone] = attachments('share-files')
  assert.deepEqual([notes.status, notes.text], ['ready', 'hello'])
  assert.deepEqual([gone.status, gone.error], ['error', 'This file is gone. Share it again.'])
  assert.deepEqual(said, ['A message can carry 10 attachments at most.'])
  assert.deepEqual(asked.slice(1), [['phone_file', { share: 4, index: 0 }], ['phone_file', { share: 4, index: 1 }]])
  clearAttachments('share-files')
})

test('a phone that shares nothing, or cannot, is left alone', async () => {
  const none = phone(null)
  await none.shares.collect()
  assert.equal(none.shares.waiting, false)
  const broken = createShares(async () => { throw new Error('no such command') })
  await broken.collect()
  assert.equal(broken.waiting, false)
})

test("another app cannot have RMA's own files put in a message", () => {
  const kotlin = read('../../src-tauri/gen/android/app/src/main/java/space/moreweb/openremote/phone/Shared.kt')
  assert.match(kotlin, /val owner = uri\.authority\?\.substringAfterLast\('@'\) \?: return false\s+return uri\.scheme == ContentResolver\.SCHEME_CONTENT && !owner\.startsWith\(activity\.packageName\)/)
  const manifest = read('../../src-tauri/gen/android/app/src/main/AndroidManifest.xml')
  assert.match(manifest, /android\.intent\.action\.SEND_MULTIPLE/)
})
