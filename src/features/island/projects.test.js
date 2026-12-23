import assert from 'node:assert/strict'
import { test } from 'node:test'
import { MAX_PROJECTS, folderItems, recentProjects } from './projects.js'

const chat = (workspace, updated_at, extra = {}) => ({ workspace, updated_at, ...extra })

test('last used first, then chat folders newest first, then registered projects', () => {
  const list = recentProjects({
    last: 'C:\\work\\b',
    sessions: [chat('C:\\work\\a', 1), chat('C:\\work\\c', 9), chat('C:\\elsewhere', 99, { executor: 'away' })],
    recents: ['C:\\work\\d'],
    projects: [{ folders: ['C:\\work\\e'] }],
  })
  assert.deepEqual(list, ['C:\\work\\b', 'C:\\work\\c', 'C:\\work\\a', 'C:\\work\\d', 'C:\\work\\e'])
})

test('a home folder or a drive root is never a project', () => {
  const list = recentProjects({
    recents: ['C:\\', 'D:', '/', '/root', '/home/me', '/Users/me', 'C:\\Users\\me\\', 'C:/Users/me', 'relative', '/srv/app'],
  })
  assert.deepEqual(list, ['/srv/app'])
})

test('one folder is listed once, letter case mattering only off Windows', () => {
  assert.deepEqual(recentProjects({ recents: ['C:\\Work\\A', 'c:\\work\\a\\'] }), ['C:\\Work\\A'])
  assert.deepEqual(recentProjects({ recents: ['/srv/A', '/srv/a'] }), ['/srv/A', '/srv/a'])
})

test('ten at most', () => {
  const recents = Array.from({ length: 14 }, (_, i) => `/srv/${i}`)
  assert.equal(recentProjects({ recents }).length, MAX_PROJECTS)
})

test('a folder row names its path once, on a line Privacy mode can blur', () => {
  assert.deepEqual(folderItems(['C:\\work\\a']), [{ id: 'C:\\work\\a', name: 'a', veiled: true, path: 'C:\\work\\a' }])
})
