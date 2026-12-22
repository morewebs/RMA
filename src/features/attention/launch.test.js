import assert from 'node:assert/strict'
import test from 'node:test'
import { isRootOrHome, rememberProject } from './launch.js'

test('roots, home folders and relative paths are never offered', () => {
  for (const path of ['C:\\', 'd:', '/', 'C:\\Users\\me', 'C:\\Users\\me\\', '/home/me', '/Users/me', '/root']) {
    assert.equal(isRootOrHome(path), true, path)
    assert.deepEqual(rememberProject([], path), [], path)
  }
  assert.deepEqual(rememberProject([], 'src/app'), [])
  assert.equal(isRootOrHome('C:\\Users\\me\\code'), false)
})

test('the newest comes first, once, and ten are kept', () => {
  let list = rememberProject([], 'C:\\Code\\App')
  list = rememberProject(list, '/srv/a')
  list = rememberProject(list, 'c:/code/app/')
  assert.deepEqual(list, ['c:/code/app/', '/srv/a'])
  assert.deepEqual(rememberProject(['/srv/A'], '/srv/a'), ['/srv/a', '/srv/A'])
  for (let i = 0; i < 12; i++) list = rememberProject(list, `/srv/p${i}`)
  assert.equal(list.length, 10)
  assert.equal(list[0], '/srv/p11')
})
