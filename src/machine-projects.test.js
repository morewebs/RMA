import assert from 'node:assert/strict'
import test from 'node:test'
import { accountProjects, createMachineProjects, machineGroups, machineNote } from './machine-projects.js'

const memory = () => {
  const kept = new Map()
  return {
    getItem: (key) => kept.get(key) ?? null,
    setItem: (key, value) => kept.set(key, value),
    removeItem: (key) => kept.delete(key),
  }
}
const SHOP = { id: 'shop', folders: ['/srv/shop'] }

test('what a computer answered last is there for its own account only', () => {
  const storage = memory()
  const kept = createMachineProjects(() => storage)
  assert.deepEqual(kept.read('ada'), {})
  kept.write('ada', 'server', [{ ...SHOP, updated_at: 5 }, { id: 7 }], ['server'])
  assert.deepEqual(kept.read('ada'), { server: [SHOP] }, 'only what a row needs, and no damaged one')
  assert.deepEqual(kept.read('grace'), {})
  kept.write('grace', 'laptop', [], ['laptop'])
  assert.deepEqual(kept.read('ada'), {}, "one account's list replaces the other's")
  kept.forget()
  assert.deepEqual(kept.read('grace'), {})
})

test('a computer that left the account takes its projects with it', () => {
  const storage = memory()
  const kept = createMachineProjects(() => storage)
  kept.write('ada', 'old', [SHOP], ['old', 'server'])
  kept.write('ada', 'server', [SHOP], ['server'])
  assert.deepEqual(Object.keys(kept.read('ada')), ['server'])
})

test('damaged or refused storage remembers nothing and throws nothing', () => {
  const storage = memory()
  storage.setItem('openremote-machine-projects', '{"account":"ada","machines":{"server":"no"}}')
  assert.deepEqual(createMachineProjects(() => storage).read('ada'), { server: [] })
  const denied = createMachineProjects(() => { throw new Error('denied') })
  denied.write('ada', 'server', [SHOP])
  denied.forget()
  assert.deepEqual(denied.read('ada'), {})
})

test('the last account and its computers are known by name before they answer', () => {
  const storage = memory()
  const kept = createMachineProjects(() => storage)
  assert.equal(kept.last(), null)
  kept.write('ada', 'server', [SHOP], ['server', 'mini'], { server: 'hetzner-1' })
  kept.write('ada', 'mini', [], ['server', 'mini'], { server: 'hetzner-1', mini: 'mac-mini' })
  assert.deepEqual(kept.last(), { account: 'ada', machines: [{ id: 'server', name: 'hetzner-1' }, { id: 'mini', name: 'mac-mini' }] })
  kept.write('grace', 'laptop', [], ['laptop'])
  assert.deepEqual(kept.last(), { account: 'grace', machines: [] }, 'one with no name is not shown')
})

test('a change on a computer is heard until the listener leaves', () => {
  const kept = createMachineProjects(memory)
  const heard = []
  const leave = kept.onChanged((id) => heard.push(id))
  kept.changed('server')
  leave()
  kept.changed('laptop')
  assert.deepEqual(heard, ['server'])
})

test("other computers' projects carry their computer, and their own id unless it is taken", () => {
  const catalogs = [{ id: 'server', projects: [SHOP] }, { id: 'mini', projects: [SHOP] }, { id: 'quiet' }]
  const all = accountProjects([{ id: 'here', folders: [] }], catalogs)
  assert.deepEqual(all.map((p) => [p.id, p.projectMachine, p.remoteProjectId]), [
    ['here', undefined, undefined],
    ['shop', 'server', 'shop'],
    ['["mini","shop"]', 'mini', 'shop'],
  ])
  const phone = accountProjects(null, catalogs, { keyed: true })
  assert.deepEqual(phone.map((p) => p.id), ['["server","shop"]', '["mini","shop"]'])
})

test('headings appear only once another computer holds a project', () => {
  const group = (id, projectMachine) => ({ project: { id, projectMachine } })
  assert.equal(machineGroups([group('a'), group('b')]), null)
  assert.equal(machineGroups([]), null)
  assert.deepEqual(
    machineGroups([group('a'), group('b', 'server'), group('c')]).map(({ machine, items }) => [machine, items.map((g) => g.project.id)]),
    [[null, ['a', 'c']], ['server', ['b']]],
  )
})

test('a computer that holds no projects is listed in its place', () => {
  const group = (id, projectMachine) => ({ project: { id, projectMachine } })
  const read = (groups, machines) => machineGroups(groups, machines)?.map(({ machine, items }) => [machine, items.length])
  assert.deepEqual(read([group('b', 'server')], [null, 'mini', 'server']), [[null, 0], ['mini', 0], ['server', 1]])
  assert.deepEqual(read([group('a')], [null, 'mini']), [[null, 1], ['mini', 0]])
  assert.equal(read([group('a')], [null]), undefined)
})

test('a heading speaks only when its computer is out of reach', () => {
  assert.equal(machineNote({ online: true }), null)
  assert.equal(machineNote(undefined), null)
  assert.equal(machineNote({ online: false, failed: true }), 'Offline')
  assert.equal(machineNote({ online: true, failed: true }), 'Reconnecting')
  assert.equal(machineNote({ online: true }, false), 'Reconnecting')
})
