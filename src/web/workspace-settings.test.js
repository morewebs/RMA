import assert from 'node:assert/strict'
import test from 'node:test'
import { searchSettings, visibleSections } from '../settings-search.js'
import { linkedDeviceGroups, workspaceSettingGroups, workspaceSettingIndex, workspaceSettingTarget } from './workspace-settings.js'

test('the web settings directory keeps every supported preference except the replaced Cloud account', () => {
  const groups = workspaceSettingGroups()
  const sections = groups.flatMap(group => group.sections)
  const preferences = sections.filter(({ id }) => !id.startsWith('workspace-')).map(({ id }) => id).sort()
  assert.deepEqual(preferences, visibleSections(false, { web: true }).map(({ id }) => id).filter(id => id !== 'cloud').sort())
  assert.equal(sections.length, new Set(sections.map(({ id }) => id)).size)
  assert.deepEqual(workspaceSettingTarget({ section: 'cloud', key: 'cloud-privacy' }, sections), { section: 'workspace-general', key: 'cloud-privacy' })
  assert.deepEqual(workspaceSettingTarget({ section: 'workspace-integrations' }, sections), { section: 'workspace-integrations' })
  assert.deepEqual(workspaceSettingTarget({ section: 'bad' }, sections), { section: 'workspace-general' })
})

test('one search finds account controls, devices, and existing preferences', () => {
  const index = workspaceSettingIndex({})
  for (const [query, section, key] of [
    ['reduce motion', 'appearance', 'appearance-motion'],
    ['privacy policy', 'workspace-general', 'cloud-privacy'],
    ['cloud mcp', 'workspace-integrations', 'workspace-integrations'],
    ['devices', 'workspace-devices', 'workspace-devices'],
  ]) {
    const results = searchSettings(query, index)
    assert.ok(results.slice(0, 4).some(row => row.section === section && row.key === key), query)
  }
  assert.ok(index.every(({ section }) => section !== 'cloud' && section !== 'browser'))
})

test('machines stay first, browser sessions stay separate, and duplicate names remain manageable', () => {
  const devices = [null, { name: 'Invalid' }, { id: 'off', name: 'Alpha', kind: 'machine' },
    { id: 'on', name: 'Zulu', kind: 'machine', online: true },
    { id: 'one', name: 'Chrome', kind: 'web' }, { id: 'two', name: 'Chrome', platform: 'web' },
    { id: 'here', name: 'Chrome', kind: 'web', platform: 'web' }, { id: 'phone', platform: 'ios' }]
  const groups = linkedDeviceGroups(devices, 'here')
  assert.deepEqual(groups.machine.map(({ id }) => id), ['on', 'off'])
  assert.equal(groups.currentBrowser.id, 'here')
  assert.deepEqual(groups.other.map(({ id }) => id), ['phone'])
  assert.deepEqual(groups.browsers.map(({ id }) => id), ['one', 'two'])
  assert.deepEqual(linkedDeviceGroups(null, 'here'), { machine: [], currentBrowser: null, other: [], browsers: [] })
})
