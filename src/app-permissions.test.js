import assert from 'node:assert/strict'
import test from 'node:test'
import {
  applyIgnoredPermissions, applyPreset, ignoredPermissions, laterRules, permissionFor, permissionPreset, permissionsSet, setPermission,
} from './app-permissions.js'

test('a tool has one word, written where OpenCode reads it', () => {
  const set = setPermission({ model: 'a' }, 'bash', 'ask')
  assert.deepEqual(set, { model: 'a', permission: { bash: 'ask' } })
  assert.deepEqual(permissionFor(set, 'bash'), { word: 'ask', patterns: 0 })
  assert.deepEqual(setPermission(set, 'bash', ''), { model: 'a' })
})

test('one word for everything becomes the rest when a tool gets its own', () => {
  assert.equal(permissionFor({ permission: 'ask' }, '*').word, 'ask')
  assert.deepEqual(setPermission({ permission: 'ask' }, 'read', 'allow'), { permission: { '*': 'ask', read: 'allow' } })
})

test('patterns the person wrote stay, whatever is picked', () => {
  const own = { permission: { bash: { '*': 'ask', 'git *': 'allow' } } }
  assert.deepEqual(permissionFor(own, 'bash'), { word: 'ask', patterns: 1 })
  assert.deepEqual(setPermission(own, 'bash', 'deny'), { permission: { bash: { '*': 'deny', 'git *': 'allow' } } })
  assert.equal(applyPreset(own, 'default').permission.bash['git *'], 'allow')
  assert.equal(permissionPreset(own), null)
})

test('a word for the rest goes first, so that the patterns still win', () => {
  const own = { permission: { bash: { 'rm *': 'deny' }, edit: 'ask' } }
  const bash = setPermission(own, 'bash', 'allow')
  assert.deepEqual(Object.keys(bash.permission.bash), ['*', 'rm *'])
  assert.deepEqual(Object.keys(setPermission(bash, '*', 'ask').permission), ['*', 'bash', 'edit'])
  // One that is there stays where the person put it.
  const last = { permission: { bash: { 'rm *': 'deny', '*': 'ask' } } }
  assert.deepEqual(Object.keys(setPermission(last, 'bash', 'allow').permission.bash), ['rm *', '*'])
})

test('a preset is named only while the file says exactly that', () => {
  assert.equal(permissionPreset({}), 'default')
  for (const id of ['ask', 'read', 'default']) assert.equal(permissionPreset(applyPreset({ permission: { grep: 'deny' } }, id)), id)
  const asked = applyPreset({}, 'ask')
  assert.equal(permissionsSet(asked), 3)
  assert.equal(permissionPreset(setPermission(asked, 'webfetch', 'deny')), null)
})

test('words saved in the form OpenCode skips can be used, and never replace one that works', () => {
  const old = { permissions: { bash: 'ask', write: 'deny' }, permission: { bash: 'allow' } }
  assert.equal(ignoredPermissions(old), 2)
  assert.deepEqual(applyIgnoredPermissions(old), { permission: { bash: 'allow', edit: 'deny' } })
  // A list is OpenCode 2's own, and it is read.
  const list = { permissions: [{ permission: 'bash', action: 'ask' }] }
  assert.equal(ignoredPermissions(list), 0)
  assert.equal(laterRules(list), 1)
})
