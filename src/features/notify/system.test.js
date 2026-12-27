import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { systemWords } from './system.js'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
const said = { title: 'Fix the build', body: 'Needs your OK', heading: 'Needs your OK', payload: { chatId: 'c1', harness: 'claude' } }

test('a notification says what the card says, and privacy mode keeps the chat out of it', () => {
  assert.deepEqual(systemWords(said, false), { title: 'Fix the build', body: 'Needs your OK' })
  assert.deepEqual(systemWords(said, true), { title: 'Claude Code', body: 'Needs your OK' })
  const focus = { title: 'Back to work', body: '25 minutes', heading: 'Focus timer', payload: {} }
  assert.deepEqual(systemWords(focus, true), { title: 'Back to work', body: '25 minutes' }, 'nothing of the person in it')
})

test('only the desktop main window and the Android app send them, and pressing one opens its chat', () => {
  assert.match(read('./notify.js'), /if \(systemAvailable\) bus\.registerChannel\('os'/)
  assert.match(read('./system.js'), /systemAvailable = hasTauri && !isIOS && !isPopoutChatWindow\(\)/)
  assert.match(read('./NotifyWatcher.jsx'), /onSystemOpen\(\(id\) => open\.current\(id\)\)/)
  assert.match(read('../../../src-tauri/src/features/system_notify.rs'), /"system-notify-open"/)
})
