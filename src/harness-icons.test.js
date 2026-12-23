import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { appIconMachinesToAsk, harnessIcon, rememberHarnessIcons } from './harness-icons.js'
import { DaemonApi } from './api/daemon.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
const svg = 'data:image/svg+xml;base64,PHN2Zy8+'
const png = 'data:image/png;base64,iVBORw0KGgo='

test('icons are remembered per machine, and only as image data', () => {
  rememberHarnessIcons('local', [{ id: 'one', icon_data_url: svg }, { id: 'bad', icon_data_url: 'https://example.test/a.png' }])
  rememberHarnessIcons('other', [{ id: 'one', icon_data_url: png }, { id: 'two', icon_data_url: png }], { remote: true })
  assert.equal(harnessIcon('one'), svg, 'this machine wins')
  assert.equal(harnessIcon('two'), png)
  assert.equal(harnessIcon('bad'), null)
  assert.equal(harnessIcon('constructor'), null)
  // A newer answer from the same machine replaces what it said before.
  rememberHarnessIcons('local', [{ id: 'one' }])
  rememberHarnessIcons('other', [], { remote: true })
  assert.equal(harnessIcon('one'), null)
  assert.equal(harnessIcon('two'), null)
})

test('reading capabilities remembers the icons they carry', async () => {
  const fetchImpl = async () => new Response(JSON.stringify({ harnesses: [{ id: 'seen', icon_data_url: svg }] }), {
    status: 200, headers: { 'content-type': 'application/json' },
  })
  await new DaemonApi('http://127.0.0.1:1', 'token', '', fetchImpl).capabilities()
  assert.equal(harnessIcon('seen'), svg)
})

test('the owning machine is asked about a synced chat whose App is not here', () => {
  const sessions = [
    { harness: 'remote-app', executor: 'b' },
    { harness: 'remote-app', executor: 'b' },
    { harness: 'claude', executor: 'b' },
    { harness: 'installed-here', executor: 'b' },
    { harness: 'mine', executor: 'a' },
    { harness: 'local-chat' },
  ]
  assert.deepEqual(
    appIconMachinesToAsk({ sessions, harnesses: [{ id: 'installed-here' }], thisDevice: 'a' }),
    [{ machine: 'b', harness: 'remote-app' }],
  )
})

test('a plugin App draws its own icon as an image, and nothing is bundled for it', () => {
  const marks = source('brand-marks.jsx')
  assert.match(marks, /useHarnessIcon\(harness\)/)
  assert.match(marks, /<img[^>]*className="brand-mark"/)
  assert.doesNotMatch(marks, /dangerouslySetInnerHTML/)
  const tile = source('PluginIcon.jsx')
  assert.match(tile, /useHarnessIcon\(harness\)/)
  assert.doesNotMatch(tile, /dangerouslySetInnerHTML/)
  for (const caller of ['PluginCard.jsx', 'PluginDetailModal.jsx', 'PluginsView.jsx', 'InstallPluginModal.jsx']) {
    assert.match(source(caller), /harness=\{/, `${caller} passes the plugin's App`)
  }
})
