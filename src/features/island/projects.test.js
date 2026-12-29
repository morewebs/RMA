import assert from 'node:assert/strict'
import { test } from 'node:test'
import { MAX_PROJECTS, folderItems, placeKey, placeOf, recentPlaces } from './projects.js'

const recentProjects = (given) => recentPlaces(given).map(placeKey)
const chat = (workspace, updated_at, extra = {}) => ({ workspace, updated_at, ...extra })

test('last used first, then chat folders newest first, then registered projects', () => {
  const list = recentProjects({
    last: placeOf('C:\\work\\b'),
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
  assert.deepEqual(folderItems([placeOf('C:\\work\\a')]), [{ id: 'C:\\work\\a', name: 'a', veiled: true, path: 'C:\\work\\a' }])
})

test("another Machine's folder is offered while that Machine can start a chat, and says where it is", () => {
  const machines = [{ id: 'server', name: 'hetzner-1' }]
  const sessions = [chat('/srv/shop', 9, { executor: 'server' }), chat('/srv/shop', 5), chat('/srv/old', 7, { executor: 'gone' })]
  const places = recentPlaces({ sessions, machines })
  assert.deepEqual(places, [{ path: '/srv/shop', machine: 'server' }, { path: '/srv/shop', machine: null }])
  assert.deepEqual(folderItems(places, machines).map((item) => item.path), ['hetzner-1  /srv/shop', '/srv/shop'])
  assert.deepEqual(recentPlaces({ last: places[0], machines: [] }), [], 'not one that left the account')
})

test('the last folder stays the last one while its Machine is unknown or offline', () => {
  const last = { path: '/srv/shop', machine: 'server' }
  const sessions = [chat('/srv/other', 9, { executor: 'server' }), chat('/work/here', 5)]
  const here = { path: '/work/here', machine: null }
  assert.deepEqual(recentPlaces({ last, sessions, machines: null }), [last, here])
  assert.deepEqual(recentPlaces({ last, sessions, machines: [{ id: 'server', name: 'hetzner-1', online: false }] }), [last, here])
})

test('the last choice is read back as it was kept', () => {
  for (const place of [{ path: '/srv/shop', machine: 'server' }, { path: 'C:\\work', machine: null }]) {
    assert.deepEqual(placeOf(placeKey(place)), place)
  }
  assert.equal(placeOf('["server"'), null)
  assert.equal(placeOf(null), null)
  assert.equal(placeKey(null), null)
})
