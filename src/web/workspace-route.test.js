import assert from 'node:assert/strict'
import test from 'node:test'
import { workspaceMachine, workspaceRoute, workspaceSearch, workspaceSummaries } from './workspace-route.js'

const atlas = '91b13800-55ca-49fa-92dc-487d5e141ca1'

test('a plain visit starts in All chats, not a saved device', () => {
  assert.deepEqual(workspaceRoute(), { device: null, view: null })
  assert.deepEqual(workspaceRoute('?device=https://elsewhere.test&view=account'), { device: null, view: null })
})

test('only supported views and well-formed device IDs survive OAuth', () => {
  const route = workspaceRoute('?device=' + atlas.toUpperCase() + '&view=security')
  assert.deepEqual(route, { device: atlas, view: 'security' })
  assert.equal(workspaceSearch('?code=secret&state=old&error_description=no&api=fixture', route),
    '?api=fixture&device=' + atlas + '&view=security')
})

test('a device route must match the signed-in registry', () => {
  const row = { id: atlas, kind: 'machine', online: false }
  assert.equal(workspaceMachine([row], atlas), row)
  assert.equal(workspaceMachine([{ ...row, kind: 'web' }], atlas), null)
  assert.equal(workspaceMachine([], atlas), null)
})

test('legacy Team bookmarks carry their team only into the Teams view', () => {
  assert.deepEqual(workspaceRoute('?view=teams&team=' + atlas), { device: null, view: 'teams', team: atlas })
  assert.equal(workspaceSearch('?team=' + atlas, { view: 'devices', team: atlas }), '?view=devices')
})

test('device scope never lists mirrored chats owned by a different computer', () => {
  const rows = [{ id: 'a', executor: atlas }, { id: 'b', executor: 'studio' }, { id: 'c' }]
  assert.equal(workspaceSummaries(rows, null), rows)
  assert.deepEqual(workspaceSummaries(rows, atlas), [rows[0]])
})
