import assert from 'node:assert/strict'
import test from 'node:test'
import { searchSettings, visibleSections } from '../settings-search.js'
import { endpointUrl, endpointView, linkedDeviceGroups, workspaceSettingGroups, workspaceSettingIndex, workspaceSettingTarget } from './workspace-settings.js'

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
    ['machine mcp', 'workspace-integrations', 'workspace-integrations'],
    ['devices', 'workspace-devices', 'workspace-devices'],
  ]) {
    const results = searchSettings(query, index)
    assert.ok(results.slice(0, 4).some(row => row.section === section && row.key === key), query)
  }
  assert.ok(index.every(({ only }) => only !== 'desktop'), 'nothing only the desktop app draws')
  assert.ok(index.every(({ section }) => section !== 'cloud' && section !== 'browser' && section !== 'browser-data'))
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

test('an endpoint copies the address the gateway gave it, on the gateway only', () => {
  const api = 'https://api.example.test/v1/openremote'
  assert.equal(endpointUrl(api, { slug: 'mcp_1', path: '/v1/openremote/mcp/mcp_1' }), 'https://api.example.test/v1/openremote/mcp/mcp_1')
  for (const path of [undefined, null, '', 'https://evil.test/x', '//evil.test/x']) {
    assert.equal(endpointUrl(api, { slug: 'a/b', path }), 'https://api.example.test/v1/openremote/mcp/a%2Fb')
  }
})

test('a Machine MCP link is named after its computer, and only a Cloud MCP endpoint has permissions to edit', () => {
  const devices = [{ id: 'd1', name: 'Studio PC' }]
  const link = { kind: 'machine', name: 'Old name', device_id: 'd1', enabled: true, machine_scope: 'selected' }
  assert.deepEqual(endpointView(link, devices), { machine: true, name: 'Studio PC', detail: 'Machine MCP · Enabled' })
  assert.equal(endpointView({ ...link, enabled: false }, null).detail, 'Machine MCP · Paused')
  assert.equal(endpointView(link, [null, {}]).name, 'Old name')
  // A gateway from before Machine MCP sends no kind.
  assert.deepEqual(endpointView({ name: 'Work', enabled: true, machine_scope: 'all' }, devices), { machine: false, name: 'Work', detail: 'Enabled · All machines' })
})
